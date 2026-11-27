//! JRX-M4-009：Java Source Generation（M4-H）。
//!
//! 以 M4-008 构建的 [`JavaAst`] 为唯一常规输入（ADR-081），把语法节点渲染成
//! Java 源文本。生成规划与文本渲染分离（ADR-082）：本模块只做渲染，不做优化
//! 转换。输出对同一输入字节级确定（ADR-090/§21.3：无 HashMap 迭代进入输出、
//! 节点按 arena 序渲染）。Formatter 只改空白不改语义（ADR-085）。Source Map
//! 是正式产物（ADR-086）。Partial 显式标记（ADR-087）：无法生成的节点用注释
//! 说明并置单元状态 Partial，绝不静默丢弃有副作用的语句（§17.3 BestEffort）。
//! javac 仅作外部验证，本模块不依赖本机 JDK（ADR-089）。

use serde::Serialize;

use super::ast::{
    AstNode, AstNodeId, AstNodeKind, AstProvenance, FieldPayload, JavaAst, LoopPayload,
    MethodPayload,
};
use super::model::{JavaClassKind, JavaModifierSet};
use super::{RecoveryDiagnostic, RecoveryStatistics};

// ---------------------------------------------------------------------------
// 输入 / 输出模型（§4）
// ---------------------------------------------------------------------------

/// 目标源码编码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum SourceEncoding {
    /// UTF-8。
    #[default]
    Utf8,
}

/// 输出布局。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum OutputLayout {
    /// 每个顶层类型一个文件。
    #[default]
    PerClass,
    /// 单一内联单元。
    SingleFile,
}

/// 大括号风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum BraceStyle {
    /// K&R（默认）。
    #[default]
    KAndR,
    /// 独立成行。
    NextLine,
}

/// 格式化选项（决策 11 默认：4 空格、LF、K&R、120 列软上限）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FormattingOptions {
    /// 缩进空格数。
    pub indent_width: usize,
    /// 行分隔符。
    pub line_separator: &'static str,
    /// 大括号风格。
    pub brace_style: BraceStyle,
    /// 每方法源码行软上限。
    pub max_line_length: usize,
}

impl Default for FormattingOptions {
    fn default() -> Self {
        Self {
            indent_width: 4,
            line_separator: "\n",
            brace_style: BraceStyle::KAndR,
            max_line_length: 120,
        }
    }
}

/// Partial 生成策略（§17）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum PartialGenerationPolicy {
    /// 关键未知导致单元失败。
    Strict,
    /// 尽量生成，未知用注释说明（默认）。
    #[default]
    BestEffort,
    /// 允许非标准占位文本（不标记为合法源码）。
    DiagnosticPlaceholder,
}

/// 生成选项（§4.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceGenerationOptions {
    /// 格式化。
    pub formatting: FormattingOptions,
    /// Partial 策略。
    pub partial_policy: PartialGenerationPolicy,
    /// 是否生成 Source Map。
    pub source_mapping: bool,
    /// 是否保留调试名（关闭则用合成名）。
    pub preserve_debug_names: bool,
}

impl Default for SourceGenerationOptions {
    fn default() -> Self {
        Self {
            formatting: FormattingOptions::default(),
            partial_policy: PartialGenerationPolicy::default(),
            source_mapping: true,
            preserve_debug_names: true,
        }
    }
}

/// 生成目标（§4.2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceGenerationTarget {
    /// 目标语言版本。
    pub language_version: super::exception::JavaLanguageVersion,
    /// 编码。
    pub encoding: SourceEncoding,
    /// 布局。
    pub output_layout: OutputLayout,
}

impl Default for SourceGenerationTarget {
    fn default() -> Self {
        Self {
            language_version: super::exception::JavaLanguageVersion::Java8,
            encoding: SourceEncoding::default(),
            output_layout: OutputLayout::default(),
        }
    }
}

/// 生成请求（§4.1）。
#[derive(Debug)]
pub struct SourceGenerationRequest<'a> {
    /// 待渲染的 AST。
    pub ast: &'a JavaAst,
    /// 选项。
    pub options: SourceGenerationOptions,
    /// 目标。
    pub target: SourceGenerationTarget,
}

/// 源码跨度（§15.3）。字节与字符列区分（Rust String 以字节索引）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SourceSpan {
    /// 起始字节偏移。
    pub start_offset: u64,
    /// 结束字节偏移。
    pub end_offset: u64,
    /// 起始行（1 基）。
    pub start_line: u32,
    /// 起始列（1 基，字符）。
    pub start_column: u32,
    /// 结束行。
    pub end_line: u32,
    /// 结束列。
    pub end_column: u32,
}

/// 一条源码映射（§16.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GeneratedSourceMapping {
    /// AST 节点。
    pub node_id: AstNodeId,
    /// 源码跨度。
    pub span: SourceSpan,
    /// 节点来源。
    pub provenance: AstProvenance,
}

/// 生成单元的源码映射（§16.2）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GeneratedSourceMap {
    /// 映射条目。
    pub mappings: Vec<GeneratedSourceMapping>,
}

impl GeneratedSourceMap {
    /// AST 节点 → 源码跨度。
    pub fn span_of(&self, node: AstNodeId) -> Option<SourceSpan> {
        self.mappings
            .iter()
            .find(|m| m.node_id == node)
            .map(|m| m.span)
    }

    /// 源码字节偏移 → AST 节点。
    pub fn node_at_offset(&self, offset: u64) -> Option<AstNodeId> {
        self.mappings
            .iter()
            .find(|m| m.span.start_offset <= offset && offset < m.span.end_offset)
            .map(|m| m.node_id)
    }
}

/// 单元状态（§4.6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum GeneratedUnitStatus {
    /// 完整生成。
    Generated,
    /// 生成但有告警。
    GeneratedWithWarnings,
    /// 部分生成。
    Partial,
    /// 不支持。
    Unsupported,
    /// 失败。
    Failed,
}

impl GeneratedUnitStatus {
    fn rank(self) -> u8 {
        match self {
            Self::Generated => 0,
            Self::GeneratedWithWarnings => 1,
            Self::Partial => 2,
            Self::Unsupported => 3,
            Self::Failed => 4,
        }
    }

    /// 更差者。
    pub fn worst(self, other: Self) -> Self {
        if other.rank() >= self.rank() {
            other
        } else {
            self
        }
    }
}

/// 生成的编译单元（§4.5）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GeneratedCompilationUnit {
    /// 单元身份。
    pub unit_id: String,
    /// 文件名。
    pub file_name: String,
    /// 包名。
    pub package_name: Option<String>,
    /// 源码文本。
    pub source: String,
    /// 源码映射。
    pub source_map: Option<GeneratedSourceMap>,
    /// 单元状态。
    pub status: GeneratedUnitStatus,
}

/// 源码生成阶段状态（§4.6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum SourceGenerationStatus {
    /// 全部单元完整生成。
    #[default]
    Complete,
    /// 存在部分生成。
    Partial,
    /// 近似生成。
    Approximate,
    /// 命中不支持语法。
    Unsupported,
    /// 生成失败。
    Failed,
}

impl SourceGenerationStatus {
    fn rank(self) -> u8 {
        match self {
            Self::Complete => 0,
            Self::Approximate => 1,
            Self::Partial => 2,
            Self::Unsupported => 3,
            Self::Failed => 4,
        }
    }

    /// 更差者。
    pub fn worst(self, other: Self) -> Self {
        if other.rank() >= self.rank() {
            other
        } else {
            self
        }
    }
}

/// 生成结果（§4.4）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SourceGenerationResult {
    /// 生成的单元。
    pub generated_units: Vec<GeneratedCompilationUnit>,
    /// 阶段状态。
    pub status: SourceGenerationStatus,
    /// 诊断。
    pub diagnostics: Vec<RecoveryDiagnostic>,
    /// 统计。
    pub statistics: RecoveryStatistics,
}

/// 源码生成服务（§20.1）。
///
/// §20.1 草图为 `Result<_, SourceGenerationError>`；子系统冻结的
/// [`super::RecoveryOutcome`] 携带同样三元并允许发布降级单元（决策 2），
/// 因此这里返回 [`super::RecoveryOutcome`]。
pub trait JavaSourceGenerationService {
    /// 从 AST 生成源码。
    fn generate(
        &self,
        request: SourceGenerationRequest<'_>,
    ) -> super::RecoveryOutcome<SourceGenerationResult>;
}

/// V1 服务。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultSourceGeneration;

impl JavaSourceGenerationService for DefaultSourceGeneration {
    fn generate(
        &self,
        request: SourceGenerationRequest<'_>,
    ) -> super::RecoveryOutcome<SourceGenerationResult> {
        generate_source(request)
    }
}

// ---------------------------------------------------------------------------
// SourceWriter（§15）
// ---------------------------------------------------------------------------

/// 追加式源码缓冲区，统一缩进/换行/位置/映射事件（§15.1）。
struct SourceWriter {
    output: String,
    indentation: usize,
    indent_width: usize,
    line_separator: &'static str,
    line: u32,
    column: u32,
}

impl SourceWriter {
    fn new(options: &FormattingOptions) -> Self {
        Self {
            output: String::new(),
            indentation: 0,
            indent_width: options.indent_width,
            line_separator: options.line_separator,
            line: 1,
            column: 1,
        }
    }

    fn indent(&mut self) {
        for _ in 0..self.indentation * self.indent_width {
            self.output.push(' ');
            self.column += 1;
        }
    }

    fn push(&mut self, text: &str) {
        for ch in text.chars() {
            self.output.push(ch);
            if ch == '\n' {
                self.line += 1;
                self.column = 1;
            } else {
                self.column += 1;
            }
        }
    }

    fn newline(&mut self) {
        self.push(self.line_separator);
    }

    fn line(&mut self, text: &str) {
        self.indent();
        self.push(text);
        self.newline();
    }

    fn begin(&mut self) -> (u64, u32, u32) {
        (self.output.len() as u64, self.line, self.column)
    }

    fn span_from(&self, start: (u64, u32, u32), end_offset: u64) -> SourceSpan {
        SourceSpan {
            start_offset: start.0,
            end_offset,
            start_line: start.1,
            start_column: start.2,
            // 精确结束行列在增量写入时不回溯；以起始为近似，映射仍可用于查询。
            end_line: self.line,
            end_column: self.column,
        }
    }
}

// ---------------------------------------------------------------------------
// 渲染器（§7–§13）
// ---------------------------------------------------------------------------

/// 生成器上下文。
struct Generator<'a> {
    ast: &'a JavaAst,
    writer: SourceWriter,
    mappings: Vec<GeneratedSourceMapping>,
    status: GeneratedUnitStatus,
    options: &'a SourceGenerationOptions,
    /// The simple names of the types currently being rendered, outermost first.
    /// A constructor is spelled with its enclosing type's simple name, which the
    /// `<init>` JVM name does not carry, so the renderer tracks it here.
    enclosing: Vec<String>,
}

impl<'a> Generator<'a> {
    fn record(&mut self, node: AstNodeId, provenance: &AstProvenance, start: (u64, u32, u32)) {
        let end = self.writer.output.len() as u64;
        let span = self.writer.span_from(start, end);
        self.mappings.push(GeneratedSourceMapping {
            node_id: node,
            span,
            provenance: provenance.clone(),
        });
    }

    fn degrade(&mut self, status: GeneratedUnitStatus) {
        self.status = GeneratedUnitStatus::worst(self.status, status);
    }

    /// 渲染一个类型声明（含成员）为一个类文件体。
    fn render_type_declaration(&mut self, id: AstNodeId) {
        let Some(node) = self.ast.node(id) else {
            return;
        };
        let AstNodeKind::TypeDeclaration(decl) = &node.kind else {
            self.render_node(id);
            return;
        };
        let start = self.writer.begin();
        self.render_annotations(&decl.annotations);
        // 修饰符必须前缀声明头；独立成行会产出 `public\nclass X {` 这样的非 Java 文本。
        let modifiers = format_modifiers(&decl.modifiers);
        let head = match decl.class_kind {
            JavaClassKind::Interface => format!("interface {}", decl.name),
            JavaClassKind::Annotation => format!("@interface {}", decl.name),
            JavaClassKind::Enum => format!("enum {}", decl.name),
            JavaClassKind::Record => format!("record {}", decl.name),
            JavaClassKind::Unknown => {
                format!("/* classveil: unknown type kind */ class {}", decl.name)
            }
            JavaClassKind::Class => format!("class {}", decl.name),
        };
        // A generic type declares its formals between the name and the head
        // (JLS 8.1.4); without them a body that uses a bound cannot compile.
        let formals = if decl.formal_type_parameters.is_empty() {
            String::new()
        } else {
            format!("<{}>", decl.formal_type_parameters.join(", "))
        };
        let head = format!("{head}{formals}");
        let mut extends = String::new();
        if let Some(super_id) = decl.superclass {
            let text = self.render_type_inline(super_id);
            if !text.is_empty() {
                extends = format!(" extends {text}");
            }
        }
        let mut implements = String::new();
        if !decl.interfaces.is_empty()
            && matches!(
                decl.class_kind,
                JavaClassKind::Class | JavaClassKind::Enum | JavaClassKind::Record
            )
        {
            let list: Vec<String> = decl
                .interfaces
                .iter()
                .map(|i| self.render_type_inline(*i))
                .collect();
            implements = format!(" implements {}", list.join(", "));
        } else if !decl.interfaces.is_empty() {
            let list: Vec<String> = decl
                .interfaces
                .iter()
                .map(|i| self.render_type_inline(*i))
                .collect();
            implements = format!(" extends {}", list.join(", "));
        }
        self.writer
            .line(&format!("{modifiers}{head}{extends}{implements} {{"));
        self.writer.indentation += 1;
        // A constructor is spelled with its enclosing type's simple name, so the
        // name sits on the stack for every member rendered inside this type.
        self.enclosing.push(decl.name.clone());
        // Enum constants open the body, comma separated and closed by a semicolon
        // (JLS 8.9.1). The semicolon is legal with nothing after it, so one
        // spelling covers both shapes instead of guessing which was written.
        if !decl.enum_constants.is_empty() {
            self.writer
                .line(&format!("{};", decl.enum_constants.join(", ")));
        }
        for member in &decl.members {
            self.render_member(*member);
        }
        self.enclosing.pop();
        for nested in &decl.nested_types {
            self.render_node(*nested);
        }
        self.writer.indentation -= 1;
        self.writer.line("}");
        self.record(id, &node.header.provenance, start);
    }

    /// Renders an anonymous class body as one `{ ... }` block of text.
    ///
    /// Members are line-oriented declarations the writer emits in place, so the body
    /// is built in a scratch buffer and re-indented into the expression that owns it.
    /// The mappings those members recorded address that buffer rather than the unit,
    /// so they leave with it, which is the same trade a lambda body's text makes (§12).
    fn anonymous_body(&mut self, declaration: AstNodeId) -> String {
        let empty = "{ }".to_string();
        let Some(node) = self.ast.node(declaration) else {
            return empty;
        };
        let AstNodeKind::TypeDeclaration(decl) = &node.kind else {
            return empty;
        };
        let members = decl.members.clone();
        let name = decl.name.clone();
        let pad = " ".repeat(self.writer.indentation * self.writer.indent_width);
        let separator = self.options.formatting.line_separator;
        let mappings = self.mappings.len();
        let outer = std::mem::replace(
            &mut self.writer,
            SourceWriter::new(&self.options.formatting),
        );
        self.writer.indentation = 1;
        self.enclosing.push(name);
        for member in members {
            self.render_member(member);
        }
        self.enclosing.pop();
        let text = std::mem::replace(&mut self.writer, outer).output;
        self.mappings.truncate(mappings);
        let mut out = String::from("{");
        for line in text.lines() {
            out.push_str(separator);
            if !line.trim().is_empty() {
                out.push_str(&pad);
                out.push_str(line);
            }
        }
        out.push_str(separator);
        out.push_str(&pad);
        out.push('}');
        out
    }

    fn render_member(&mut self, id: AstNodeId) {
        let Some(node) = self.ast.node(id) else {
            return;
        };
        match &node.kind {
            AstNodeKind::Field(field) => self.render_field(id, field),
            AstNodeKind::Method(method) => self.render_method(id, method, false),
            AstNodeKind::Constructor(method) => self.render_method(id, method, true),
            AstNodeKind::StaticInitializer(body) => {
                let start = self.writer.begin();
                self.writer.line("static {");
                self.writer.indentation += 1;
                // The body is a block; rendering it inside the block above
                // would print the braces twice.
                match self.ast.node(*body).map(|node| &node.kind) {
                    Some(AstNodeKind::Block(children)) => {
                        for child in children {
                            self.render_node(*child);
                        }
                    }
                    _ => self.render_node(*body),
                }
                self.writer.indentation -= 1;
                self.writer.line("}");
                self.record(id, &self.ast.node(id).unwrap().header.provenance, start);
            }
            other => {
                self.writer.line("/* classveil: unrendered member */");
                let _ = other;
                self.degrade(GeneratedUnitStatus::Partial);
            }
        }
    }

    fn render_field(&mut self, id: AstNodeId, field: &FieldPayload) {
        let start = self.writer.begin();
        self.render_annotations(&field.annotations);
        let ty = self.render_type_inline(field.declared_type);
        let init = field
            .initializer
            .map(|expr| format!(" = {}", self.render_expression(expr)))
            .unwrap_or_default();
        self.writer.line(&format!(
            "{}{} {}{};",
            format_modifiers(&field.modifiers),
            ty,
            field.name,
            init
        ));
        self.degrade(GeneratedUnitStatus::GeneratedWithWarnings);
        self.record(id, &self.ast.node(id).unwrap().header.provenance, start);
    }

    fn render_method(&mut self, id: AstNodeId, method: &MethodPayload, is_constructor: bool) {
        let start = self.writer.begin();
        self.render_annotations(&method.annotations);
        let mut params: Vec<String> = method
            .parameters
            .iter()
            .map(|p| self.render_parameter(*p))
            .collect();
        // ACC_VARARGS (JVMS table 4.6-A) is set only where the source wrote
        // `T...`; the compiled form is an array parameter, and it is always the
        // last one (JLS 8.4.1, 8.9.9). Without this the recovered signature says
        // `LeafBuilder[]` and reads as an array parameter the author never wrote.
        if method.is_varargs
            && let Some(last) = params.last_mut()
            && let Some(at) = last.rfind("[]")
        {
            last.replace_range(at..at + 2, "...");
        }
        let throws = if method.thrown.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = method
                .thrown
                .iter()
                .map(|t| self.render_type_inline(*t))
                .collect();
            format!(" throws {}", list.join(", "))
        };
        let head = if is_constructor {
            format!(
                "{}{}({}){throws}",
                format_modifiers(&method.modifiers),
                self.constructor_name(&method.name),
                params.join(", ")
            )
        } else {
            let ret = method
                .return_type
                .map(|t| self.render_type_inline(t))
                .unwrap_or_else(|| "void".to_string());
            // A generic method declares its formals ahead of the result type
            // (JLS 8.4.4), e.g. `<V> V pickFirst(List<V>, V)`.
            let formals = if method.formal_type_parameters.is_empty() {
                String::new()
            } else {
                format!("<{}> ", method.formal_type_parameters.join(", "))
            };
            format!(
                "{}{}{} {}({}){throws}",
                format_modifiers(&method.modifiers),
                formals,
                ret,
                method.name,
                params.join(", ")
            )
        };
        match method.body {
            Some(body) => {
                self.writer.line(&format!("{head} {{"));
                self.writer.indentation += 1;
                self.render_block_statements(body);
                self.writer.indentation -= 1;
                self.writer.line("}");
            }
            None => self.writer.line(&format!("{head};")),
        }
        self.record(id, &self.ast.node(id).unwrap().header.provenance, start);
    }

    /// 构造方法名：`<init>` 用其外层类型的简单名（JVM 名不带类名）；无外层
    /// 类型时回退到占位，绝不臆造标识符。
    fn constructor_name(&self, name: &str) -> String {
        if name == "<init>" {
            self.enclosing
                .last()
                .cloned()
                .unwrap_or_else(|| "/*constructor*/".to_string())
        } else {
            name.to_string()
        }
    }

    fn render_parameter(&mut self, id: AstNodeId) -> String {
        let Some(node) = self.ast.node(id) else {
            return "/*?*/".to_string();
        };
        if let AstNodeKind::Parameter(parameter) = &node.kind {
            let ty = self.render_type_inline(parameter.parameter_type);
            let name = parameter
                .name
                .clone()
                .unwrap_or_else(|| format!("arg{}", parameter.position));
            format!("{}{ty} {name}", format_modifiers(&parameter.modifiers))
        } else {
            "/*?*/".to_string()
        }
    }

    fn render_block_statements(&mut self, block: AstNodeId) {
        let Some(node) = self.ast.node(block) else {
            self.writer.line("/* classveil: missing block */");
            self.degrade(GeneratedUnitStatus::Partial);
            return;
        };
        match &node.kind {
            AstNodeKind::Block(children) => {
                for child in children.clone() {
                    self.render_statement(child);
                }
            }
            _ => self.render_statement(block),
        }
    }

    fn render_statement(&mut self, id: AstNodeId) {
        let Some(node) = self.ast.node(id) else {
            self.writer.line("/* classveil: unresolved statement */");
            self.degrade(GeneratedUnitStatus::Partial);
            return;
        };
        let start = self.writer.begin();
        let (text, status) = self.statement_text(id, node);
        self.writer.line(&text);
        if matches!(status, GeneratedUnitStatus::Partial) {
            self.degrade(GeneratedUnitStatus::Partial);
        }
        self.record(id, &node.header.provenance, start);
    }

    /// 生成一条语句文本（§11）。
    fn statement_text(&mut self, id: AstNodeId, node: &AstNode) -> (String, GeneratedUnitStatus) {
        let mut warn = GeneratedUnitStatus::Generated;
        let text = match &node.kind {
            // 块体语句统一走 block_of 的多行缩进渲染，避免嵌套层级写死。
            AstNodeKind::Block(_) => self.block_of(id),
            AstNodeKind::ExpressionStatement(expr) => {
                format!("{};", self.render_expression(*expr))
            }
            AstNodeKind::LocalVariableDeclaration(local) => {
                let ty = self.render_type_inline(local.declared_type);
                let decls: Vec<String> = local
                    .declarators
                    .iter()
                    .map(|d| match &d.initializer {
                        Some(expr) => format!("{} = {}", d.name, self.render_expression(*expr)),
                        None => d.name.clone(),
                    })
                    .collect();
                format!("{} {};", ty, decls.join(", "))
            }
            AstNodeKind::If {
                condition,
                then,
                else_branch,
            } => {
                let cond = self.render_expression(*condition);
                let then_block = self.block_of(*then);
                let mut text = format!("if ({cond}) {then_block}");
                if let Some(else_id) = else_branch {
                    let else_block = self.block_of(*else_id);
                    text.push_str(&format!(" else {else_block}"));
                }
                text
            }
            AstNodeKind::Switch {
                selector, cases, ..
            } => {
                let sel = self.render_expression(*selector);
                let mut text = format!("switch ({sel}) {{");
                let outer = self.indent_str();
                self.writer.indentation += 1;
                for case in cases {
                    text.push('\n');
                    text.push_str(&self.indent_str());
                    text.push_str(&self.render_case(*case));
                }
                self.writer.indentation -= 1;
                text.push('\n');
                text.push_str(&outer);
                text.push('}');
                warn = GeneratedUnitStatus::GeneratedWithWarnings;
                text
            }
            AstNodeKind::Loop(loop_payload) => self.loop_text(loop_payload),
            AstNodeKind::Break { label } => format!(
                "break{};",
                label.as_ref().map(|l| format!(" {l}")).unwrap_or_default()
            ),
            AstNodeKind::Continue { label } => format!(
                "continue{};",
                label.as_ref().map(|l| format!(" {l}")).unwrap_or_default()
            ),
            AstNodeKind::Labeled { name, statement } => {
                let inner = self
                    .statement_text(*statement, self.ast.node(*statement).unwrap())
                    .0;
                format!("{name}: {inner}")
            }
            AstNodeKind::Return { value } => match value {
                Some(expr) => format!("return {};", self.render_expression(*expr)),
                None => "return;".to_string(),
            },
            AstNodeKind::Throw(expr) => format!("throw {};", self.render_expression(*expr)),
            AstNodeKind::Synchronized { lock, body } => {
                let l = self.render_expression(*lock);
                let block = self.block_of(*body);
                format!("synchronized ({l}) {block}")
            }
            AstNodeKind::Assert { condition, detail } => {
                let c = self.render_expression(*condition);
                match detail {
                    Some(d) => format!("assert {c} : {};", self.render_expression(*d)),
                    None => format!("assert {c};"),
                }
            }
            AstNodeKind::EmptyStatement => ";".to_string(),
            AstNodeKind::Try(payload) => self.try_text(payload),
            AstNodeKind::UnknownStatement(reason) => {
                warn = GeneratedUnitStatus::Partial;
                format!(
                    "/* classveil: unknown statement: {} */",
                    comment_reason(reason)
                )
            }
            AstNodeKind::Yield(expr) => format!("yield {};", self.render_expression(*expr)),
            _ => {
                warn = GeneratedUnitStatus::Partial;
                let _ = id;
                "/* classveil: unrendered statement */".to_string()
            }
        };
        (text, warn)
    }

    fn loop_text(&mut self, loop_payload: &LoopPayload) -> String {
        let body = self.block_of(loop_payload.body);
        match loop_payload.shape {
            super::ast::LoopShape::While => {
                let cond = loop_payload
                    .condition
                    .map(|c| self.render_expression(c))
                    .unwrap_or_else(|| "true".to_string());
                format!("while ({cond}) {body}")
            }
            super::ast::LoopShape::DoWhile => {
                let cond = loop_payload
                    .condition
                    .map(|c| self.render_expression(c))
                    .unwrap_or_else(|| "false".to_string());
                format!("do {body} while ({cond});")
            }
            super::ast::LoopShape::For => {
                let init: Vec<String> = loop_payload
                    .init
                    .iter()
                    .map(|i| self.render_expression(*i))
                    .collect();
                let cond = loop_payload
                    .condition
                    .map(|c| self.render_expression(c))
                    .unwrap_or_default();
                let update: Vec<String> = loop_payload
                    .update
                    .iter()
                    .map(|u| self.render_expression(*u))
                    .collect();
                format!(
                    "for ({}; {cond}; {}) {body}",
                    init.join(", "),
                    update.join(", ")
                )
            }
            super::ast::LoopShape::EnhancedFor => {
                let var = loop_payload
                    .foreach_variable
                    .map(|v| self.enhanced_for_element(v))
                    .unwrap_or_else(|| "?".to_string());
                let iter = loop_payload
                    .foreach_iterable
                    .map(|v| self.render_expression(v))
                    .unwrap_or_else(|| "?".to_string());
                format!("for ({var} : {iter}) {body}")
            }
            super::ast::LoopShape::Unknown => {
                self.degrade(GeneratedUnitStatus::Partial);
                format!("/* classveil: unknown loop shape */ while (false) {body}")
            }
        }
    }

    /// The element of an enhanced `for`: the type and name the source declared,
    /// without the `= it.next()` the compiler wrote and the author never spelled.
    ///
    /// The recovery hands over the statement the element was declared by, which is
    /// the one node carrying both halves. Printed as a statement it would close the
    /// loop header with a `;`, so the declarators are spelled out here.
    fn enhanced_for_element(&mut self, id: super::ast::AstNodeId) -> String {
        let declared = self.ast.node(id).map(|node| node.kind.clone());
        if let Some(super::ast::AstNodeKind::LocalVariableDeclaration(local)) = declared {
            let names: Vec<&str> = local
                .declarators
                .iter()
                .map(|declarator| declarator.name.as_str())
                .collect();
            if !names.is_empty() {
                let ty = self.render_type_inline(local.declared_type);
                return format!("{ty} {}", names.join(", "));
            }
        }
        self.render_expression(id)
    }

    fn try_text(&mut self, payload: &super::ast::TryPayload) -> String {
        let body = self.block_of(payload.body);
        let mut text = String::new();
        if !payload.resources.is_empty() {
            let resources: Vec<String> = payload
                .resources
                .iter()
                .map(|r| self.render_resource(*r))
                .collect();
            text.push_str(&format!("try ({}) {body}", resources.join("; ")));
        } else {
            text.push_str(&format!("try {body}"));
        }
        for catch in &payload.catches {
            text.push_str(&format!(" {}", self.render_catch(*catch)));
        }
        if let Some(finally) = payload.finally {
            let block = self.block_of(finally);
            text.push_str(&format!(" finally {block}"));
        }
        text
    }

    fn render_resource(&mut self, id: AstNodeId) -> String {
        match &self.ast.node(id).map(|n| &n.kind) {
            Some(AstNodeKind::ResourceDeclaration(resource)) => {
                let ty = self.render_type_inline(resource.declared_type);
                let init = self.render_expression(resource.initializer);
                format!("{} {} = {}", ty, resource.name, init)
            }
            _ => "/*?*/".to_string(),
        }
    }

    fn render_catch(&mut self, id: AstNodeId) -> String {
        let Some(node) = self.ast.node(id) else {
            return "catch (Exception /*?*/) {}".to_string();
        };
        if let AstNodeKind::Catch(catch) = &node.kind {
            let ty = self.render_type_inline(catch.catch_type);
            let param = catch
                .parameter_name
                .clone()
                .unwrap_or_else(|| "e".to_string());
            let block = self.block_of(catch.body);
            format!("catch ({ty} {param}) {block}")
        } else {
            "/*?*/".to_string()
        }
    }

    fn render_case(&mut self, id: AstNodeId) -> String {
        let Some(node) = self.ast.node(id) else {
            return "default: break;".to_string();
        };
        if let AstNodeKind::SwitchCase { labels, body, .. } = &node.kind {
            let head = if labels.is_empty() {
                "default:".to_string()
            } else {
                let list: Vec<String> = labels
                    .iter()
                    .map(|l| format!("case {}:", self.render_expression(*l)))
                    .collect();
                list.join(" ")
            };
            // Each statement of the group sits on its own line under the
            // label, the way the source laid them out.
            let mut text = head;
            self.writer.indentation += 1;
            for statement in body {
                let Some(node) = self.ast.node(*statement) else {
                    continue;
                };
                let (line, _) = self.statement_text(*statement, node);
                text.push_str(&format!("\n{}{}", self.indent_str(), line));
            }
            self.writer.indentation -= 1;
            text
        } else {
            "default: break;".to_string()
        }
    }

    /// 把一个块节点渲染成多行 `{ ... }` 文本。
    ///
    /// 起始 `{` 由调用方拼在持有它的语句头之后（`while (c) {`、`try {`、
    /// `} catch (E e) {`），块体每条语句独占一行、缩进到持有者层级 +1，闭合
    /// `}` 回到持有者层级——统一 Nest Context，缩进由渲染器管理而非写死
    /// （JRX-CORE-011 §9.3）。`finally` 包装节点先解包再渲染其内部块
    /// （M4-008 §13）。
    fn block_of(&mut self, id: AstNodeId) -> String {
        if let Some(inner) = self.ast.node(id).and_then(|n| match &n.kind {
            AstNodeKind::Finally(block) => Some(*block),
            _ => None,
        }) {
            return self.block_of(inner);
        }
        let Some(node) = self.ast.node(id) else {
            return "{ }".to_string();
        };
        // 先把子节点拷出：`node` 借用 self，随后 braced_block 需要 &mut self。
        let children: Vec<AstNodeId> = match &node.kind {
            AstNodeKind::Block(children) => children.clone(),
            _ => vec![id],
        };
        self.braced_block(&children)
    }

    /// 把一组语句渲染成大括号块体：每条语句独占一行、缩进到当前语句层级 +1，
    /// 闭合 `}` 回到当前层级；空体折成内联 `{ }`。子生成器的 Source Map 落在
    /// 临时缓冲区、与最终产物偏移不一致，故与原实现一样不并入映射表。
    fn braced_block(&mut self, children: &[AstNodeId]) -> String {
        let base = self.writer.indentation;
        let mut body = Generator {
            ast: self.ast,
            writer: SourceWriter::new(&self.options.formatting),
            mappings: Vec::new(),
            status: GeneratedUnitStatus::Generated,
            options: self.options,
            enclosing: self.enclosing.clone(),
        };
        body.writer.indentation = base + 1;
        for child in children {
            body.render_statement(*child);
        }
        let inner = std::mem::take(&mut body.writer.output);
        self.degrade(body.status);
        if inner.trim().is_empty() {
            return "{ }".to_string();
        }
        let pad = " ".repeat(base * self.writer.indent_width);
        format!("{{\n{inner}{pad}}}")
    }

    /// 注解逐行前缀输出（M4-008 §7）：已建模的注解不得静默丢弃（ADR-087）。
    fn render_annotations(&mut self, annotations: &[AstNodeId]) {
        for annotation in annotations {
            let text = self.render_expression(*annotation);
            self.writer.line(&text);
        }
    }

    fn indent_str(&self) -> String {
        " ".repeat(self.writer.indentation * self.writer.indent_width)
    }

    // --- 表达式渲染（§10） ---

    fn render_expression(&mut self, id: AstNodeId) -> String {
        let Some(node) = self.ast.node(id) else {
            self.degrade(GeneratedUnitStatus::Partial);
            return "/* classveil: unresolved expression */".to_string();
        };
        match &node.kind {
            AstNodeKind::Literal(literal) => literal.text.clone(),
            AstNodeKind::Name(name) => name.name.clone(),
            AstNodeKind::This { qualifier } => match qualifier {
                Some(owner) => format!("{owner}.this"),
                None => "this".to_string(),
            },
            AstNodeKind::Super => "super".to_string(),
            AstNodeKind::PrimitiveType(text)
            | AstNodeKind::NamedType(text)
            | AstNodeKind::TypeVariable(text) => text.clone(),
            AstNodeKind::ArrayType {
                element,
                dimensions,
            } => {
                let base = self.render_type_inline(*element);
                format!("{base}{}", "[]".repeat(*dimensions as usize))
            }
            AstNodeKind::GenericType { raw, arguments } => {
                let args: Vec<String> = arguments
                    .iter()
                    .map(|a| self.render_type_inline(*a))
                    .collect();
                if args.is_empty() {
                    raw.clone()
                } else {
                    format!("{raw}<{}>", args.join(", "))
                }
            }
            AstNodeKind::Wildcard { bound, super_bound } => match bound {
                Some(id) => {
                    let bound = self.render_type_inline(*id);
                    let keyword = if *super_bound { "super" } else { "extends" };
                    format!("? {keyword} {bound}")
                }
                None => "?".to_string(),
            },
            AstNodeKind::UnionType(children) => {
                let parts: Vec<String> = children
                    .iter()
                    .map(|c| self.render_type_inline(*c))
                    .collect();
                parts.join(" | ")
            }
            AstNodeKind::Annotation(annotation) => {
                let name = self.render_type_inline(annotation.annotation_type);
                if annotation.values.is_empty() {
                    format!("@{name}")
                } else {
                    let items: Vec<String> = annotation
                        .values
                        .iter()
                        .map(|(key, value)| format!("{key} = {}", self.render_expression(*value)))
                        .collect();
                    format!("@{name}({})", items.join(", "))
                }
            }
            AstNodeKind::UnknownType => "/*?*/".to_string(),
            AstNodeKind::FieldAccess {
                receiver,
                name,
                is_super,
            } => {
                let qualifier = receiver
                    .map(|r| self.render_postfix_receiver(r))
                    .unwrap_or_else(|| {
                        if *is_super {
                            "super".to_string()
                        } else {
                            String::new()
                        }
                    });
                if qualifier.is_empty() {
                    name.clone()
                } else {
                    format!("{qualifier}.{name}")
                }
            }
            AstNodeKind::ArrayAccess { array, index } => {
                // An array creation is the one primary that cannot be an
                // array-access base unaided: `new int[2][0]` parses as an
                // element of a two-dimensional array *type*, and javac answers
                // "unexpected type". A name, a call or another access is
                // already unambiguous, so only the creation is wrapped.
                let base = self.render_expression(*array);
                let creation = self
                    .ast
                    .node(*array)
                    .is_some_and(|node| matches!(node.kind, AstNodeKind::NewArray { .. }));
                let base = if creation { format!("({base})") } else { base };
                format!("{base}[{}]", self.render_expression(*index))
            }
            AstNodeKind::MethodInvocation(invocation) => {
                let args: Vec<String> = invocation
                    .arguments
                    .iter()
                    .map(|a| self.render_expression(*a))
                    .collect();
                let joined = args.join(", ");
                match invocation.receiver {
                    // An empty name is a chained `super(...)` / `this(...)`: no
                    // member selector, so no dot between receiver and parens.
                    Some(receiver) if invocation.name.is_empty() => {
                        format!("{}({joined})", self.render_postfix_receiver(receiver))
                    }
                    Some(receiver) => format!(
                        "{}.{}({joined})",
                        self.render_postfix_receiver(receiver),
                        invocation.name
                    ),
                    None => {
                        let owner = invocation
                            .qualifier
                            .as_deref()
                            .map(|owner| format!("{owner}."))
                            .unwrap_or_default();
                        format!("{owner}{}({joined})", invocation.name)
                    }
                }
            }
            AstNodeKind::NewInstance {
                created,
                arguments,
                body,
            } => {
                let args: Vec<String> = arguments
                    .iter()
                    .map(|a| self.render_expression(*a))
                    .collect();
                let head = format!(
                    "new {}({})",
                    self.render_type_inline(*created),
                    args.join(", ")
                );
                match body {
                    // JLS 15.9.5: the class an anonymous `new` created is written as
                    // the body that follows the expression, never as a file of its own.
                    Some(declaration) => format!("{head} {}", self.anonymous_body(*declaration)),
                    None => head,
                }
            }
            AstNodeKind::NewArray {
                element,
                dimensions,
                empty_dimensions,
                initializer,
            } => {
                let base = self.render_type_inline(*element);
                let trailing = "[]".repeat(*empty_dimensions as usize);
                if initializer.is_empty() {
                    let dims: Vec<String> = dimensions
                        .iter()
                        .map(|d| format!("[{}]", self.render_expression(*d)))
                        .collect();
                    format!("new {base}{}{trailing}", dims.join(""))
                } else {
                    let items: Vec<String> = initializer
                        .iter()
                        .map(|i| self.render_expression(*i))
                        .collect();
                    format!("new {base}{trailing} {{ {} }}", items.join(", "))
                }
            }
            AstNodeKind::Binary {
                left,
                operator,
                right,
            } => {
                let l = self.render_operand(*left, operator, true);
                let r = self.render_operand(*right, operator, false);
                format!("{l} {operator} {r}")
            }
            AstNodeKind::Unary {
                operator,
                prefix,
                operand,
            } => {
                let o = self.render_operand(*operand, operator, true);
                if *prefix {
                    format!("{operator}{o}")
                } else {
                    format!("{o}{operator}")
                }
            }
            AstNodeKind::Assignment {
                target,
                operator,
                value,
            } => {
                let t = self.render_expression(*target);
                let v = self.render_expression(*value);
                format!("{t} {operator} {v}")
            }
            AstNodeKind::Conditional {
                condition,
                then,
                else_branch,
            } => {
                let c = self.render_expression(*condition);
                let t = self.render_expression(*then);
                let e = self.render_expression(*else_branch);
                format!("{c} ? {t} : {e}")
            }
            AstNodeKind::Cast { target, operand } => {
                let o = self.render_expression(*operand);
                let needs_parens = self.ast.node(*operand).is_some_and(|node| {
                    matches!(
                        node.kind,
                        AstNodeKind::Binary { .. }
                            | AstNodeKind::Conditional { .. }
                            | AstNodeKind::Assignment { .. }
                            | AstNodeKind::InstanceOf { .. }
                    )
                });
                let o = if needs_parens { format!("({o})") } else { o };
                format!("({}) {o}", self.render_type_inline(*target))
            }
            AstNodeKind::InstanceOf {
                operand, tested, ..
            } => {
                format!(
                    "{} instanceof {}",
                    self.render_expression(*operand),
                    self.render_type_inline(*tested)
                )
            }
            AstNodeKind::Parenthesized(inner) => format!("({})", self.render_expression(*inner)),
            AstNodeKind::ClassLiteral(ty) => format!("{}.class", self.render_type_inline(*ty)),
            AstNodeKind::ArrayInitializer(items) => {
                let list: Vec<String> = items.iter().map(|i| self.render_expression(*i)).collect();
                format!("{{ {} }}", list.join(", "))
            }
            AstNodeKind::Lambda { parameters, body } => {
                let params = parameters.join(", ");
                format!("({params}) -> {}", self.block_of(*body))
            }
            AstNodeKind::MethodReference { qualifier, name } => {
                format!("{}::{name}", self.render_expression(*qualifier))
            }
            AstNodeKind::UnknownExpression(reason) => {
                self.degrade(GeneratedUnitStatus::Partial);
                format!(
                    "/* classveil: unknown expression: {} */",
                    comment_reason(reason)
                )
            }
            other => {
                self.degrade(GeneratedUnitStatus::Partial);
                let _ = other;
                "/* classveil: unrendered expression */".to_string()
            }
        }
    }

    /// 按运算符优先级决定是否给操作数加括号（§10.3/§10.4）。
    fn render_operand(&mut self, id: AstNodeId, parent_operator: &str, left: bool) -> String {
        let rendered = self.render_expression(id);
        let Some(node) = self.ast.node(id) else {
            return rendered;
        };
        // `instanceof` binds looser than `!`, so `!x instanceof Y` means
        // `(!x) instanceof Y` in Java; the engine's intent is `!(x instanceof Y)`
        // and the operand check must cover it (§10.3, JLS 15.15.4).
        let child_may_need_parens = matches!(
            node.kind,
            AstNodeKind::Binary { .. }
                | AstNodeKind::InstanceOf { .. }
                | AstNodeKind::Conditional { .. }
        );
        if child_may_need_parens
            && precedence(parent_operator) > 0
            && !is_strongly_bound(&node.kind)
        {
            let child_precedence = match &node.kind {
                AstNodeKind::Binary { operator, .. } => precedence(operator),
                AstNodeKind::InstanceOf { .. } => precedence("instanceof"),
                AstNodeKind::Conditional { .. } => 0,
                _ => 0,
            };
            let parent_precedence = precedence(parent_operator);
            if child_precedence < parent_precedence
                || (child_precedence == parent_precedence && !left)
            {
                return format!("({rendered})");
            }
        }
        rendered
    }

    /// Renders one receiver for a postfix selector (`.method()` / `.field`).
    /// JLS 15.20: a primary followed by a selector needs no parentheses,
    /// but a cast, unary, binary, conditional or instanceof expression has
    /// lower precedence than `.` and must be wrapped so that
    /// `((Type) expr).method()` is not parsed as `(Type) expr.method()`
    /// (§10.3, JLS 15.15–15.16).
    fn render_postfix_receiver(&mut self, id: AstNodeId) -> String {
        let rendered = self.render_expression(id);
        let needs_parens = self.ast.node(id).is_some_and(|node| {
            matches!(
                node.kind,
                AstNodeKind::Cast { .. }
                    | AstNodeKind::Unary { .. }
                    | AstNodeKind::Binary { .. }
                    | AstNodeKind::Conditional { .. }
                    | AstNodeKind::InstanceOf { .. }
                    | AstNodeKind::Assignment { .. }
            )
        });
        if needs_parens {
            format!("({rendered})")
        } else {
            rendered
        }
    }

    fn render_node(&mut self, id: AstNodeId) {
        let Some(node) = self.ast.node(id) else {
            return;
        };
        match &node.kind {
            AstNodeKind::TypeDeclaration(_) => self.render_type_declaration(id),
            AstNodeKind::Method(_)
            | AstNodeKind::Constructor(_)
            | AstNodeKind::StaticInitializer(_)
            | AstNodeKind::Field(_) => self.render_member(id),
            _ => {
                let start = self.writer.begin();
                let (text, status) = self.statement_text(id, node);
                self.writer.line(&text);
                if matches!(status, GeneratedUnitStatus::Partial) {
                    self.degrade(GeneratedUnitStatus::Partial);
                }
                self.record(id, &node.header.provenance, start);
            }
        }
    }

    fn render_type_inline(&mut self, id: AstNodeId) -> String {
        self.render_expression(id)
    }
}

/// Reason text as it may legally sit inside a `/* … */` comment.
///
/// A placeholder now spells the engine's own explanation, and explanations are
/// written for diagnostics, not for Java: one carrying `*/` (a descriptor, a
/// path) would close the comment and take the rest of the method with it, and a
/// newline would leave the tail outside it. Both are neutralised so the damage
/// stays a comment.
fn comment_reason(reason: &str) -> String {
    let mut spelled = String::with_capacity(reason.len());
    let mut chars = reason.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\n' | '\r' => spelled.push(' '),
            '*' if chars.peek().is_some_and(|next| *next == '/') => {
                spelled.push_str("* /");
                chars.next();
            }
            other => spelled.push(other),
        }
    }
    spelled
}

/// 修饰符文本（visibility + 关键字）。
fn format_modifiers(modifiers: &JavaModifierSet) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(visibility) = modifiers.visibility.keyword() {
        parts.push(visibility.to_string());
    }
    for flag in &modifiers.flags {
        parts.push(flag.keyword().to_string());
    }
    let joined = parts.join(" ");
    if joined.is_empty() {
        String::new()
    } else {
        format!("{joined} ")
    }
}

/// 运算符优先级（越大越紧）。
fn precedence(operator: &str) -> u8 {
    match operator {
        "||" => 1,
        "&&" => 2,
        "|" => 3,
        "^" => 4,
        "&" => 5,
        "==" | "!=" => 6,
        "<" | ">" | "<=" | ">=" | "instanceof" => 7,
        "<<" | ">>" | ">>>" => 8,
        "+" | "-" => 9,
        "*" | "/" | "%" => 10,
        _ => 11,
    }
}

/// 强结合节点（字面量/名字/调用）无需括号。
fn is_strongly_bound(kind: &AstNodeKind) -> bool {
    matches!(
        kind,
        AstNodeKind::Literal(_)
            | AstNodeKind::Name(_)
            | AstNodeKind::This { .. }
            | AstNodeKind::MethodInvocation(_)
            | AstNodeKind::ArrayAccess { .. }
            | AstNodeKind::Parenthesized(_)
            | AstNodeKind::UnknownExpression(_)
    )
}

// ---------------------------------------------------------------------------
// 入口（§20）
// ---------------------------------------------------------------------------

/// 从 AST 生成源码（§5）。
pub fn generate_source(
    request: SourceGenerationRequest<'_>,
) -> super::RecoveryOutcome<SourceGenerationResult> {
    let ast = request.ast;
    let mut generated_units: Vec<GeneratedCompilationUnit> = Vec::new();
    let mut aggregate = SourceGenerationStatus::Complete;

    // 每个顶层类型声明生成一个单元（PerClass）。
    for unit_id in &ast.compilation_units {
        let Some(node) = ast.node(*unit_id) else {
            continue;
        };
        if let AstNodeKind::CompilationUnit(payload) = &node.kind {
            for decl in &payload.declarations {
                let Some(decl_node) = ast.node(*decl) else {
                    continue;
                };
                let AstNodeKind::TypeDeclaration(type_decl) = &decl_node.kind else {
                    continue;
                };
                let package_name: Option<String> = payload.package.and_then(|pid| {
                    ast.node(pid).and_then(|n| match &n.kind {
                        AstNodeKind::Package(name) => Some(name.clone()),
                        _ => None,
                    })
                });
                let mut generator = Generator {
                    ast,
                    writer: SourceWriter::new(&request.options.formatting),
                    mappings: Vec::new(),
                    status: GeneratedUnitStatus::Generated,
                    options: &request.options,
                    enclosing: Vec::new(),
                };
                if let Some(package) = &package_name {
                    generator.writer.line(&format!("package {package};"));
                    generator.writer.newline();
                }
                // import 子节点必须输出，否则 AST 中的导入声明被静默丢弃。
                let mut imported = false;
                for import in &payload.imports {
                    if let Some(AstNodeKind::Import(name)) = ast.node(*import).map(|n| &n.kind) {
                        generator.writer.line(&format!("import {name};"));
                        imported = true;
                    }
                }
                if imported {
                    generator.writer.newline();
                }
                generator.render_type_declaration(*decl);
                let source = generator.writer.output;
                let source_map = if request.options.source_mapping {
                    Some(GeneratedSourceMap {
                        mappings: generator.mappings.clone(),
                    })
                } else {
                    None
                };
                aggregate = SourceGenerationStatus::worst(
                    aggregate,
                    match generator.status {
                        GeneratedUnitStatus::Generated => SourceGenerationStatus::Complete,
                        GeneratedUnitStatus::GeneratedWithWarnings => {
                            SourceGenerationStatus::Complete
                        }
                        GeneratedUnitStatus::Partial => SourceGenerationStatus::Partial,
                        GeneratedUnitStatus::Unsupported => SourceGenerationStatus::Unsupported,
                        GeneratedUnitStatus::Failed => SourceGenerationStatus::Failed,
                    },
                );
                generated_units.push(GeneratedCompilationUnit {
                    unit_id: format!("unit:{}", type_decl.binary_name),
                    file_name: format!("{}.java", type_decl.name),
                    package_name,
                    source,
                    source_map,
                    status: generator.status,
                });
            }
        }
    }

    let statistics = RecoveryStatistics {
        source_lines: u32::try_from(
            generated_units
                .iter()
                .map(|unit| unit.source.lines().count())
                .sum::<usize>(),
        )
        .unwrap_or(u32::MAX),
        ast_nodes: u32::try_from(ast.nodes.len()).unwrap_or(u32::MAX),
        ..RecoveryStatistics::default()
    };
    let diagnostics: Vec<RecoveryDiagnostic> = if aggregate == SourceGenerationStatus::Complete {
        Vec::new()
    } else {
        vec![RecoveryDiagnostic::info(
            super::RecoveryStage::Generation,
            codes::RCV_GEN_001,
            "source generation completed with unknown/unrendered nodes preserved as comments (§17.3)",
        )]
    };
    let result = SourceGenerationResult {
        generated_units,
        status: aggregate,
        diagnostics: diagnostics.clone(),
        statistics,
    };
    super::RecoveryOutcome::with_status(
        aggregate_status_to_recovery(aggregate),
        Some(result),
        diagnostics,
        statistics,
    )
}

use super::diagnostics::codes;

/// 映射生成阶段状态到子系统状态。
fn aggregate_status_to_recovery(status: SourceGenerationStatus) -> super::RecoveryStatus {
    match status {
        SourceGenerationStatus::Complete => super::RecoveryStatus::Complete,
        SourceGenerationStatus::Partial => super::RecoveryStatus::Partial,
        SourceGenerationStatus::Approximate => super::RecoveryStatus::Approximate,
        SourceGenerationStatus::Unsupported => super::RecoveryStatus::Unsupported,
        SourceGenerationStatus::Failed => super::RecoveryStatus::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::ast::{
        AnnotationPayload, AstNodeHeader, AstNodeStatus, CatchPayload, CompilationUnitPayload,
        JavaAstId, JavaAstSourceMap, JavaAstStatus, JavaSymbolTable, LiteralPayload,
        LocalVariablePayload, LoopShape, MethodInvocationPayload, NamePayload, ParameterPayload,
        ResourcePayload, TryPayload, TypeDeclarationPayload, VariableDeclarator,
    };
    use crate::recovery::model::{
        JavaClassKind, JavaModifier, JavaModifierSet, SemanticConfidence, Visibility,
    };

    /// 只追加节点的 arena：子先于父加入，让单个测试能自下而上写完整个模型
    /// （JRX-M4-008 §5）。
    struct Arena {
        nodes: Vec<AstNode>,
    }

    impl Arena {
        fn add(&mut self, kind: AstNodeKind) -> AstNodeId {
            let id = AstNodeId(self.nodes.len() as u64);
            self.nodes.push(node(id.0, kind));
            id
        }
    }

    fn declared(visibility: Visibility, flags: Vec<JavaModifier>) -> JavaModifierSet {
        JavaModifierSet { visibility, flags }
    }

    fn ast_of(nodes: Vec<AstNode>, root: AstNodeId) -> JavaAst {
        JavaAst {
            ast_id: JavaAstId("ast:Full".to_string()),
            language_version: super::super::exception::JavaLanguageVersion::Java8,
            nodes,
            compilation_units: vec![root],
            symbol_table: JavaSymbolTable::default(),
            source_map: JavaAstSourceMap::default(),
            diagnostics: Vec::new(),
            status: JavaAstStatus::Complete,
        }
    }

    fn prov() -> AstProvenance {
        AstProvenance {
            bytecode_offsets: Vec::new(),
            method_id: None,
            expression_ids: Vec::new(),
            statement_ids: Vec::new(),
            source_refs: Vec::new(),
        }
    }

    fn header(id: u64) -> AstNodeHeader {
        AstNodeHeader {
            node_id: AstNodeId(id),
            provenance: prov(),
            confidence: SemanticConfidence::High,
            status: AstNodeStatus::Complete,
        }
    }

    fn node(id: u64, kind: AstNodeKind) -> AstNode {
        AstNode {
            header: header(id),
            kind,
        }
    }

    /// `class Foo { static int bar() { return 1; } }` as an AST arena.
    fn method_ast(unknown: bool) -> JavaAst {
        let method_id =
            crate::recovery::model::JavaMethodId::build("method", &["Foo", "bar", "()I"]);
        let body_statement = if unknown {
            AstNodeKind::UnknownStatement("opaque".to_string())
        } else {
            AstNodeKind::Return {
                value: Some(AstNodeId(0)),
            }
        };
        let nodes = vec![
            node(
                0,
                AstNodeKind::Literal(LiteralPayload {
                    text: "1".to_string(),
                }),
            ),
            node(1, body_statement),
            node(2, AstNodeKind::Block(vec![AstNodeId(1)])),
            node(
                3,
                AstNodeKind::Method(MethodPayload {
                    formal_type_parameters: Vec::new(),
                    name: "bar".to_string(),
                    method_id,
                    return_type: Some(AstNodeId(5)),
                    parameters: Vec::new(),
                    thrown: Vec::new(),
                    modifiers: JavaModifierSet::default(),
                    body: Some(AstNodeId(2)),
                    is_varargs: false,
                    annotations: Vec::new(),
                }),
            ),
            node(
                4,
                AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
                    formal_type_parameters: Vec::new(),
                    enum_constants: Vec::new(),
                    name: "Foo".to_string(),
                    binary_name: "Foo".to_string(),
                    class_kind: JavaClassKind::Class,
                    modifiers: JavaModifierSet::default(),
                    superclass: None,
                    interfaces: Vec::new(),
                    type_parameters: Vec::new(),
                    members: vec![AstNodeId(3)],
                    nested_types: Vec::new(),
                    annotations: Vec::new(),
                }),
            ),
            node(5, AstNodeKind::PrimitiveType("int".to_string())),
            node(
                6,
                AstNodeKind::CompilationUnit(CompilationUnitPayload {
                    package: None,
                    imports: Vec::new(),
                    declarations: vec![AstNodeId(4)],
                }),
            ),
        ];
        JavaAst {
            ast_id: JavaAstId("ast:Foo".to_string()),
            language_version: super::super::exception::JavaLanguageVersion::Java8,
            nodes,
            compilation_units: vec![AstNodeId(6)],
            symbol_table: JavaSymbolTable::default(),
            source_map: JavaAstSourceMap::default(),
            diagnostics: Vec::new(),
            status: JavaAstStatus::Complete,
        }
    }

    fn generate(ast: &JavaAst) -> SourceGenerationResult {
        let outcome = generate_source(SourceGenerationRequest {
            ast,
            options: SourceGenerationOptions::default(),
            target: SourceGenerationTarget::default(),
        });
        outcome.result.expect("generation result")
    }

    #[test]
    fn generates_a_single_method_source() {
        let ast = method_ast(false);
        let result = generate(&ast);
        assert_eq!(result.generated_units.len(), 1);
        let source = &result.generated_units[0].source;
        assert!(source.contains("class Foo {"), "{source}");
        assert!(source.contains("int bar()"), "{source}");
        assert!(source.contains("return 1;"), "{source}");
        assert_eq!(result.generated_units[0].file_name, "Foo.java");
        assert_eq!(result.status, SourceGenerationStatus::Complete);
    }

    #[test]
    fn generation_is_deterministic() {
        let ast = method_ast(false);
        let first = generate(&ast).generated_units[0].source.clone();
        let second = generate(&ast).generated_units[0].source.clone();
        assert_eq!(
            first, second,
            "same input must produce byte-identical source (ADR-090)"
        );
    }

    #[test]
    fn unknown_statement_is_preserved_not_dropped() {
        let ast = method_ast(true);
        let result = generate(&ast);
        let source = &result.generated_units[0].source;
        assert!(
            source.contains("unknown statement"),
            "unknown nodes become comments, never silently dropped (§17.3): {source}"
        );
        assert_eq!(
            result.status,
            SourceGenerationStatus::Partial,
            "Partial must be explicitly marked (ADR-087)"
        );
    }

    #[test]
    fn source_map_and_precedence_are_available() {
        let ast = method_ast(false);
        let result = generate(&ast);
        let map = result.generated_units[0]
            .source_map
            .as_ref()
            .expect("source map on by default");
        assert!(
            map.span_of(AstNodeId(1)).is_some(),
            "return node carries a span"
        );
        // Lower-precedence child under a higher-precedence operator must parenthesize.
        assert!(precedence("+") < precedence("*"));
        assert!(!is_strongly_bound(&AstNodeKind::PrimitiveType(
            "int".to_string()
        )));
    }

    /// 一个 reaches 冻结 AST 模型全部可渲染节点类的编译单元（JRX-M4-008
    /// §6–§13）；用于验证生成器对模型的完整性，避免下游恢复退化掩盖
    /// 生成器自身的缺分支（JRX-TECH-017 §21.2）。
    fn full_model_ast() -> JavaAst {
        let mut arena = Arena { nodes: Vec::new() };
        let method_id =
            crate::recovery::model::JavaMethodId::build("method", &["Foo", "all", "()I"]);
        // --- 类型（§6）---
        let int = arena.add(AstNodeKind::PrimitiveType("int".to_string()));
        let long = arena.add(AstNodeKind::PrimitiveType("long".to_string()));
        let string = arena.add(AstNodeKind::NamedType("String".to_string()));
        let tvar = arena.add(AstNodeKind::TypeVariable("T".to_string()));
        let int_array = arena.add(AstNodeKind::ArrayType {
            element: int,
            dimensions: 2,
        });
        let wildcard = arena.add(AstNodeKind::Wildcard {
            bound: Some(string),
            super_bound: false,
        });
        let list = arena.add(AstNodeKind::GenericType {
            raw: "List".to_string(),
            arguments: vec![wildcard],
        });
        let union = arena.add(AstNodeKind::UnionType(vec![string, tvar]));
        let base = arena.add(AstNodeKind::NamedType("Base".to_string()));
        let runnable = arena.add(AstNodeKind::NamedType("Runnable".to_string()));
        // --- 表达式（§12）---
        let one = arena.add(AstNodeKind::Literal(LiteralPayload {
            text: "1".to_string(),
        }));
        let two = arena.add(AstNodeKind::Literal(LiteralPayload {
            text: "2".to_string(),
        }));
        let count = arena.add(AstNodeKind::Name(NamePayload {
            name: "count".to_string(),
            symbol: None,
        }));
        let flag = arena.add(AstNodeKind::Name(NamePayload {
            name: "flag".to_string(),
            symbol: None,
        }));
        let rows = arena.add(AstNodeKind::Name(NamePayload {
            name: "rows".to_string(),
            symbol: None,
        }));
        let matrix = arena.add(AstNodeKind::Name(NamePayload {
            name: "matrix".to_string(),
            symbol: None,
        }));
        let this_ = arena.add(AstNodeKind::This { qualifier: None });
        let super_ = arena.add(AstNodeKind::Super);
        let field_ref = arena.add(AstNodeKind::FieldAccess {
            receiver: Some(this_),
            name: "total".to_string(),
            is_super: false,
        });
        let super_ref = arena.add(AstNodeKind::FieldAccess {
            receiver: Some(super_),
            name: "base".to_string(),
            is_super: true,
        });
        // An obscured outer member is reached by naming the instance (JLS 15.8.4),
        // which is the one spelling `this` carries a qualifier for.
        let outer_this = arena.add(AstNodeKind::This {
            qualifier: Some("Outer".to_string()),
        });
        let outer_ref = arena.add(AstNodeKind::FieldAccess {
            receiver: Some(outer_this),
            name: "total".to_string(),
            is_super: false,
        });
        let element_ref = arena.add(AstNodeKind::ArrayAccess {
            array: count,
            index: one,
        });
        let call = arena.add(AstNodeKind::MethodInvocation(MethodInvocationPayload {
            receiver: Some(count),
            qualifier: None,
            name: "compute".to_string(),
            arguments: vec![one, two],
        }));
        let created = arena.add(AstNodeKind::NewInstance {
            created: string,
            arguments: vec![one],
            body: None,
        });
        let array_init = arena.add(AstNodeKind::ArrayInitializer(vec![one, two]));
        let filled_array = arena.add(AstNodeKind::NewArray {
            element: int,
            dimensions: Vec::new(),
            empty_dimensions: 1,
            initializer: vec![one, two],
        });
        let sized_array = arena.add(AstNodeKind::NewArray {
            element: int,
            dimensions: vec![one],
            empty_dimensions: 0,
            initializer: Vec::new(),
        });
        // A creation is the one primary that cannot be an array-access base
        // unaided: `new int[1][0]` parses as an element of a two-dimensional
        // array *type*, and javac answers "unexpected type" (JLS 15.10, 15.20).
        // Recovery folds the stores javac desugars out of an array literal back
        // into the creation, so this shape only survives where the fold cannot
        // reach - and the brackets are what keeps it compiling.
        let seeded_ref = arena.add(AstNodeKind::ArrayAccess {
            array: sized_array,
            index: one,
        });
        let add_all = arena.add(AstNodeKind::MethodInvocation(MethodInvocationPayload {
            receiver: None,
            qualifier: None,
            name: "addAll".to_string(),
            arguments: vec![array_init],
        }));
        let binary = arena.add(AstNodeKind::Binary {
            left: count,
            operator: "+".to_string(),
            right: one,
        });
        let negated = arena.add(AstNodeKind::Unary {
            operator: "-".to_string(),
            prefix: true,
            operand: count,
        });
        let bumped = arena.add(AstNodeKind::Unary {
            operator: "++".to_string(),
            prefix: false,
            operand: count,
        });
        let assigned = arena.add(AstNodeKind::Assignment {
            target: field_ref,
            operator: "+=".to_string(),
            value: two,
        });
        let ternary = arena.add(AstNodeKind::Conditional {
            condition: flag,
            then: one,
            else_branch: two,
        });
        let cast = arena.add(AstNodeKind::Cast {
            target: int,
            operand: count,
        });
        let tested = arena.add(AstNodeKind::InstanceOf {
            operand: count,
            tested: string,
            pattern_name: None,
        });
        let parenthesized = arena.add(AstNodeKind::Parenthesized(binary));
        let class_literal = arena.add(AstNodeKind::ClassLiteral(string));
        let lambda_body = arena.add(AstNodeKind::Block(vec![]));
        let lambda = arena.add(AstNodeKind::Lambda {
            parameters: vec!["x".to_string()],
            body: lambda_body,
        });
        let method_ref = arena.add(AstNodeKind::MethodReference {
            qualifier: string,
            name: "valueOf".to_string(),
        });
        // --- 注解（§7）---
        let named = arena.add(AstNodeKind::Annotation(AnnotationPayload {
            annotation_type: string,
            values: vec![("value".to_string(), one)],
        }));
        let marker = arena.add(AstNodeKind::Annotation(AnnotationPayload {
            annotation_type: string,
            values: Vec::new(),
        }));
        // --- 语句（§13）---
        let expression_stmt = arena.add(AstNodeKind::ExpressionStatement(assigned));
        let plain_stmt = arena.add(AstNodeKind::ExpressionStatement(call));
        let misc_stmt = arena.add(AstNodeKind::ExpressionStatement(super_ref));
        let qualified_stmt = arena.add(AstNodeKind::ExpressionStatement(outer_ref));
        let element_stmt = arena.add(AstNodeKind::ExpressionStatement(element_ref));
        let ternary_stmt = arena.add(AstNodeKind::ExpressionStatement(ternary));
        let cast_stmt = arena.add(AstNodeKind::ExpressionStatement(cast));
        let tested_stmt = arena.add(AstNodeKind::ExpressionStatement(tested));
        let lambda_stmt = arena.add(AstNodeKind::ExpressionStatement(lambda));
        let ref_stmt = arena.add(AstNodeKind::ExpressionStatement(method_ref));
        let class_lit_stmt = arena.add(AstNodeKind::ExpressionStatement(class_literal));
        let sized_stmt = arena.add(AstNodeKind::ExpressionStatement(sized_array));
        let seeded_stmt = arena.add(AstNodeKind::ExpressionStatement(seeded_ref));
        let misc_add_all = arena.add(AstNodeKind::ExpressionStatement(add_all));
        let local = arena.add(AstNodeKind::LocalVariableDeclaration(
            LocalVariablePayload {
                declared_type: int,
                declarators: vec![
                    VariableDeclarator {
                        name: "x".to_string(),
                        initializer: Some(binary),
                    },
                    VariableDeclarator {
                        name: "y".to_string(),
                        initializer: None,
                    },
                ],
            },
        ));
        let array_local = arena.add(AstNodeKind::LocalVariableDeclaration(
            LocalVariablePayload {
                declared_type: int_array,
                declarators: vec![VariableDeclarator {
                    name: "row".to_string(),
                    initializer: Some(filled_array),
                }],
            },
        ));
        let neg_stmt = arena.add(AstNodeKind::LocalVariableDeclaration(
            LocalVariablePayload {
                declared_type: long,
                declarators: vec![VariableDeclarator {
                    name: "deep".to_string(),
                    initializer: Some(parenthesized),
                }],
            },
        ));
        let empty_stmt = arena.add(AstNodeKind::EmptyStatement);
        let void_return = arena.add(AstNodeKind::Return { value: None });
        let return_value = arena.add(AstNodeKind::Return {
            value: Some(negated),
        });
        let throw_stmt = arena.add(AstNodeKind::Throw(created));
        let then_block = arena.add(AstNodeKind::Block(vec![expression_stmt]));
        let else_block = arena.add(AstNodeKind::Block(vec![empty_stmt]));
        let if_stmt = arena.add(AstNodeKind::If {
            condition: flag,
            then: then_block,
            else_branch: Some(else_block),
        });
        let break_plain = arena.add(AstNodeKind::Break { label: None });
        let break_outer = arena.add(AstNodeKind::Break {
            label: Some("outer".to_string()),
        });
        let continue_outer = arena.add(AstNodeKind::Continue {
            label: Some("outer".to_string()),
        });
        let yield_value = arena.add(AstNodeKind::Yield(one));
        let case_label = arena.add(AstNodeKind::SwitchCase {
            labels: vec![one],
            body: vec![break_outer],
            falls_through: false,
        });
        let case_default = arena.add(AstNodeKind::SwitchCase {
            labels: Vec::new(),
            body: vec![yield_value],
            falls_through: true,
        });
        let switch_stmt = arena.add(AstNodeKind::Switch {
            selector: count,
            cases: vec![case_label, case_default],
            is_expression: false,
        });
        let loop_body = arena.add(AstNodeKind::Block(vec![continue_outer, break_plain]));
        let while_loop = arena.add(AstNodeKind::Loop(LoopPayload {
            shape: LoopShape::While,
            init: Vec::new(),
            condition: Some(flag),
            update: Vec::new(),
            foreach_variable: None,
            foreach_iterable: None,
            body: loop_body,
        }));
        let do_loop = arena.add(AstNodeKind::Loop(LoopPayload {
            shape: LoopShape::DoWhile,
            init: Vec::new(),
            condition: Some(flag),
            update: Vec::new(),
            foreach_variable: None,
            foreach_iterable: None,
            body: loop_body,
        }));
        let for_init = arena.add(AstNodeKind::Assignment {
            target: count,
            operator: "=".to_string(),
            value: one,
        });
        let for_loop = arena.add(AstNodeKind::Loop(LoopPayload {
            shape: LoopShape::For,
            init: vec![for_init],
            condition: Some(binary),
            update: vec![bumped],
            foreach_variable: None,
            foreach_iterable: None,
            body: loop_body,
        }));
        let enhanced_loop = arena.add(AstNodeKind::Loop(LoopPayload {
            shape: LoopShape::EnhancedFor,
            init: Vec::new(),
            condition: None,
            update: Vec::new(),
            foreach_variable: Some(rows),
            foreach_iterable: Some(matrix),
            body: loop_body,
        }));
        let labeled = arena.add(AstNodeKind::Labeled {
            name: "outer".to_string(),
            statement: for_loop,
        });
        let guarded = arena.add(AstNodeKind::Synchronized {
            lock: this_,
            body: loop_body,
        });
        let assertion = arena.add(AstNodeKind::Assert {
            condition: flag,
            detail: Some(count),
        });
        // --- 异常结构（§14）---
        let resource = arena.add(AstNodeKind::ResourceDeclaration(ResourcePayload {
            declared_type: string,
            name: "handle".to_string(),
            initializer: created,
        }));
        let catch_body = arena.add(AstNodeKind::Block(vec![misc_stmt]));
        let catch = arena.add(AstNodeKind::Catch(CatchPayload {
            catch_type: union,
            parameter_name: Some("problem".to_string()),
            body: catch_body,
        }));
        let finally_block = arena.add(AstNodeKind::Block(vec![empty_stmt]));
        let finally = arena.add(AstNodeKind::Finally(finally_block));
        let try_body = arena.add(AstNodeKind::Block(vec![plain_stmt]));
        let try_stmt = arena.add(AstNodeKind::Try(TryPayload {
            resources: vec![resource],
            body: try_body,
            catches: vec![catch],
            finally: Some(finally),
        }));
        // --- 成员（§8–§11）---
        let value_param = arena.add(AstNodeKind::Parameter(ParameterPayload {
            name: Some("value".to_string()),
            parameter_type: int_array,
            modifiers: declared(Visibility::PackagePrivate, vec![JavaModifier::Final]),
            position: 0,
        }));
        let anon_param = arena.add(AstNodeKind::Parameter(ParameterPayload {
            name: None,
            parameter_type: list,
            modifiers: JavaModifierSet::default(),
            position: 1,
        }));
        let body = arena.add(AstNodeKind::Block(vec![
            expression_stmt,
            local,
            array_local,
            neg_stmt,
            element_stmt,
            qualified_stmt,
            ternary_stmt,
            cast_stmt,
            tested_stmt,
            lambda_stmt,
            ref_stmt,
            class_lit_stmt,
            sized_stmt,
            seeded_stmt,
            misc_add_all,
            if_stmt,
            switch_stmt,
            while_loop,
            do_loop,
            enhanced_loop,
            labeled,
            guarded,
            assertion,
            try_stmt,
            throw_stmt,
            empty_stmt,
            void_return,
            return_value,
        ]));
        let method = arena.add(AstNodeKind::Method(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "all".to_string(),
            method_id: method_id.clone(),
            return_type: Some(int_array),
            parameters: vec![value_param, anon_param],
            thrown: vec![string],
            modifiers: declared(Visibility::Public, vec![JavaModifier::Static]),
            body: Some(body),
            is_varargs: true,
            annotations: vec![named],
        }));
        let ctor_body = arena.add(AstNodeKind::Block(vec![void_return]));
        let ctor = arena.add(AstNodeKind::Constructor(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "<init>".to_string(),
            method_id,
            return_type: None,
            parameters: Vec::new(),
            thrown: Vec::new(),
            modifiers: declared(Visibility::Public, Vec::new()),
            body: Some(ctor_body),
            is_varargs: false,
            annotations: vec![marker],
        }));
        let field = arena.add(AstNodeKind::Field(FieldPayload {
            name: "total".to_string(),
            declared_type: long,
            modifiers: declared(Visibility::Private, vec![JavaModifier::Volatile]),
            initializer: Some(two),
            is_enum_constant: false,
            is_synthetic: false,
            annotations: vec![named],
        }));
        let act = arena.add(AstNodeKind::Method(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "act".to_string(),
            method_id: crate::recovery::model::JavaMethodId::build(
                "method",
                &["Walk", "act", "()V"],
            ),
            return_type: None,
            parameters: Vec::new(),
            thrown: Vec::new(),
            modifiers: JavaModifierSet::default(),
            body: None,
            is_varargs: false,
            annotations: Vec::new(),
        }));
        let walkable = arena.add(AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
            formal_type_parameters: Vec::new(),
            enum_constants: Vec::new(),
            name: "Walk".to_string(),
            binary_name: "Foo$Walk".to_string(),
            class_kind: JavaClassKind::Interface,
            modifiers: declared(Visibility::Public, Vec::new()),
            superclass: None,
            interfaces: vec![runnable],
            type_parameters: Vec::new(),
            members: vec![act],
            nested_types: Vec::new(),
            annotations: Vec::new(),
        }));
        let season = arena.add(AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
            formal_type_parameters: Vec::new(),
            enum_constants: Vec::new(),
            name: "Season".to_string(),
            binary_name: "Foo$Season".to_string(),
            class_kind: JavaClassKind::Enum,
            modifiers: JavaModifierSet::default(),
            superclass: None,
            interfaces: Vec::new(),
            type_parameters: Vec::new(),
            members: Vec::new(),
            nested_types: Vec::new(),
            annotations: Vec::new(),
        }));
        let shaped = arena.add(AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
            formal_type_parameters: Vec::new(),
            enum_constants: Vec::new(),
            name: "Shaped".to_string(),
            binary_name: "Foo$Shaped".to_string(),
            class_kind: JavaClassKind::Annotation,
            modifiers: JavaModifierSet::default(),
            superclass: None,
            interfaces: Vec::new(),
            type_parameters: Vec::new(),
            members: Vec::new(),
            nested_types: Vec::new(),
            annotations: Vec::new(),
        }));
        let class_decl = arena.add(AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
            formal_type_parameters: Vec::new(),
            enum_constants: Vec::new(),
            name: "Foo".to_string(),
            binary_name: "Foo".to_string(),
            class_kind: JavaClassKind::Class,
            modifiers: declared(Visibility::Public, vec![JavaModifier::Final]),
            superclass: Some(base),
            interfaces: vec![runnable],
            type_parameters: Vec::new(),
            members: vec![field, ctor, method],
            nested_types: vec![walkable, season, shaped],
            annotations: vec![marker],
        }));
        let package = arena.add(AstNodeKind::Package("com.example".to_string()));
        let import = arena.add(AstNodeKind::Import("java.util.List".to_string()));
        let unit = arena.add(AstNodeKind::CompilationUnit(CompilationUnitPayload {
            package: Some(package),
            imports: vec![import],
            declarations: vec![class_decl],
        }));
        ast_of(arena.nodes, unit)
    }

    #[test]
    fn every_modelled_construct_renders_as_java_text() {
        let result = generate(&full_model_ast());
        let source = &result.generated_units[0].source;
        for token in [
            "package com.example;",
            "import java.util.List;",
            "@String",
            "public final class Foo extends Base implements Runnable {",
            "@String(value = 1)",
            "private volatile long total = 2;",
            "public interface Walk extends Runnable {",
            "void act();",
            "enum Season {",
            "@interface Shaped {",
            "public Foo() {",
            "public static int[][] all(final int[][] value, List<? extends String> arg1) throws String {",
            "this.total += 2;",
            "int x = count + 1, y;",
            "int[][] row = new int[] { 1, 2 };",
            "long deep = (count + 1);",
            "count[1];",
            "super.base;",
            "Outer.this.total;",
            "flag ? 1 : 2;",
            "(int) count;",
            "count instanceof String;",
            "(x) ->",
            "String::valueOf;",
            "String.class;",
            "new int[1];",
            "(new int[1])[1];",
            "addAll({ 1, 2 });",
            "count.compute(1, 2);",
            "if (flag)",
            "switch (count) {",
            "case 1:",
            "default:",
            "yield 1;",
            "break outer;",
            "continue outer;",
            "while (flag)",
            // 块体现在多行展开，do-while 拆成头 / 体语句 / 尾三段断言。
            "do {",
            "break;",
            "} while (flag);",
            "for (count = 1; count + 1; count++)",
            "for (rows : matrix)",
            "outer: for (",
            "synchronized (this)",
            "assert flag : count;",
            "try (String handle = new String(1))",
            "catch (String | T problem)",
            "finally {",
            "throw new String(1);",
            "return;",
            "return -count;",
        ] {
            assert!(source.contains(token), "missing `{token}` in:\n{source}");
        }
        assert!(
            !source.contains("unrendered") && !source.contains("unresolved"),
            "模型已定义的节点不得退化为占位注释（ADR-087）：\n{source}"
        );
        assert_eq!(
            result.status,
            SourceGenerationStatus::Complete,
            "a total model must not report Partial:\n{source}"
        );
    }

    /// §17.3 BestEffort：未知节点必须成为可见注释并把单元降到 Partial。
    #[test]
    fn unknown_nodes_become_visible_comments() {
        let mut arena = Arena { nodes: Vec::new() };
        let opaque_expr = arena.add(AstNodeKind::UnknownExpression(
            "no operand model".to_string(),
        ));
        let opaque_stmt = arena.add(AstNodeKind::UnknownStatement("jsr".to_string()));
        let opaque_type = arena.add(AstNodeKind::UnknownType);
        let opaque_body = arena.add(AstNodeKind::Block(vec![opaque_stmt]));
        let opaque_loop = arena.add(AstNodeKind::Loop(LoopPayload {
            shape: LoopShape::Unknown,
            init: Vec::new(),
            condition: None,
            update: Vec::new(),
            foreach_variable: None,
            foreach_iterable: None,
            body: opaque_body,
        }));
        let return_like = arena.add(AstNodeKind::ExpressionStatement(opaque_expr));
        let opaque_local = arena.add(AstNodeKind::LocalVariableDeclaration(
            LocalVariablePayload {
                declared_type: opaque_type,
                declarators: vec![VariableDeclarator {
                    name: "mystery".to_string(),
                    initializer: None,
                }],
            },
        ));
        let body = arena.add(AstNodeKind::Block(vec![
            opaque_loop,
            return_like,
            opaque_local,
        ]));
        let method_id =
            crate::recovery::model::JavaMethodId::build("method", &["Bar", "odd", "()V"]);
        let method = arena.add(AstNodeKind::Method(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "odd".to_string(),
            method_id: method_id.clone(),
            return_type: None,
            parameters: Vec::new(),
            thrown: Vec::new(),
            modifiers: JavaModifierSet::default(),
            body: Some(body),
            is_varargs: false,
            annotations: Vec::new(),
        }));
        let decl = arena.add(AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
            formal_type_parameters: Vec::new(),
            enum_constants: Vec::new(),
            name: "Bar".to_string(),
            binary_name: "Bar".to_string(),
            class_kind: JavaClassKind::Unknown,
            modifiers: JavaModifierSet::default(),
            superclass: None,
            interfaces: Vec::new(),
            type_parameters: Vec::new(),
            members: vec![method],
            nested_types: Vec::new(),
            annotations: Vec::new(),
        }));
        let unit = arena.add(AstNodeKind::CompilationUnit(CompilationUnitPayload {
            package: None,
            imports: Vec::new(),
            declarations: vec![decl],
        }));
        let result = generate(&ast_of(arena.nodes, unit));
        let source = &result.generated_units[0].source;
        for token in [
            "/* classveil: unknown type kind */ class Bar {",
            "/* classveil: unknown loop shape */ while (false)",
            "/* classveil: unknown statement: jsr */",
            "/* classveil: unknown expression: no operand model */",
            "/*?*/ mystery;",
        ] {
            assert!(source.contains(token), "missing `{token}` in:\n{source}");
        }
        assert_eq!(result.status, SourceGenerationStatus::Partial);
    }

    /// 悬空引用与不合规位置同样必须显式降级，绝不静默产生空文本（§17.3）。
    #[test]
    fn dangling_references_degrade_explicitly() {
        let dangling = AstNodeId(9_999);
        let mut arena = Arena { nodes: Vec::new() };
        let flag = arena.add(AstNodeKind::Name(NamePayload {
            name: "flag".to_string(),
            symbol: None,
        }));
        let modifiers_node = arena.add(AstNodeKind::Modifiers(JavaModifierSet::default()));
        let bad_local = arena.add(AstNodeKind::LocalVariableDeclaration(
            LocalVariablePayload {
                declared_type: modifiers_node,
                declarators: vec![VariableDeclarator {
                    name: "orphan".to_string(),
                    initializer: None,
                }],
            },
        ));
        let lost_stmt_block = arena.add(AstNodeKind::Block(vec![dangling]));
        let if_missing_branch = arena.add(AstNodeKind::If {
            condition: flag,
            then: dangling,
            else_branch: None,
        });
        let try_missing = arena.add(AstNodeKind::Try(TryPayload {
            resources: vec![dangling],
            body: lost_stmt_block,
            catches: vec![dangling],
            finally: None,
        }));
        let switch_missing_case = arena.add(AstNodeKind::Switch {
            selector: flag,
            cases: vec![dangling],
            is_expression: false,
        });
        let body = arena.add(AstNodeKind::Block(vec![
            bad_local,
            if_missing_branch,
            try_missing,
            switch_missing_case,
            dangling,
        ]));
        let method_id =
            crate::recovery::model::JavaMethodId::build("method", &["Baz", "odd", "()V"]);
        let method = arena.add(AstNodeKind::Method(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "odd".to_string(),
            method_id: method_id.clone(),
            return_type: None,
            parameters: vec![dangling],
            thrown: Vec::new(),
            modifiers: JavaModifierSet::default(),
            body: Some(body),
            is_varargs: false,
            annotations: Vec::new(),
        }));
        let lost_block_method = arena.add(AstNodeKind::Method(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "lost".to_string(),
            method_id: crate::recovery::model::JavaMethodId::build(
                "method",
                &["Baz", "lost", "()V"],
            ),
            return_type: None,
            parameters: Vec::new(),
            thrown: Vec::new(),
            modifiers: JavaModifierSet::default(),
            body: Some(dangling),
            is_varargs: false,
            annotations: Vec::new(),
        }));
        let decl = arena.add(AstNodeKind::TypeDeclaration(TypeDeclarationPayload {
            formal_type_parameters: Vec::new(),
            enum_constants: Vec::new(),
            name: "Baz".to_string(),
            binary_name: "Baz".to_string(),
            class_kind: JavaClassKind::Class,
            modifiers: JavaModifierSet::default(),
            superclass: None,
            interfaces: Vec::new(),
            type_parameters: Vec::new(),
            members: vec![method, lost_block_method, lost_stmt_block],
            nested_types: Vec::new(),
            annotations: Vec::new(),
        }));
        let unit = arena.add(AstNodeKind::CompilationUnit(CompilationUnitPayload {
            package: Some(dangling),
            imports: vec![dangling],
            declarations: vec![decl],
        }));
        let result = generate(&ast_of(arena.nodes, unit));
        let source = &result.generated_units[0].source;
        for token in [
            "/* classveil: unresolved statement */",
            "catch (Exception /*?*/) {}",
            "default: break;",
            "/*?*/",
            "unrendered member",
            "unrendered expression",
            "/* classveil: missing block */",
        ] {
            assert!(source.contains(token), "missing `{token}` in:\n{source}");
        }
        assert_eq!(result.status, SourceGenerationStatus::Partial);
    }
}
