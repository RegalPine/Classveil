//! JRX-M4-008：Java AST Construction（M4-G）。
//!
//! 在语义模型（[`JavaSemanticModel`]）与源码生成之间提供一层独立的 Java 语言
//! AST（ADR-071：自研 AST；ADR-072：与 Method IR 分离）。AST 用 `Vec` arena +
//! [`AstNodeId`] 的稳定 ID 引用组织（不用 `Rc`/`RefCell`，不直接嵌 M3 类型），
//! 每个节点携 [`AstNodeHeader`]（provenance/confidence/status）。构建按 §16
//! 的 A0–A14 管线，把 class/field/method/parameter/body 的 statement、
//! expression、control、exception、variable、scope 结构投影为语法节点；无法
//! 表示的结构落 [`AstNodeKind::UnknownExpression`]/`UnknownStatement` 等
//! Unknown 节点（ADR-076：Unknown 是正式模型，绝不静默丢弃）。构建过程不做
//! 常量折叠/死代码删除/内联等转换（§17.4），转换独立于构建。唯一的例外是把
//! 编译器自己写进 class 的文本换回作者写的文本：内部类构造器的链接形参、
//! `access$NNN` 合成访问器的调用点，以及链接字段读点在被同名成员遮蔽时
//! 需要的 `Outer.this`（§12、JLS 6.6.1、8.5.1、15.8.4）。那些符号带
//! `ACC_SYNTHETIC`，§5.4 从不输出其声明，留着它们等于引用未声明的成员。
//!
//! 遵循冻结决策 11：AST 为独立语言模型；节点引用用稳定 ID；确定性
//! （集中式 [`NodeIdAllocator`]，无 HashMap 迭代进入输出）。

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::model::{
    InvocationKind, InvocationSurface, JavaClassKind, JavaClassSemantic, JavaConstantSemantic,
    JavaExpressionId, JavaExpressionKind, JavaExpressionSemantic, JavaInvocationSemantic,
    JavaMethodId, JavaMethodSemantic, JavaModifier, JavaModifierSet, JavaOperator,
    JavaSemanticModel, JavaStatementId, JavaStatementKind, JavaStatementSemantic, JavaTypeRef,
    JavaVariableId, JavaVariableKind, JavaVariableSemantic, SemanticConfidence, SemanticNodeStatus,
};
use crate::classfile::descriptor::{BaseType, FieldType, parse_method_descriptor};

/// Marker for a local whose name the variable stage never settled.
///
/// It is deliberately not a legal identifier: substituting a plausible `local3`
/// would present a guess as recovered source, and the previous behaviour of
/// printing the variable identity produced text that was neither valid nor
/// obviously incomplete (JRX-CORE-009 §11.2).
const UNNAMED_LOCAL: &str = "?";

/// Reduces a declaration's anchored expression to its initializer.
///
/// The first write of a slot is modelled as an assignment, and a declaration
/// statement anchors on it. Returning the assigned value drops the redundant
/// target, which the declaration itself already states; anything that is not an
/// assignment (a merge-fed declaration, say) is passed through untouched (§9.3).
fn declaration_value(index: &BodyIndex<'_>, id: &JavaExpressionId) -> Option<JavaExpressionId> {
    let expression = index.expressions.get(id)?;
    match &expression.expression_kind {
        JavaExpressionKind::Assignment => expression.operands.get(1).cloned(),
        _ => Some(id.clone()),
    }
}

// ---------------------------------------------------------------------------
// 节点基础设施（§5）
// ---------------------------------------------------------------------------

/// AST 节点身份，单实例内稳定唯一（§5.1）。不直接使用字节码 offset。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct AstNodeId(pub u64);

impl std::fmt::Display for AstNodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "node:{}", self.0)
    }
}

/// AST 实例身份。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaAstId(pub String);

/// 编译单元身份。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompilationUnitId(pub String);

/// 集中式节点 id 分配器（§16.3），保证实例内稳定唯一。
#[derive(Debug, Default, Clone, Copy)]
pub struct NodeIdAllocator(u64);

impl NodeIdAllocator {
    /// 分配下一个节点 id。
    pub fn allocate(&mut self) -> AstNodeId {
        let id = AstNodeId(self.0);
        self.0 += 1;
        id
    }

    /// 已分配节点数。
    pub fn count(&self) -> usize {
        self.0 as usize
    }
}

/// 节点来源（§5.4）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AstProvenance {
    /// 关联字节码偏移。
    pub bytecode_offsets: Vec<u32>,
    /// 所属方法。
    pub method_id: Option<JavaMethodId>,
    /// 关联表达式 id。
    pub expression_ids: Vec<JavaExpressionId>,
    /// 关联语句 id。
    pub statement_ids: Vec<JavaStatementId>,
    /// 来源类型标记。
    pub source_refs: Vec<AstSourceReference>,
}

impl AstProvenance {
    fn synthetic() -> Self {
        Self {
            bytecode_offsets: Vec::new(),
            method_id: None,
            expression_ids: Vec::new(),
            statement_ids: Vec::new(),
            source_refs: Vec::new(),
        }
    }

    fn from_statement(statement: &JavaStatementSemantic, method_id: &JavaMethodId) -> Self {
        let offsets = statement
            .origin
            .sources
            .iter()
            .filter_map(|source| source.bytecode_offset())
            .collect();
        Self {
            bytecode_offsets: offsets,
            method_id: Some(method_id.clone()),
            expression_ids: Vec::new(),
            statement_ids: vec![statement.statement_id.clone()],
            source_refs: vec![AstSourceReference::StatementRecovery],
        }
    }

    /// 是否有任何来源记录（§5.6：来源缺失须显式标记）。
    pub fn has_provenance(&self) -> bool {
        !self.bytecode_offsets.is_empty()
            || !self.expression_ids.is_empty()
            || !self.statement_ids.is_empty()
            || !self.source_refs.is_empty()
    }
}

/// 来源类型（§5.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AstSourceReference {
    /// 类成员。
    ClassMember,
    /// 字节码指令。
    BytecodeInstruction,
    /// IR 操作。
    IrOperation,
    /// SSA 值。
    SsaValue,
    /// Phi 节点。
    PhiNode,
    /// 表达式恢复。
    ExpressionRecovery,
    /// 语句恢复。
    StatementRecovery,
    /// 控制流恢复。
    ControlFlowRecovery,
    /// 异常恢复。
    ExceptionRecovery,
    /// 变量恢复。
    VariableRecovery,
    /// 调试元数据。
    DebugMetadata,
    /// 合成推断。
    SyntheticInference,
}

/// 节点状态（§5.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AstNodeStatus {
    /// 语义与结构完整。
    Complete,
    /// 结构存在但部分信息缺失。
    Partial,
    /// 基于合理近似恢复。
    Approximate,
    /// 当前不支持。
    Unsupported,
    /// 违反 AST 或 Java 语义约束。
    Invalid,
}

/// 统一节点头（§5.2、ADR-073）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AstNodeHeader {
    /// 节点身份。
    pub node_id: AstNodeId,
    /// 来源。
    pub provenance: AstProvenance,
    /// 置信度。
    pub confidence: SemanticConfidence,
    /// 状态。
    pub status: AstNodeStatus,
}

// ---------------------------------------------------------------------------
// 节点分类（§6–§14）
// ---------------------------------------------------------------------------

/// 一个 AST 节点。payload 里的引用一律使用 [`AstNodeId`] 稳定 ID（§16.4）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AstNode {
    /// 统一头。
    pub header: AstNodeHeader,
    /// 分类与子引用。
    pub kind: AstNodeKind,
}

/// 节点分类。子节点用 id 引用；类型/修饰符直接内嵌（其本身是稳定模型值）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum AstNodeKind {
    // 结构（§4）
    /// 编译单元：子为 package/imports/declarations 的 id。
    CompilationUnit(CompilationUnitPayload),
    /// `package` 声明。
    Package(String),
    /// `import` 声明。
    Import(String),
    // 声明（§7–§11）
    /// 类型声明（class/interface/enum/record/annotation）。
    TypeDeclaration(TypeDeclarationPayload),
    /// 字段声明。
    Field(FieldPayload),
    /// 方法声明（body 为 Block id 或 None）。
    Method(MethodPayload),
    /// 构造方法声明。
    Constructor(MethodPayload),
    /// `static { … }` initializer block: a `<clinit>` whose statements are not
    /// all field initializers (JLS 8.7).
    StaticInitializer(AstNodeId),
    /// 形式参数。
    Parameter(ParameterPayload),
    /// 注解。
    Annotation(AnnotationPayload),
    /// 修饰符集（作为独立节点便于 generator 与 validator 引用）。
    Modifiers(JavaModifierSet),
    // 类型（§6）
    /// 原始类型。
    PrimitiveType(String),
    /// 具名类型。
    NamedType(String),
    /// 数组类型。
    ArrayType {
        /// 元素类型节点。
        element: AstNodeId,
        /// 维度数。
        dimensions: u32,
    },
    /// 泛型类型（参数为子节点）。
    GenericType {
        /// 原始（erasure）名。
        raw: String,
        /// 类型实参。
        arguments: Vec<AstNodeId>,
    },
    /// 通配符。
    Wildcard {
        /// 上/下界类型。
        bound: Option<AstNodeId>,
        /// 是否为 `? super T`。
        super_bound: bool,
    },
    /// 类型变量。
    TypeVariable(String),
    /// Union 类型（multi-catch）。
    UnionType(Vec<AstNodeId>),
    /// 无法确定的类型。
    UnknownType,
    // 语句（§13）
    /// 块语句。
    Block(Vec<AstNodeId>),
    /// 表达式语句。
    ExpressionStatement(AstNodeId),
    /// 局部变量声明。
    LocalVariableDeclaration(LocalVariablePayload),
    /// `if`/`else`。
    If {
        /// 条件。
        condition: AstNodeId,
        /// then 块。
        then: AstNodeId,
        /// else 块（若有）。
        else_branch: Option<AstNodeId>,
    },
    /// `switch`。
    Switch {
        /// selector。
        selector: AstNodeId,
        /// case 列表。
        cases: Vec<AstNodeId>,
        /// 是否为 switch 表达式。
        is_expression: bool,
    },
    /// `case`/`default`。
    SwitchCase {
        /// case 标签表达式（空表示 default）。
        labels: Vec<AstNodeId>,
        /// body 语句。
        body: Vec<AstNodeId>,
        /// 是否 fall-through（无 break）。
        falls_through: bool,
    },
    /// 循环。
    Loop(LoopPayload),
    /// `break`。
    Break {
        /// 目标标签（None 为无标签）。
        label: Option<String>,
    },
    /// `continue`。
    Continue {
        /// 目标标签。
        label: Option<String>,
    },
    /// 标签语句。
    Labeled {
        /// 标签名。
        name: String,
        /// 被标记语句。
        statement: AstNodeId,
    },
    /// `return`。
    Return {
        /// 返回值表达式（None 为 void return）。
        value: Option<AstNodeId>,
    },
    /// `throw`。
    Throw(AstNodeId),
    /// `synchronized`。
    Synchronized {
        /// 锁对象。
        lock: AstNodeId,
        /// 块。
        body: AstNodeId,
    },
    /// `assert`。
    Assert {
        /// 断言条件。
        condition: AstNodeId,
        /// 诊断消息（若有）。
        detail: Option<AstNodeId>,
    },
    /// 空语句。
    EmptyStatement,
    /// `yield`（switch 表达式）。
    Yield(AstNodeId),
    /// 无法表示的语句。
    UnknownStatement(String),
    // 异常（§14）
    /// `try`。
    Try(TryPayload),
    /// `catch` 子句。
    Catch(CatchPayload),
    /// `finally`。
    Finally(AstNodeId),
    /// 资源声明。
    ResourceDeclaration(ResourcePayload),
    // 表达式（§12）
    /// 字面量/常量。
    Literal(LiteralPayload),
    /// 名字（变量引用）。
    Name(NamePayload),
    /// `this`, or an enclosing class's `this` spelled `Outer.this` (JLS 15.8.4).
    This { qualifier: Option<String> },
    /// `super`。
    Super,
    /// 字段访问。
    FieldAccess {
        /// 接收者。
        receiver: Option<AstNodeId>,
        /// 字段名。
        name: String,
        /// 是否 `super.x`。
        is_super: bool,
    },
    /// 数组访问 `a[i]`。
    ArrayAccess {
        /// 数组。
        array: AstNodeId,
        /// 下标。
        index: AstNodeId,
    },
    /// `new T(...)`。
    NewInstance {
        /// 创建类型。
        created: AstNodeId,
        /// 实参。
        arguments: Vec<AstNodeId>,
        /// 匿名类的声明本体（`TypeDeclaration` 节点），JLS 15.9.5。作者写的
        /// `new Runnable() { ... }` 在 class 文件里是 `Outer$1` 这个独立文件，
        /// 它没有源码名字，因此不能成为编译单元；`created` 这时保存的是表达式
        /// 写出的那个超类型（`Runnable`），而不是 `Outer$1`。
        body: Option<AstNodeId>,
    },
    /// 数组创建。
    NewArray {
        /// 基础类型（不含任何 `[]` 后缀，括号一律后置）。
        element: AstNodeId,
        /// 维度表达式。
        dimensions: Vec<AstNodeId>,
        /// 未给定长度、只写 `[]` 的后置维度数（`new byte[n][]`）。
        empty_dimensions: u16,
        /// 初始化元素。
        initializer: Vec<AstNodeId>,
    },
    /// 二元表达式。
    Binary {
        /// 左。
        left: AstNodeId,
        /// 运算符文本。
        operator: String,
        /// 右。
        right: AstNodeId,
    },
    /// 一元表达式。
    Unary {
        /// 运算符文本。
        operator: String,
        /// 前缀还是后缀。
        prefix: bool,
        /// 操作数。
        operand: AstNodeId,
    },
    /// 赋值表达式。
    Assignment {
        /// 左值。
        target: AstNodeId,
        /// 运算符文本（`=` 或复合）。
        operator: String,
        /// 右值。
        value: AstNodeId,
    },
    /// 三元条件。
    Conditional {
        /// 条件。
        condition: AstNodeId,
        /// 真分支。
        then: AstNodeId,
        /// 假分支。
        else_branch: AstNodeId,
    },
    /// 类型转换。
    Cast {
        /// 目标类型节点。
        target: AstNodeId,
        /// 被转换表达式。
        operand: AstNodeId,
    },
    /// `instanceof`。
    InstanceOf {
        /// 被测表达式。
        operand: AstNodeId,
        /// 测试类型。
        tested: AstNodeId,
        /// 模式变量名（若有）。
        pattern_name: Option<String>,
    },
    /// Lambda。
    Lambda {
        /// 形参名。
        parameters: Vec<String>,
        /// 体。
        body: AstNodeId,
    },
    /// 方法调用。
    MethodInvocation(MethodInvocationPayload),
    MethodReference {
        /// 接收者/限定名节点。
        qualifier: AstNodeId,
        /// 方法名。
        name: String,
    },
    /// 显式括号。
    Parenthesized(AstNodeId),
    /// 类字面量 `T.class`。
    ClassLiteral(AstNodeId),
    /// 数组初始化 `{a, b}`。
    ArrayInitializer(Vec<AstNodeId>),
    /// 无法表示的表达式。
    UnknownExpression(String),
}

/// 编译单元负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CompilationUnitPayload {
    /// package 节点。
    pub package: Option<AstNodeId>,
    /// import 节点。
    pub imports: Vec<AstNodeId>,
    /// 顶层类型声明。
    pub declarations: Vec<AstNodeId>,
}

/// 类型声明负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TypeDeclarationPayload {
    /// 简单名。
    pub name: String,
    /// 二进制名。
    pub binary_name: String,
    /// 种类。
    pub class_kind: JavaClassKind,
    /// 修饰符。
    pub modifiers: JavaModifierSet,
    /// Enum constants in declaration order, for `class_kind` of `Enum` only.
    ///
    /// Each one is a field carrying `ACC_ENUM` (JVMS 4.6 table 4.6-E), which is
    /// what makes the list evidence rather than a guess from field names
    /// (JLS 8.9).
    pub enum_constants: Vec<String>,
    pub superclass: Option<AstNodeId>,
    /// 接口（implements/extends）。
    pub interfaces: Vec<AstNodeId>,
    /// 类型参数。
    pub type_parameters: Vec<AstNodeId>,
    /// Formal type parameters with their bounds, in source spelling
    /// (`T extends Comparable<T>`), recovered from the `Signature` attribute.
    ///
    /// Kept as text because a bounded formal is not a type reference: rendering
    /// it through the type nodes would drop the bound, and `<T>` for a declared
    /// `<T extends Comparable<T>>` turns a body that calls `compareTo` into a
    /// compile error (JLS 8.1.4, JVMS 4.7.9.1).
    pub formal_type_parameters: Vec<String>,
    /// 成员（字段 + 方法，声明序）。
    pub members: Vec<AstNodeId>,
    /// 嵌套类型。
    pub nested_types: Vec<AstNodeId>,
    /// 注解。
    pub annotations: Vec<AstNodeId>,
}

/// 字段负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldPayload {
    /// 名。
    pub name: String,
    /// 类型节点。
    pub declared_type: AstNodeId,
    /// 修饰符。
    pub modifiers: JavaModifierSet,
    /// 初始化器。
    pub initializer: Option<AstNodeId>,
    /// 是否枚举常量。
    pub is_enum_constant: bool,
    /// 是否合成。
    pub is_synthetic: bool,
    /// 注解。
    pub annotations: Vec<AstNodeId>,
}

/// 方法/构造方法负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodPayload {
    /// 名。
    pub name: String,
    /// 方法 id。
    pub method_id: JavaMethodId,
    /// 返回类型（构造方法为 None）。
    pub return_type: Option<AstNodeId>,
    /// 形参。
    pub parameters: Vec<AstNodeId>,
    /// throws。
    pub thrown: Vec<AstNodeId>,
    /// Formal type parameters with bounds, from the `Signature` attribute
    /// (JLS 4.14.4, JVMS 4.7.9.1); empty when the method declares none.
    pub formal_type_parameters: Vec<String>,
    /// 修饰符。
    pub modifiers: JavaModifierSet,
    /// 方法体（None = 抽象/native 或未恢复）。
    pub body: Option<AstNodeId>,
    /// 是否 varargs。
    pub is_varargs: bool,
    /// 注解。
    pub annotations: Vec<AstNodeId>,
}

/// 参数负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParameterPayload {
    /// 名（未命名时 None）。
    pub name: Option<String>,
    /// 类型节点。
    pub parameter_type: AstNodeId,
    /// 修饰符。
    pub modifiers: JavaModifierSet,
    /// 位置。
    pub position: u16,
}

/// 注解负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AnnotationPayload {
    /// 类型节点。
    pub annotation_type: AstNodeId,
    /// 元素值。
    pub values: Vec<(String, AstNodeId)>,
}

/// 局部变量声明负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalVariablePayload {
    /// 类型节点。
    pub declared_type: AstNodeId,
    /// 各 declarator（名 + 初始化）。
    pub declarators: Vec<VariableDeclarator>,
}

/// 变量 declarator。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VariableDeclarator {
    /// 名。
    pub name: String,
    /// 初始化表达式。
    pub initializer: Option<AstNodeId>,
}

/// 循环负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoopPayload {
    /// 形态。
    pub shape: LoopShape,
    /// 初始化（for）。
    pub init: Vec<AstNodeId>,
    /// 条件。
    pub condition: Option<AstNodeId>,
    /// 更新（for）。
    pub update: Vec<AstNodeId>,
    /// foreach 变量。
    pub foreach_variable: Option<AstNodeId>,
    /// foreach 集合。
    pub foreach_iterable: Option<AstNodeId>,
    /// 循环体。
    pub body: AstNodeId,
}

/// 循环形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LoopShape {
    /// `while`。
    While,
    /// `do..while`。
    DoWhile,
    /// `for`。
    For,
    /// 增强 `for`。
    EnhancedFor,
    /// 形态未知。
    Unknown,
}

/// try 负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TryPayload {
    /// 资源声明。
    pub resources: Vec<AstNodeId>,
    /// try 块。
    pub body: AstNodeId,
    /// catch 子句。
    pub catches: Vec<AstNodeId>,
    /// finally 块。
    pub finally: Option<AstNodeId>,
}

/// catch 负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatchPayload {
    /// 异常类型（union 或 named）。
    pub catch_type: AstNodeId,
    /// 参数名。
    pub parameter_name: Option<String>,
    /// body 块。
    pub body: AstNodeId,
}

/// 方法调用负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodInvocationPayload {
    /// 接收者。
    pub receiver: Option<AstNodeId>,
    /// Owner spelling of a static call on another type (`System` in
    /// `System.currentTimeMillis()`), `None` when the call is unqualified.
    pub qualifier: Option<String>,
    /// 方法名。
    pub name: String,
    /// 实参。
    pub arguments: Vec<AstNodeId>,
}

/// 资源声明负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResourcePayload {
    /// 类型节点。
    pub declared_type: AstNodeId,
    /// 名。
    pub name: String,
    /// 初始化。
    pub initializer: AstNodeId,
}

/// 字面量负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiteralPayload {
    /// 源码文本。
    pub text: String,
}

/// 名字表达式负载。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NamePayload {
    /// 名。
    pub name: String,
    /// 绑定的符号。
    pub symbol: Option<SymbolId>,
}

// ---------------------------------------------------------------------------
// Symbol Table（§15）
// ---------------------------------------------------------------------------

/// 符号身份。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct SymbolId(pub u64);

/// 符号分类（§15.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SymbolKind {
    /// 类型。
    Type,
    /// 字段。
    Field,
    /// 方法。
    Method,
    /// 参数。
    Parameter,
    /// 局部变量。
    LocalVariable,
    /// catch 参数。
    CatchParameter,
    /// 资源变量。
    Resource,
    /// 包。
    Package,
}

/// 一个符号。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Symbol {
    /// 身份。
    pub id: SymbolId,
    /// 名称。
    pub name: String,
    /// 分类。
    pub kind: SymbolKind,
    /// 定义该符号的节点。
    pub declaration: AstNodeId,
    /// 解析状态。
    pub resolution: SymbolResolution,
}

/// 符号解析状态（§15.4、§15.6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SymbolResolution {
    /// 已解析。
    Resolved,
    /// 引用缺失（类型不在类路径等）。
    Unresolved,
    /// 有歧义。
    Ambiguous,
}

/// 符号表（§15）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct JavaSymbolTable {
    /// 符号，按 id 序。
    pub symbols: Vec<Symbol>,
}

impl JavaSymbolTable {
    fn contains(&self, id: SymbolId) -> bool {
        self.symbols.iter().any(|s| s.id == id)
    }
}

/// AST 源码映射：节点 → 恢复结果 → 字节码（§19.5）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct JavaAstSourceMap {
    /// 每节点的来源记录。
    pub entries: Vec<(AstNodeId, AstProvenance)>,
}

// ---------------------------------------------------------------------------
// 根结构（§4）与状态（§15.3、验收）
// ---------------------------------------------------------------------------

/// AST 聚合状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum JavaAstStatus {
    /// 全部节点完整。
    #[default]
    Complete,
    /// 存在 Partial/Approximate 节点。
    Partial,
    /// 存在 Unsupported 节点。
    Unsupported,
    /// 存在 Invalid 节点。
    Invalid,
}

impl JavaAstStatus {
    fn rank(self) -> u8 {
        match self {
            Self::Complete => 0,
            Self::Partial => 1,
            Self::Unsupported => 2,
            Self::Invalid => 3,
        }
    }

    /// 更差者（invariant 15：整体状态不掩盖局部缺失）。
    pub fn worst(self, other: Self) -> Self {
        if other.rank() >= self.rank() {
            other
        } else {
            self
        }
    }
}

/// AST 根节点（§4.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaAst {
    /// 实例身份。
    pub ast_id: JavaAstId,
    /// 目标语言版本。
    pub language_version: super::exception::JavaLanguageVersion,
    /// 节点 arena（按 id 索引）。
    pub nodes: Vec<AstNode>,
    /// 编译单元根。
    pub compilation_units: Vec<AstNodeId>,
    /// 符号表。
    pub symbol_table: JavaSymbolTable,
    /// 源码映射。
    pub source_map: JavaAstSourceMap,
    /// 发现。
    pub diagnostics: Vec<AstDiagnostic>,
    /// 聚合状态。
    pub status: JavaAstStatus,
}

impl JavaAst {
    /// 按 id 取节点。
    pub fn node(&self, id: AstNodeId) -> Option<&AstNode> {
        self.nodes.get(id.0 as usize)
    }
}

/// 一条 AST 发现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AstDiagnostic {
    /// 诊断码。
    pub code: &'static str,
    /// 类别。
    pub category: AstValidationCode,
    /// 细节。
    pub message: String,
    /// 相关节点。
    pub node: Option<AstNodeId>,
}

// ---------------------------------------------------------------------------
// Validator（§18）
// ---------------------------------------------------------------------------

/// 验证类别（§18.1 十四类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AstValidationCode {
    /// 文件结构。
    CompilationUnit,
    /// 声明合法性。
    Declaration,
    /// 类型节点。
    Type,
    /// 修饰符约束。
    Modifier,
    /// 注解结构。
    Annotation,
    /// 表达式。
    Expression,
    /// 语句。
    Statement,
    /// 控制流。
    ControlFlow,
    /// 异常结构。
    Exception,
    /// 变量绑定。
    VariableBinding,
    /// 符号引用。
    Symbol,
    /// 作用域。
    Scope,
    /// Java 版本。
    Version,
    /// 来源映射。
    Provenance,
}

impl AstValidationCode {
    /// 稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::CompilationUnit => "compilation-unit",
            Self::Declaration => "declaration",
            Self::Type => "type",
            Self::Modifier => "modifier",
            Self::Annotation => "annotation",
            Self::Expression => "expression",
            Self::Statement => "statement",
            Self::ControlFlow => "control-flow",
            Self::Exception => "exception",
            Self::VariableBinding => "variable-binding",
            Self::Symbol => "symbol",
            Self::Scope => "scope",
            Self::Version => "version",
            Self::Provenance => "provenance",
        }
    }

    /// 对应诊断码。
    pub fn diagnostic_code(self) -> &'static str {
        match self {
            Self::CompilationUnit => codes::RCV_AST_001,
            Self::Declaration => codes::RCV_AST_002,
            Self::Type => codes::RCV_AST_003,
            Self::Modifier => codes::RCV_AST_004,
            Self::Annotation => codes::RCV_AST_005,
            Self::Expression => codes::RCV_AST_006,
            Self::Statement => codes::RCV_AST_007,
            Self::ControlFlow | Self::Exception => codes::RCV_AST_001,
            Self::VariableBinding | Self::Symbol | Self::Scope => codes::RCV_AST_002,
            Self::Version | Self::Provenance => codes::RCV_AST_003,
        }
    }
}

/// Validator 结果（§18.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AstValidationResult {
    /// 状态。
    pub status: AstValidationStatus,
    /// 错误。
    pub errors: Vec<AstDiagnostic>,
    /// 告警。
    pub warnings: Vec<AstDiagnostic>,
}

/// 验证状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum AstValidationStatus {
    /// 全部通过。
    #[default]
    Valid,
    /// 有告警。
    ValidWithWarnings,
    /// 部分不完整。
    Partial,
    /// 内部矛盾。
    Invalid,
}

use super::diagnostics::codes;

/// AST 验证器（§18）。
pub(crate) struct AstValidator<'a> {
    ast: &'a JavaAst,
}

impl<'a> AstValidator<'a> {
    pub(crate) fn new(ast: &'a JavaAst) -> Self {
        Self { ast }
    }

    /// 逐维度验证（§18.1、§18.2）。
    pub(crate) fn validate(&self) -> AstValidationResult {
        let mut errors: Vec<AstDiagnostic> = Vec::new();
        let mut warnings: Vec<AstDiagnostic> = Vec::new();

        // invariant 1：节点 id 唯一（arena 天然唯一）。
        // invariant 2：根节点完整。
        if self.ast.compilation_units.is_empty() {
            errors.push(diag(
                AstValidationCode::CompilationUnit,
                "AST has no compilation unit (invariant 2)",
                None,
            ));
        }

        // invariant 12：所有子引用不得悬空。
        let count = self.ast.nodes.len() as u64;
        for node in &self.ast.nodes {
            for child in referenced_children(&node.kind) {
                if child.0 >= count {
                    errors.push(diag(
                        AstValidationCode::Symbol,
                        format!(
                            "node {} references a dangling child {}",
                            node.header.node_id, child
                        ),
                        Some(node.header.node_id),
                    ));
                }
            }
        }

        for node in &self.ast.nodes {
            match &node.kind {
                // invariant 14：Provenance 不丢失（Unknown 允许缺失，其它须有源）。
                AstNodeKind::UnknownStatement(_) | AstNodeKind::UnknownExpression(_) => {
                    warnings.push(diag(
                        AstValidationCode::Provenance,
                        "an Unknown node carries no recovery provenance (ADR-076)",
                        Some(node.header.node_id),
                    ));
                }
                AstNodeKind::Literal(payload) => {
                    if payload.text.is_empty() {
                        errors.push(diag(
                            AstValidationCode::Expression,
                            "a literal node carries empty text (invariant 7)",
                            Some(node.header.node_id),
                        ));
                    }
                }
                AstNodeKind::Name(name) => {
                    if let Some(symbol) = name.symbol {
                        // invariant 8/12：绑定符号必须存在。
                        if !self.ast.symbol_table.contains(symbol) {
                            errors.push(diag(
                                AstValidationCode::Symbol,
                                format!(
                                    "name `{}` binds an unknown symbol ({})",
                                    name.name, symbol.0
                                ),
                                Some(node.header.node_id),
                            ));
                        }
                    }
                }
                AstNodeKind::Break { .. } | AstNodeKind::Continue { .. }
                    if !node.header.provenance.has_provenance() =>
                {
                    // invariant 9：break/continue 目标由结构包裹。
                    warnings.push(diag(
                        AstValidationCode::ControlFlow,
                        "a break/continue carries no provenance (invariant 9)",
                        Some(node.header.node_id),
                    ));
                }
                _ => {}
            }
            // invariant 15：Partial/Unsupported/Invalid 不被整体 Complete 掩盖——
            // 聚合状态由各节点推导（构建时已并入 JavaAst.status）。
            if node.header.status == AstNodeStatus::Invalid {
                errors.push(diag(
                    AstValidationCode::Declaration,
                    format!("node {} is Invalid (invariant 15)", node.header.node_id),
                    Some(node.header.node_id),
                ));
            }
        }

        // 版本（invariant 13）：AST 不得含目标版本之外的语法（构建阶段已降级）。
        let status = if !errors.is_empty() {
            AstValidationStatus::Invalid
        } else if !warnings.is_empty() {
            AstValidationStatus::ValidWithWarnings
        } else {
            AstValidationStatus::Valid
        };
        AstValidationResult {
            status,
            errors,
            warnings,
        }
    }
}

fn diag(
    category: AstValidationCode,
    message: impl Into<String>,
    node: Option<AstNodeId>,
) -> AstDiagnostic {
    AstDiagnostic {
        code: category.diagnostic_code(),
        category,
        message: message.into(),
        node,
    }
}

/// 收集一个节点直接引用的子节点 id（用于悬空引用检查）。
fn referenced_children(kind: &AstNodeKind) -> Vec<AstNodeId> {
    let mut out = Vec::new();
    match kind {
        AstNodeKind::CompilationUnit(payload) => {
            out.extend(payload.package);
            out.extend(payload.imports.iter().copied());
            out.extend(payload.declarations.iter().copied());
        }
        AstNodeKind::Package(_)
        | AstNodeKind::Import(_)
        | AstNodeKind::PrimitiveType(_)
        | AstNodeKind::NamedType(_)
        | AstNodeKind::TypeVariable(_)
        | AstNodeKind::UnknownType
        | AstNodeKind::UnknownExpression(_)
        | AstNodeKind::UnknownStatement(_)
        | AstNodeKind::EmptyStatement
        | AstNodeKind::This { .. }
        | AstNodeKind::Super
        | AstNodeKind::Modifiers(_)
        | AstNodeKind::Literal(_)
        | AstNodeKind::Name(_)
        | AstNodeKind::Break { .. }
        | AstNodeKind::Continue { .. } => {}
        AstNodeKind::MethodReference { qualifier, .. } => out.push(*qualifier),
        AstNodeKind::TypeDeclaration(t) => {
            out.extend(t.superclass);
            out.extend(t.interfaces.iter().copied());
            out.extend(t.type_parameters.iter().copied());
            out.extend(t.members.iter().copied());
            out.extend(t.nested_types.iter().copied());
            out.extend(t.annotations.iter().copied());
        }
        AstNodeKind::Field(f) => {
            out.push(f.declared_type);
            out.extend(f.initializer);
            out.extend(f.annotations.iter().copied());
        }
        AstNodeKind::Method(m) | AstNodeKind::Constructor(m) => {
            out.extend(m.return_type);
            out.extend(m.parameters.iter().copied());
            out.extend(m.thrown.iter().copied());
            out.extend(m.body);
            out.extend(m.annotations.iter().copied());
        }
        AstNodeKind::StaticInitializer(body) => out.push(*body),
        AstNodeKind::Parameter(p) => out.push(p.parameter_type),
        AstNodeKind::Annotation(a) => out.push(a.annotation_type),
        AstNodeKind::ArrayType { element, .. } => out.push(*element),
        AstNodeKind::GenericType { arguments, .. } => out.extend(arguments.iter().copied()),
        AstNodeKind::Wildcard { bound, .. } => out.extend(*bound),
        AstNodeKind::UnionType(children) => out.extend(children.iter().copied()),
        AstNodeKind::Block(children) => out.extend(children.iter().copied()),
        AstNodeKind::ExpressionStatement(id) => out.push(*id),
        AstNodeKind::LocalVariableDeclaration(local) => {
            out.push(local.declared_type);
            for declarator in &local.declarators {
                out.extend(declarator.initializer);
            }
        }
        AstNodeKind::If {
            condition,
            then,
            else_branch,
        } => {
            out.push(*condition);
            out.push(*then);
            out.extend(*else_branch);
        }
        AstNodeKind::Switch {
            selector, cases, ..
        } => {
            out.push(*selector);
            out.extend(cases.iter().copied());
        }
        AstNodeKind::SwitchCase { labels, body, .. } => {
            out.extend(labels.iter().copied());
            out.extend(body.iter().copied());
        }
        AstNodeKind::Loop(loop_payload) => {
            out.extend(loop_payload.init.iter().copied());
            out.extend(loop_payload.condition);
            out.extend(loop_payload.update.iter().copied());
            out.extend(loop_payload.foreach_variable);
            out.extend(loop_payload.foreach_iterable);
            out.push(loop_payload.body);
        }
        AstNodeKind::Labeled { statement, .. } => out.push(*statement),
        AstNodeKind::Return { value } => out.extend(*value),
        AstNodeKind::Throw(id) => out.push(*id),
        AstNodeKind::Synchronized { lock, body } => {
            out.push(*lock);
            out.push(*body);
        }
        AstNodeKind::Assert { condition, detail } => {
            out.push(*condition);
            out.extend(*detail);
        }
        AstNodeKind::Yield(id) => out.push(*id),
        AstNodeKind::Try(payload) => {
            out.push(payload.body);
            out.extend(payload.resources.iter().copied());
            out.extend(payload.catches.iter().copied());
            out.extend(payload.finally);
        }
        AstNodeKind::Catch(payload) => {
            out.push(payload.catch_type);
            out.push(payload.body);
        }
        AstNodeKind::Finally(id) => out.push(*id),
        AstNodeKind::ResourceDeclaration(resource) => {
            out.push(resource.declared_type);
            out.push(resource.initializer);
        }
        AstNodeKind::FieldAccess { receiver, .. } => out.extend(*receiver),
        AstNodeKind::ArrayAccess { array, index } => {
            out.push(*array);
            out.push(*index);
        }
        AstNodeKind::MethodInvocation(invocation) => {
            out.extend(invocation.receiver);
            out.extend(invocation.arguments.iter().copied());
        }
        AstNodeKind::NewInstance {
            created,
            arguments,
            body,
        } => {
            out.push(*created);
            out.extend(arguments.iter().copied());
            out.extend(body);
        }
        AstNodeKind::NewArray {
            element,
            dimensions,
            initializer,
            ..
        } => {
            out.push(*element);
            out.extend(dimensions.iter().copied());
            out.extend(initializer.iter().copied());
        }
        AstNodeKind::Binary { left, right, .. } => {
            out.push(*left);
            out.push(*right);
        }
        AstNodeKind::Unary { operand, .. } => out.push(*operand),
        AstNodeKind::Assignment { target, value, .. } => {
            out.push(*target);
            out.push(*value);
        }
        AstNodeKind::Conditional {
            condition,
            then,
            else_branch,
        } => {
            out.push(*condition);
            out.push(*then);
            out.push(*else_branch);
        }
        AstNodeKind::Cast { target, operand } => {
            out.push(*target);
            out.push(*operand);
        }
        AstNodeKind::InstanceOf {
            operand, tested, ..
        } => {
            out.push(*operand);
            out.push(*tested);
        }
        AstNodeKind::Lambda { body, .. } => out.push(*body),
        AstNodeKind::Parenthesized(id) => out.push(*id),
        AstNodeKind::ClassLiteral(id) => out.push(*id),
        AstNodeKind::ArrayInitializer(children) => out.extend(children.iter().copied()),
    }
    out
}

// ---------------------------------------------------------------------------
// 构建入口（§16）
// ---------------------------------------------------------------------------

/// AST 构建请求。
#[derive(Debug)]
pub struct AstConstructionRequest<'a> {
    /// 语义模型（class/method/body 结构来源，§19.1）。
    pub model: &'a JavaSemanticModel,
    /// 成员类模型：`Outer$Inner.class` 一类随外部类一同交付的 class 文件，
    /// 投影为外部类 `nested_types` 下的嵌套类型声明（§5.2，JVMS 4.7.3）。
    pub nested_models: Vec<&'a JavaSemanticModel>,
    /// 匿名类模型：`Outer$1.class` 一类由宿主方法里的 `new T(...) { ... }` 表达式
    /// 编译出的 class 文件，收编回那个表达式而不是独立成文件（§5.2，JLS 15.9.5）。
    pub anonymous_models: Vec<&'a JavaSemanticModel>,
    /// 随请求提供、但不是本类成员（局部类）的 class 文件，发布为同一
    /// AST 中的独立编译单元，以免丢失源码。
    pub extra_models: Vec<&'a JavaSemanticModel>,
    /// 目标语言版本。
    pub language_version: super::exception::JavaLanguageVersion,
    /// 资源上限。
    pub limits: RecoveryLimits,
    /// 预算。
    pub budget: &'a mut RecoveryBudget,
    /// 取消。
    pub cancellation: CancellationToken,
}

use super::limits::CancellationToken;
use super::{RecoveryBudget, RecoveryLimits};

/// 构建阶段结果状态。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AstConstructionResult {
    /// 构建的 AST。
    pub ast: JavaAst,
    /// 验证结果。
    pub validation: AstValidationResult,
}

/// AST 构建引擎（§16、§19）。
pub trait JavaAstEngine {
    /// 从语义模型构建 AST。
    fn construct(&self, request: AstConstructionRequest<'_>) -> AstConstructionResult;
}

/// V1 引擎。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultAstEngine;

impl JavaAstEngine for DefaultAstEngine {
    fn construct(&self, request: AstConstructionRequest<'_>) -> AstConstructionResult {
        construct_ast(request)
    }
}

/// What an anonymous class file contributes to the expression that created it
/// (JLS 15.9.5): the supertype the source named, which is what `new` has to spell,
/// and the declaration node holding the class body.
#[derive(Debug, Clone, Copy)]
struct AnonymousGraft {
    /// The header type: the superclass other than `java.lang.Object`, else the one
    /// interface the class implements. A class file naming neither cannot be
    /// written as a `new` expression at all, so no graft is recorded for it.
    created: AstNodeId,
    /// The projected `TypeDeclaration`, whose members are the body.
    declaration: AstNodeId,
}

/// 构建器：arena + 分配器 + 符号表 + memo。
struct Builder {
    allocator: NodeIdAllocator,
    nodes: Vec<AstNode>,
    symbols: Vec<Symbol>,
    symbol_allocator: u64,
    status: JavaAstStatus,
    diagnostics: Vec<AstDiagnostic>,
    method_id: Option<JavaMethodId>,
    /// Simple name of the type being projected. A static call on another class
    /// has to keep its owner (`System.currentTimeMillis()`), while one on the
    /// current class must not gain a redundant qualifier, so the projection
    /// needs to tell the two apart (§8.8).
    class_name: Option<String>,
    /// Binary tail of the type being projected (`TruthTypeShapes$Snapshot`),
    /// which is the scope a signature's member types are spelled against: a
    /// sibling under one outermost class is written by its simple name
    /// (JLS 6.5.5, §4.6).
    class_tail: Option<String>,
    /// Whether the method being projected declares a `boolean` result. javac
    /// materializes booleans as `iconst_0`/`iconst_1` and the JVM has no boolean
    /// verification type (JVMS 2.3.6), so this is the only evidence that a
    /// returned 0 or 1 was written `false` / `true` (§8.12).
    return_is_boolean: bool,
    /// The expression node being emitted as some declaration's initializer. That
    /// node is what the new local names, so it has to keep rendering its
    /// expression; every *other* read of the same value renders the name instead
    /// (§9.3, JRX-M4-007).
    declaring: Option<JavaExpressionId>,
    /// Qualified type names each unit writes, keyed by unit index (§8, JRX-M4-009
    /// P2). Unit 0 is the type the request named; the companion class files that
    /// become their own units follow, and each needs its own import list.
    candidates: BTreeMap<usize, BTreeSet<String>>,
    /// Qualified names read out of `Signature` text, which is the only place a
    /// generic bound or an erased type argument is stated at all (§4.6). They are
    /// kept apart from the node-collected names because a signature describes more
    /// than the unit spells, and an import the output never earned is a line the
    /// author did not write (§8.3).
    signature_names: BTreeMap<usize, BTreeSet<String>>,
    /// Type words the unit actually writes, collected where the spellings are
    /// minted rather than read back off the arena: a name can be written inside a
    /// generic text (`List<Map.Entry<K,V>>`) or inside a formal type parameter
    /// (`<V extends Foo>`), and only the place that wrote it knows.
    spelled: BTreeMap<usize, BTreeSet<String>>,
    /// Statements the constructor holds only because the compiler copied them
    /// from a field declaration; the block renderer drops them (§17, JLS 8.7).
    retiring: BTreeSet<JavaStatementId>,
    /// Leading arguments the delegation of the constructor being built passes on the
    /// compiler's behalf, which the rendered `this(...)`/`super(...)` drops with them.
    delegation_links: usize,
    /// Per nested type, the leading constructor formals the compiler gives it
    /// (JLS 8.8.1, 8.1.3). A creation site has to drop as many arguments, or the
    /// call no longer matches the declaration the same reading produced (§5.2).
    inner_links: BTreeMap<String, u16>,
    /// Per anonymous type, the constructor formals the compiler gives it, by
    /// position rather than as a leading count: an anonymous constructor states
    /// the enclosing instance, then the superclass arguments the author wrote,
    /// then the captured locals, so the ones that leave are not one run (§5.2,
    /// JLS 8.1.3, 15.9.5.1).
    anonymous_links: BTreeMap<String, Vec<u16>>,
    /// The anonymous classes projected from this request, keyed by binary name:
    /// the type the `new` expression named and the declaration holding its
    /// members, which the site hangs on it (JLS 15.9.5).
    anonymous: BTreeMap<String, AnonymousGraft>,
    /// Which of those a site actually consumed. One nothing referred to is
    /// published as a compilation unit instead of vanishing (§5.2).
    anonymous_used: BTreeSet<String>,
    /// Synthetic `val$<name>` capture fields the class group declares, which are
    /// the only evidence that a read of that name is a captured local rather than
    /// a source field that happens to spell `val$` (JLS 8.1.3).
    captures: BTreeSet<String>,
    /// Synthetic `this$<n>` enclosing-instance fields the class group declares. A link
    /// chain can cross a class boundary - an anonymous class created inside another one
    /// reaches the host through `this$1.this$0` - and each class declares only its own
    /// hop, so the group's fields are what says a chain is the compiler's rather than a
    /// field the output forgot to declare (JLS 8.1.3, 8.5.1).
    links: BTreeSet<String>,
    /// Per hosting class and bridge name, what a synthetic accessor does (§5.2, JLS
    /// 6.6.1). A call of one prints a method the output never declares, so the reading
    /// of every in-scope class is collected up front for the sites to rewrite.
    accessors: BTreeMap<(String, String), Access>,
    /// Index of the unit currently being projected.
    unit: usize,
}

impl Builder {
    /// Records that the unit being projected names one type reference.
    ///
    /// A reference whose spelling is already qualified (`io.foo.Bar.class`) needs
    /// no line, and one that never resolved to a binary name cannot get one: the
    /// candidate set only ever holds names the class file actually stated (§4.4).
    fn needs_type(&mut self, ty: &JavaTypeRef) {
        let Some(binary) = ty.binary_name.as_deref() else {
            return;
        };
        if ty
            .display_name
            .as_deref()
            .is_some_and(|name| name.starts_with(binary))
        {
            return;
        }
        self.needs_binary(binary);
    }

    /// Records a qualified name the unit being projected writes by simple name.
    fn needs_binary(&mut self, binary: &str) {
        self.candidates
            .entry(self.unit)
            .or_default()
            .insert(binary.to_string());
    }

    /// Records one type spelling the unit writes, with every word that reaches it.
    fn spell(&mut self, text: &str) {
        let spelled = self.spelled.entry(self.unit).or_default();
        for token in
            text.split(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$' || ch == '.'))
        {
            if token.is_empty() {
                continue;
            }
            // `Map.Entry` is written as one spelling and imported as the outer
            // class, so both the whole and each of its parts count as written.
            spelled.insert(token.to_string());
            for part in token.split('.') {
                if !part.is_empty() {
                    spelled.insert(part.to_string());
                }
            }
        }
    }

    /// Reads every class a `Signature` attribute mentions.
    ///
    /// The declared type of a generic member is rendered from the signature text,
    /// which loses the package (`Map<String, ?>`), so the names have to be
    /// harvested separately from the type the node shows (JRX-M4-002 §4.6).
    fn needs_signature(&mut self, signature: Option<&super::model::SignatureFacts>) {
        let Some(facts) = signature else {
            return;
        };
        let harvested = self.signature_names.entry(self.unit).or_default();
        for binary in super::model::signature_binary_names(&facts.text) {
            harvested.insert(binary);
        }
    }

    /// The arguments a `new T(...)` states only because the compiler asked for
    /// them: the inner class's enclosing instance (JLS 8.5.1, 8.8.1) and, for an
    /// anonymous class, the captured locals that trail the author's superclass
    /// arguments (JLS 8.1.3). A type no model in this request covered keeps all of
    /// them.
    fn dropped_actuals(&self, created: Option<&JavaTypeRef>) -> Vec<usize> {
        let Some(binary) = created.and_then(|ty| ty.binary_name.as_deref()) else {
            return Vec::new();
        };
        if let Some(positions) = self.anonymous_links.get(binary) {
            return positions
                .iter()
                .map(|position| usize::from(*position))
                .collect();
        }
        (0..usize::from(self.inner_links.get(binary).copied().unwrap_or(0))).collect()
    }

    /// The `new T(...) { ... }` an anonymous class file belongs to: the type the
    /// expression wrote and the declaration holding the body that followed it.
    /// Taking one marks it consumed, so a class file no site referred to still
    /// gets a compilation unit of its own instead of disappearing (§5.2).
    fn anonymous_graft(&mut self, created: Option<&JavaTypeRef>) -> Option<AnonymousGraft> {
        let binary = created?.binary_name.as_deref()?;
        let graft = self.anonymous.get(binary).copied()?;
        self.anonymous_used.insert(binary.to_string());
        Some(graft)
    }

    /// What a call of a synthetic accessor stood for, when the class hosting it came
    /// with the request. Only the static bridge shape counts: a same-named instance
    /// method the author wrote is not the compiler's (§5.2, JLS 6.6.1).
    fn access_for(&self, invocation: &JavaInvocationSemantic) -> Option<&Access> {
        if invocation.invocation_kind != InvocationKind::Static {
            return None;
        }
        let name = invocation.method.name.as_str();
        if !name.starts_with("access$") {
            return None;
        }
        let binary = invocation.method.owner.as_ref()?.binary_name.as_deref()?;
        self.accessors.get(&(binary.to_string(), name.to_string()))
    }

    /// The receiver spelling a bridge argument stands for. The argument of a bridge is
    /// always how the source reached the instance: a link field read leaves the
    /// receiver implicit (`priv`), another instance's link leaves that instance
    /// (`other.priv`), and anything else is an expression of its own.
    fn bridge_target(
        &mut self,
        id: &JavaExpressionId,
        method_id: &JavaMethodId,
        index: &BodyIndex<'_>,
    ) -> Option<AstNodeId> {
        match link_of(self, index, id, method_id) {
            LinkTrace::NotALink => Some(build_expression(self, id, method_id, index)),
            LinkTrace::This => None,
            LinkTrace::Through(receiver) => Some(receiver),
        }
    }

    /// A node spelling the class that hosts a static member, so the access resolves
    /// (§8.5). `None` when the member sits in the class being printed.
    fn owner_node(&mut self, owner: Option<&JavaTypeRef>) -> Option<AstNodeId> {
        let name = self.foreign_owner(owner)?;
        Some(self.push(
            AstNodeKind::Name(NamePayload { name, symbol: None }),
            AstNodeStatus::Complete,
            AstProvenance::synthetic(),
        ))
    }

    /// The owner spelling a member of *another* type has to keep, and the import
    /// that spelling needs.
    fn foreign_owner(&mut self, owner: Option<&JavaTypeRef>) -> Option<String> {
        let reference = owner?;
        let name = reference.display_name.as_deref()?;
        // The current class is already in scope, so qualifying its own members
        // only adds noise (`§8.8`).
        if Some(name) == self.class_name.as_deref() {
            return None;
        }
        self.spell(name);
        self.needs_type(reference);
        Some(name.to_string())
    }

    /// A node naming the enclosing instance the source had to spell out, `Outer.this`
    /// (JLS 15.8.4). A member reached through the link is normally written bare, but where
    /// the accessing class carries one of the same name the bare spelling resolves to that
    /// one instead, so naming the instance is the only reading left (JLS 6.5.2). `None`
    /// when the model leaves the owner unspelled, because `this.this` is no reading at all.
    fn enclosing_this(&mut self, owner: Option<&JavaTypeRef>) -> Option<AstNodeId> {
        let name = self.foreign_owner(owner)?;
        Some(self.push(
            AstNodeKind::This {
                qualifier: Some(name),
            },
            AstNodeStatus::Complete,
            AstProvenance::synthetic(),
        ))
    }

    /// Turns the names collected for one unit into `import` nodes.
    ///
    /// A nested type imports its outermost class (`Map.Entry` is reached by
    /// `java.util.Map`, JVMS 4.2.1); a type of the unit's own package or of
    /// `java.lang` is resolved by the compiler without a line, and a class of the
    /// default package cannot be imported at all. Two names that collide on their
    /// simple name are dropped rather than guessed at: the file then fails with a
    /// clear `cannot find symbol` and the recorded `RCV_GEN_003` says why (§8.3).
    fn take_imports(&mut self, package: Option<&str>, unit: usize) -> Vec<AstNodeId> {
        let mut collected = self.candidates.remove(&unit).unwrap_or_default();
        let spelled = self.spelled.remove(&unit).unwrap_or_default();
        // A harvested signature name earns a line only where the unit also spells
        // it. `CompletableFuture<List<AdminItem>>` renders as `CompletableFuture`,
        // so the argument's class is stated in the class file and written nowhere
        // in the output, and importing a type the file never names is its own
        // compile error when that type is not public or not on the classpath
        // (JLS 7.5).
        for binary in self.signature_names.remove(&unit).unwrap_or_default() {
            let top = binary
                .split_once('$')
                .map_or(binary.as_str(), |(head, _)| head);
            if top
                .rsplit_once('.')
                .is_some_and(|(_, simple)| spelled.contains(simple))
            {
                collected.insert(binary);
            }
        }
        let mut tops: BTreeSet<String> = BTreeSet::new();
        for binary in &collected {
            // `pkg.Outer$Inner` is written `Outer.Inner`; only `Outer` is a name
            // an import statement can carry (§4.2.1). Several members of the same
            // outer type collapse onto one line here, so this is a set: counting
            // `Map` and `Map.Entry` as two candidates would report a conflict
            // where the source has only ever named one type.
            let top = binary
                .split_once('$')
                .map_or(binary.as_str(), |(head, _)| head);
            let Some((pkg, _)) = top.rsplit_once('.') else {
                continue;
            };
            if pkg == "java.lang" || Some(pkg) == package {
                continue;
            }
            tops.insert(top.to_string());
        }
        let mut by_simple: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for top in &tops {
            let simple = top.rsplit('.').next().unwrap_or(top.as_str());
            by_simple.entry(simple).or_default().push(top.as_str());
        }
        let mut names: Vec<String> = Vec::new();
        for (simple, sources) in by_simple {
            if sources.len() > 1 {
                self.diagnostics.push(AstDiagnostic {
                    code: codes::RCV_GEN_003,
                    category: AstValidationCode::Symbol,
                    message: format!(
                        "{} types compete for the name {simple} ({}); none is imported",
                        sources.len(),
                        sources.join(", ")
                    ),
                    node: None,
                });
                continue;
            }
            if let Some(top) = sources.first() {
                names.push((*top).to_string());
            }
        }
        names.sort();
        names
            .into_iter()
            .map(|name| {
                self.push(
                    AstNodeKind::Import(name),
                    AstNodeStatus::Complete,
                    AstProvenance::synthetic(),
                )
            })
            .collect()
    }

    fn push(
        &mut self,
        kind: AstNodeKind,
        status: AstNodeStatus,
        provenance: AstProvenance,
    ) -> AstNodeId {
        let node_id = self.allocator.allocate();
        let confidence = match status {
            AstNodeStatus::Complete => SemanticConfidence::High,
            AstNodeStatus::Approximate => SemanticConfidence::Medium,
            AstNodeStatus::Partial => SemanticConfidence::Low,
            AstNodeStatus::Unsupported | AstNodeStatus::Invalid => SemanticConfidence::Unknown,
        };
        self.nodes.push(AstNode {
            header: AstNodeHeader {
                node_id,
                provenance,
                confidence,
                status,
            },
            kind,
        });
        self.status = JavaAstStatus::worst(
            self.status,
            match status {
                AstNodeStatus::Complete => JavaAstStatus::Complete,
                AstNodeStatus::Partial | AstNodeStatus::Approximate => JavaAstStatus::Partial,
                AstNodeStatus::Unsupported => JavaAstStatus::Unsupported,
                AstNodeStatus::Invalid => JavaAstStatus::Invalid,
            },
        );
        node_id
    }

    fn unknown_expr(&mut self, reason: impl Into<String>) -> AstNodeId {
        self.push(
            AstNodeKind::UnknownExpression(reason.into()),
            AstNodeStatus::Partial,
            AstProvenance::synthetic(),
        )
    }

    fn unknown_stmt(&mut self, reason: impl Into<String>) -> AstNodeId {
        self.push(
            AstNodeKind::UnknownStatement(reason.into()),
            AstNodeStatus::Partial,
            AstProvenance::synthetic(),
        )
    }

    fn add_symbol(&mut self, name: String, kind: SymbolKind, declaration: AstNodeId) -> SymbolId {
        let id = SymbolId(self.symbol_allocator);
        self.symbol_allocator += 1;
        self.symbols.push(Symbol {
            id,
            name,
            kind,
            declaration,
            resolution: SymbolResolution::Resolved,
        });
        id
    }
}

/// 从语义模型构建 AST（A0–A14）。
pub fn construct_ast(request: AstConstructionRequest<'_>) -> AstConstructionResult {
    let model = request.model;
    // Every class file this request delivered, which is the scope a compiler link or a
    // synthetic accessor has to be read against (§5.2).
    let group: Vec<&JavaSemanticModel> = [
        &[request.model][..],
        &request.nested_models,
        &request.anonymous_models,
        &request.extra_models,
    ]
    .concat();
    let mut builder = Builder {
        allocator: NodeIdAllocator::default(),
        nodes: Vec::new(),
        symbols: Vec::new(),
        symbol_allocator: 0,
        status: JavaAstStatus::Complete,
        diagnostics: Vec::new(),
        method_id: None,
        class_name: None,
        class_tail: None,
        return_is_boolean: false,
        declaring: None,
        candidates: BTreeMap::new(),
        signature_names: BTreeMap::new(),
        spelled: BTreeMap::new(),
        retiring: BTreeSet::new(),
        delegation_links: 0,
        inner_links: nested_link_formals(&request.nested_models),
        anonymous_links: anonymous_link_positions(&request.anonymous_models),
        anonymous: BTreeMap::new(),
        anonymous_used: BTreeSet::new(),
        captures: capture_fields(&group),
        links: link_fields(&group),
        accessors: access_shapes(&group),
        unit: 0,
    };

    // A1：编译单元 + package。
    let package = model.class.package_name.clone().map(|name| {
        builder.push(
            AstNodeKind::Package(name),
            AstNodeStatus::Complete,
            AstProvenance::synthetic(),
        )
    });
    // A2a：先把匿名类投影出来，宿主的方法体才能引用它们。一个匿名类的体内可以
    // 再创建另一个，所以按 `$` 的个数从深到浅排，内层先落成节点。
    project_anonymous(&mut builder, &request.anonymous_models);
    // A2：类型声明。
    let type_decl = build_type_declaration(&mut builder, model, false);
    // A2b：成员类挂到外部类的声明体内（§5.2）。一个 `$` 后缀的 class 文件在
    // Java 里从来不是独立的顶层类型，把它写成另一个文件会让外部类的
    // `State` 引用找不到符号；而匿名类由调用方分到 anonymous_models，局部类
    // 只能独立成文件。
    let mut nested = Vec::new();
    for member in &request.nested_models {
        nested.push(build_type_declaration(&mut builder, member, false));
    }
    if !nested.is_empty() {
        attach_nested_types(&mut builder, type_decl, nested);
    }
    // A2c：不属于本类成员的伴随 class 文件，各自成为独立编译单元。一个没能
    // 被任何 `new` 表达式收编的匿名类也走这条路：宁可多写一个文件，也不静默
    // 丢掉源码。
    let mut companions: Vec<&JavaSemanticModel> = request.extra_models.clone();
    for other in &request.anonymous_models {
        if !builder
            .anonymous_used
            .contains(other.class.binary_name.as_str())
        {
            companions.push(other);
        }
    }
    let mut units = Vec::new();
    for (offset, other) in companions.iter().enumerate() {
        // Every type this companion file names has to be imported by *it*, not by
        // the class the request pointed at (§8).
        builder.unit = offset + 1;
        let package = other.class.package_name.clone().map(|name| {
            builder.push(
                AstNodeKind::Package(name),
                AstNodeStatus::Complete,
                AstProvenance::synthetic(),
            )
        });
        let declaration = build_type_declaration(&mut builder, other, false);
        let imports = builder.take_imports(other.class.package_name.as_deref(), offset + 1);
        let unit = builder.push(
            AstNodeKind::CompilationUnit(CompilationUnitPayload {
                package,
                imports,
                declarations: vec![declaration],
            }),
            AstNodeStatus::Complete,
            AstProvenance::synthetic(),
        );
        units.push(unit);
    }
    builder.unit = 0;
    // A2d：类型引用收集到的限定名在本单元落成 import 节点（§8、JRX-M4-009 P3）。
    let imports = builder.take_imports(model.class.package_name.as_deref(), 0);
    let unit = builder.push(
        AstNodeKind::CompilationUnit(CompilationUnitPayload {
            package,
            imports,
            declarations: vec![type_decl],
        }),
        AstNodeStatus::Complete,
        AstProvenance::synthetic(),
    );

    // The outer class is the requested one, so its unit leads.
    let mut compilation_units = vec![unit];
    compilation_units.append(&mut units);

    let ast_id = JavaAstId(format!("ast:{}", model.class.binary_name));
    let source_map = JavaAstSourceMap {
        entries: builder
            .nodes
            .iter()
            .map(|node| (node.header.node_id, node.header.provenance.clone()))
            .collect(),
    };
    let symbol_table = JavaSymbolTable {
        symbols: builder.symbols.clone(),
    };
    let mut ast = JavaAst {
        ast_id,
        language_version: request.language_version,
        nodes: std::mem::take(&mut builder.nodes),
        compilation_units,
        symbol_table,
        source_map,
        diagnostics: std::mem::take(&mut builder.diagnostics),
        status: builder.status,
    };
    // invariant 15：以节点推导的聚合状态为准。
    let validation = AstValidator::new(&ast).validate();
    if matches!(validation.status, AstValidationStatus::Invalid) {
        ast.status = JavaAstStatus::worst(ast.status, JavaAstStatus::Invalid);
    }
    AstConstructionResult { ast, validation }
}

/// A2b：把成员类声明挂到外部类的 `nested_types` 上（§5.2）。
///
/// 生成器本来就会递归 `nested_types`，所以投影只需要把节点 id 填进去；
/// 一个成员类如果以顶层声明的形式抵达生成器，就是在声称一个并不存在的 Java
/// 程序结构，并使外部类对它的引用变成 `cannot find symbol`。
fn attach_nested_types(builder: &mut Builder, outer: AstNodeId, nested: Vec<AstNodeId>) {
    let Some(slot) = usize::try_from(outer.0)
        .ok()
        .and_then(|at| builder.nodes.get_mut(at))
    else {
        return;
    };
    if let AstNodeKind::TypeDeclaration(payload) = &mut slot.kind {
        payload.nested_types = nested;
    }
}

/// A2–A9：类型声明及其成员。
///
/// `anonymous` says this declaration is the body of a `new T(...) { ... }` expression
/// rather than a type of its own (JLS 15.9.5). One case cannot be read off the model:
/// javac's generated anonymous constructor carries no `ACC_SYNTHETIC` on the method,
/// only on the fields it fills, so §5.4 leaves it standing.
fn build_type_declaration(
    builder: &mut Builder,
    model: &JavaSemanticModel,
    anonymous: bool,
) -> AstNodeId {
    let class = &model.class;
    // Members are projected under the class being declared, so a static call
    // can decide whether its owner is `this` class or another one.
    builder.class_name = Some(class.name.clone());
    builder.class_tail = class.internal_name.rsplit('/').next().map(str::to_string);
    // The class signature carries the generic superclass and interface types, whose
    // package appears nowhere else once the erased descriptor is used (§8).
    builder.needs_signature(class.signature.as_ref());
    let status = status_from_node(class.status);
    let is_enum = class.class_kind == JavaClassKind::Enum;
    // An enum's direct superclass is `java.lang.Enum<E>` implicitly and cannot
    // be written in source (JLS 8.9), and `final` is set by javac on every enum
    // that declares no constant-specific body, which the language also forbids
    // declaring (JLS 8.9.1). Printing either would claim a modifier the author
    // never wrote, so both are dropped for this kind (§5.3).
    let superclass = if is_enum {
        None
    } else {
        class
            .superclass
            .as_ref()
            .map(|ty| build_type_ref(builder, ty))
    };
    let mut modifiers = class.modifiers.clone();
    if is_enum {
        modifiers.flags.retain(|flag| *flag != JavaModifier::Final);
    }
    let interfaces: Vec<AstNodeId> = class
        .interfaces
        .iter()
        .map(|ty| build_type_ref(builder, ty))
        .collect();
    // A3：成员声明（字段 + 方法，类文件序）。
    // An enum's constants are declared in the body header, not as fields, and
    // its compiler-made members are not source at all: `$VALUES` and `$values()`
    // carry ACC_SYNTHETIC, while `values()`/`valueOf(String)` are implicit per
    // JLS 8.9.3. The static initializer is the compiler's own constant
    // bootstrap, and emitting `static void <clinit>()` would print a name no
    // source can contain (§5.4, §17).
    let mut enum_constants = Vec::new();
    let mut members = Vec::new();
    // javac collects every static field initializer into `<clinit>` (JLS 8.7,
    // JVMS 2.9.2). When that is *all* the method holds, each assignment is the
    // declaration's initializer written back out where the source had it; a
    // `static void <clinit>()` is not a name any source can contain.
    let (static_initializer_method, static_initializer_index) = static_initializer_body(model);
    let static_initializers = static_initializer_index
        .as_ref()
        .and_then(|index| foldable_static_initializers(class, index));
    // JLS 8.7's other half: the instance variable initializers, which javac
    // copies into every constructor instead of collecting into one method.
    let instance_folds = instance_initializer_folds(class, model, anonymous);
    for field in &class.fields {
        if field.is_enum_constant {
            enum_constants.push(field.name.clone());
            continue;
        }
        if field.is_synthetic {
            continue;
        }
        let static_side = static_initializers
            .as_ref()
            .and_then(|initializers| initializers.get(&field.name))
            .zip(
                static_initializer_method
                    .as_ref()
                    .zip(static_initializer_index.as_ref()),
            )
            .map(|(value, (method_id, index))| (value, method_id, index));
        let instance_side = instance_folds
            .source
            .as_ref()
            .and_then(|(method_id, index)| {
                instance_folds
                    .by_field
                    .get(&field.name)
                    .map(|value| (value, method_id, index))
            });
        members.push(build_field(builder, field, static_side.or(instance_side)));
    }
    for method in &class.methods {
        if method.is_synthetic
            || (is_enum
                && (method.method_kind == super::model::JavaMethodKind::StaticInitializer
                    || is_implicit_enum_method(method, &class.name)))
        {
            continue;
        }
        // JLS 15.9.5.1: an anonymous class declaration states no constructor, and
        // the one in the class file is the compiler's own - it opens with the
        // enclosing instance and the captured locals §5.4 never prints. Its fields
        // carry ACC_SYNTHETIC; the method does not, so the skip has to be explicit.
        if anonymous && method.method_kind == super::model::JavaMethodKind::Constructor {
            continue;
        }
        if method.method_kind == super::model::JavaMethodKind::StaticInitializer
            && static_initializers.is_some()
        {
            // Every statement moved onto a field declaration above.
            continue;
        }
        let node = build_method(
            builder,
            method,
            model,
            instance_folds.retired.get(&method.method_id),
        );
        if method.method_kind == super::model::JavaMethodKind::StaticInitializer {
            // Only reached when the fold above declined: the statements are
            // kept, as the static block they then are.
            let built = usize::try_from(node.0)
                .ok()
                .and_then(|at| builder.nodes.get(at))
                .map(|slot| slot.kind.clone());
            let body = match built {
                Some(AstNodeKind::Method(payload)) => payload.body.unwrap_or_else(|| {
                    builder.push(
                        AstNodeKind::EmptyStatement,
                        AstNodeStatus::Partial,
                        AstProvenance::synthetic(),
                    )
                }),
                _ => {
                    members.push(node);
                    continue;
                }
            };
            if let Some(slot) = usize::try_from(node.0)
                .ok()
                .and_then(|at| builder.nodes.get_mut(at))
            {
                slot.kind = AstNodeKind::StaticInitializer(body);
            }
        }
        members.push(node);
    }
    let payload = TypeDeclarationPayload {
        name: class.name.clone(),
        binary_name: class.binary_name.clone(),
        class_kind: class.class_kind,
        modifiers,
        enum_constants,
        superclass,
        interfaces,
        type_parameters: Vec::new(),
        formal_type_parameters: spelled_formal_type_parameters(builder, class.signature.as_ref()),
        members,
        nested_types: Vec::new(),
        annotations: Vec::new(),
    };
    let node_id = builder.push(
        AstNodeKind::TypeDeclaration(payload),
        status,
        AstProvenance {
            bytecode_offsets: Vec::new(),
            method_id: None,
            expression_ids: Vec::new(),
            statement_ids: Vec::new(),
            source_refs: vec![AstSourceReference::ClassMember],
        },
    );
    builder.add_symbol(class.name.clone(), SymbolKind::Type, node_id);
    node_id
}

/// Whether a method is one of the two members JLS 8.9.3 declares implicitly for
/// every enum type.
///
/// Methods carry no `ACC_MANDATED` bit (JVMS table 4.6-A has no such flag for
/// methods), so identity comes from the shape the specification fixes exactly:
/// `E[] values()` and `E valueOf(String)` on the enum type itself, both static.
/// A source method with either signature would be a compile error, so matching
/// them is evidence rather than a name guess.
fn is_implicit_enum_method(method: &super::model::JavaMethodSemantic, enum_name: &str) -> bool {
    if !method.modifiers.contains(JavaModifier::Static) {
        return false;
    }
    match method.name.as_str() {
        "values" => {
            method.parameters.is_empty()
                && method
                    .return_type
                    .display_name
                    .as_deref()
                    .is_some_and(|name| name == format!("{enum_name}[]"))
        }
        "valueOf" => {
            method.parameters.len() == 1
                && method.parameters[0].parameter_type.display_name.as_deref() == Some("String")
                && method.return_type.display_name.as_deref() == Some(enum_name)
        }
        _ => false,
    }
}

/// Whether an enum constructor's first two formals are the pair the compiler
/// prepends (`String name, int ordinal` per JLS 8.9.2).
///
/// The check is on the declared types rather than on the count alone, so a source
/// constructor whose own first parameter is not this pair is left untouched.
fn enum_implicit_formals(parameters: &[super::model::JavaParameterSemantic]) -> bool {
    let (Some(name), Some(ordinal)) = (parameters.first(), parameters.get(1)) else {
        return false;
    };
    name.parameter_type.display_name.as_deref() == Some("String")
        && ordinal.parameter_type.display_name.as_deref() == Some("int")
}

/// Removes the leading `super(...)` statement the compiler wrote, not the author.
///
/// JLS 8.8.7.1 inserts a delegation into any constructor body that does not start
/// with one, so the `invokespecial <init>` in the bytecode is not evidence that
/// the source spelled it: a bare `super();` there is compiler text, and removing
/// it cannot change what the class does because the compiler puts it back. The
/// Hmmp corpus carried fourteen of them and the fixtures twelve, against sources
/// stating none.
///
/// An argument list is different evidence. `super(key)` names a superclass
/// constructor the author chose, so it is only dropped for an enum, where JLS
/// 8.9.3 forbids *any* superclass call in a constructor - which also makes the
/// `super(name, ordinal)` javac emits unwriteable source, and its invented
/// arguments were what rendered as `super(?, ?)`.
fn strip_inserted_super_call(
    builder: &mut Builder,
    body: Option<AstNodeId>,
    enum_delegation: bool,
) {
    let Some(body) = body else { return };
    let bare_only = !enum_delegation;
    let first_is_super = builder
        .nodes
        .iter()
        .find(|node| node.header.node_id == body)
        .and_then(|node| match &node.kind {
            AstNodeKind::Block(children) => children.first().copied(),
            _ => None,
        })
        .is_some_and(|statement| is_implicit_super_statement(builder, statement, bare_only));
    if !first_is_super {
        return;
    }
    if let Some(node) = builder
        .nodes
        .iter_mut()
        .find(|node| node.header.node_id == body)
        && let AstNodeKind::Block(children) = &mut node.kind
    {
        children.remove(0);
    }
}

/// Whether one statement is an expression statement calling `super(...)` with no
/// selected member, the shape of an inserted delegation. `bare_only` additionally
/// requires the empty argument list an implicit `super()` carries.
fn is_implicit_super_statement(builder: &Builder, statement: AstNodeId, bare_only: bool) -> bool {
    let Some(AstNodeKind::ExpressionStatement(expr)) = builder
        .nodes
        .iter()
        .find(|node| node.header.node_id == statement)
        .map(|node| &node.kind)
    else {
        return false;
    };
    let invocation = builder
        .nodes
        .iter()
        .find(|node| node.header.node_id == *expr)
        .map(|node| &node.kind);
    let Some(AstNodeKind::MethodInvocation(payload)) = invocation else {
        return false;
    };
    payload.name.is_empty()
        && (!bare_only || payload.arguments.is_empty())
        && payload.receiver.is_some_and(|receiver| {
            builder.nodes.iter().any(|node| {
                node.header.node_id == receiver && matches!(node.kind, AstNodeKind::Super)
            })
        })
}

/// A3/A5：字段。
/// The class's `<clinit>` and an index over its body, when it has one.
fn static_initializer_body(
    model: &JavaSemanticModel,
) -> (Option<JavaMethodId>, Option<BodyIndex<'_>>) {
    let Some(initializer) = model
        .class
        .methods
        .iter()
        .find(|method| method.method_kind == super::model::JavaMethodKind::StaticInitializer)
    else {
        return (None, None);
    };
    let method_id = initializer.method_id.clone();
    (Some(method_id.clone()), Some(body_index(model, &method_id)))
}

/// The static field initializers `<clinit>` holds, when every statement in it
/// is one (JLS 8.7).
///
/// javac collects the static field initializers, in declaration order, into
/// `<clinit>`. If the method holds nothing but `field = value;` assignments to
/// this class's own static fields, each assignment *is* the initializer the
/// source wrote on the declaration, and the method can be folded away. Anything
/// else - a static block, a local, a second write to one field - means the
/// statements have a life of their own, so `None` and the method is kept as a
/// `static { }` block.
fn foldable_static_initializers(
    class: &super::model::JavaClassSemantic,
    index: &BodyIndex<'_>,
) -> Option<BTreeMap<String, JavaExpressionId>> {
    let initializer = class
        .methods
        .iter()
        .find(|method| method.method_kind == super::model::JavaMethodKind::StaticInitializer)?;
    let entry = index
        .statements
        .get(initializer.body.as_ref()?.entry_block.as_ref()?)?;
    if entry.statement_kind != JavaStatementKind::Block {
        return None;
    }
    let mut by_field = BTreeMap::new();
    for child_id in &entry.children {
        let child = index.statements.get(child_id)?;
        let [expression_id] = child.expressions.as_slice() else {
            return None;
        };
        if child.statement_kind != JavaStatementKind::Expression {
            return None;
        }
        let expression = index.expressions.get(expression_id)?;
        let [target_id, value_id] = expression.operands.as_slice() else {
            return None;
        };
        if !matches!(expression.expression_kind, JavaExpressionKind::Assignment) {
            return None;
        }
        let target = index.expressions.get(target_id)?;
        let JavaExpressionKind::FieldAccess {
            target: None,
            name,
            is_super: false,
            ..
        } = &target.expression_kind
        else {
            return None;
        };
        let field = class.fields.iter().find(|field| field.name == *name)?;
        if !field.modifiers.contains(JavaModifier::Static)
            || field.is_synthetic
            || by_field.insert(name.clone(), value_id.clone()).is_some()
        {
            return None;
        }
    }
    Some(by_field)
}

/// One declaration initializer a constructor restates: the field it writes, the
/// statement writing it, and the value the source put on the declaration.
struct CopiedField {
    name: String,
    statement: JavaStatementId,
    value: JavaExpressionId,
}

/// One constructor read for the copies its body holds.
struct ConstructorCopies<'m> {
    method_id: JavaMethodId,
    index: BodyIndex<'m>,
    copied: Vec<CopiedField>,
}

impl ConstructorCopies<'_> {
    /// Whether this constructor restates one field's initializer.
    fn holds(&self, name: &str) -> bool {
        self.copied.iter().any(|field| field.name == name)
    }
}

/// The result of reading a class's constructors for JLS 8.7's copies.
struct InstanceFolds<'m> {
    /// The initializers that reached their field declarations.
    by_field: BTreeMap<String, JavaExpressionId>,
    /// The body those initializers are rendered out of.
    source: Option<(JavaMethodId, BodyIndex<'m>)>,
    /// Per constructor, the statements that are no longer its own text.
    retired: BTreeMap<JavaMethodId, BTreeSet<JavaStatementId>>,
    /// Whether every constructor statement landed somewhere in the output. A named
    /// class prints its own constructor, so it always does; an anonymous one states no
    /// constructor at all (JLS 15.9.5.1) and is accounted only while its generated
    /// body holds links, a delegation and declaration copies.
    accounted: bool,
}

/// The instance variable initializers javac copied into the constructors, and
/// the statements that therefore are not the constructor's own text.
///
/// JLS 8.7 runs an instance variable initializer as part of every constructor,
/// after the delegation to `Object` and before the body, and JVMS 2.9.2 shows
/// the result: `<init>` holds `this.tags = new HashMap();` for a field the source
/// declared as `Map<String, String> tags = new HashMap<>()`. The class therefore
/// arrives with a bare field and a constructor stating an assignment nobody wrote
/// there.
///
/// Shape separates nothing - `TruthCallSite` opens its only constructor with
/// `this.createdAt = System.currentTimeMillis();` as author text, and the two are
/// the same four instructions. The `LineNumberTable` separates them: javac
/// attributes a copied store to the line of the declaration, which precedes the
/// line the constructor's first instruction carries, while a store written in the
/// body carries its own line, at or after it (JRX-M4-011 §6.5: 字段声明与初始化表达式
/// 的对应必须有明确证据). A class file with no table - `-g:none` - states nothing
/// and the fold stays out.
///
/// The copies are a prefix: the scan stops at the first statement that is not
/// one, and everything after that first body statement is body.
///
/// A field folds only when every constructor that copied anything copied it.
/// JVMS 2.9.2 puts each instance initializer into *every* constructor that does
/// not delegate, and they are the same generated text; a constructor that lacks
/// the copy therefore says the declaration never had an initializer, and moving
/// it would give that constructor a field write its own source never made.
/// Constructors holding no copy at all are exempt - those are the ones delegating
/// to a sibling with `this(...)`, which runs the copies on their behalf.
///
/// An anonymous class is read differently, because it has no line evidence to read:
/// JLS 15.9.5.1 states no constructor, so javac attributes the whole generated body to
/// the `new T(...) {` line and every field declaration sits below it. What decides
/// instead is the destination of each store, which `anonymous_declaration_initializers`
/// reads.
fn instance_initializer_folds<'m>(
    class: &super::model::JavaClassSemantic,
    model: &'m JavaSemanticModel,
    anonymous: bool,
) -> InstanceFolds<'m> {
    let mut copies: Vec<ConstructorCopies<'m>> = Vec::new();
    let mut accounted = true;
    for method in class.methods.iter().filter(|method| {
        method.method_kind == super::model::JavaMethodKind::Constructor && !method.is_synthetic
    }) {
        let Some(entry) = method
            .body
            .as_ref()
            .and_then(|body| body.entry_block.as_ref())
        else {
            continue;
        };
        let index = body_index(model, &method.method_id);
        let Some(block) = index.statements.get(entry) else {
            continue;
        };
        if block.statement_kind != JavaStatementKind::Block {
            continue;
        }
        let (copied, ok) = if anonymous {
            anonymous_declaration_initializers(class, method, &index, block)
        } else {
            (
                copied_declaration_initializers(class, method, &index, block),
                true,
            )
        };
        accounted &= ok;
        if copied.is_empty() {
            continue;
        }
        copies.push(ConstructorCopies {
            method_id: method.method_id.clone(),
            index,
            copied,
        });
    }
    let mut folds = InstanceFolds {
        by_field: BTreeMap::new(),
        source: None,
        retired: BTreeMap::new(),
        accounted,
    };
    let Some(first) = copies.first() else {
        return folds;
    };
    for field in &first.copied {
        if copies[1..].iter().all(|other| other.holds(&field.name)) {
            folds
                .by_field
                .insert(field.name.clone(), field.value.clone());
        }
    }
    if folds.by_field.is_empty() {
        return folds;
    }
    for read in &copies {
        for field in &read.copied {
            if folds.by_field.contains_key(&field.name) {
                folds
                    .retired
                    .entry(read.method_id.clone())
                    .or_default()
                    .insert(field.statement.clone());
            }
        }
    }
    // The text is rendered out of one body's index; ids of another body's
    // identical copy are not in it.
    let first = copies.remove(0);
    folds.source = Some((first.method_id, first.index));
    folds
}

/// The copies one constructor of a named class holds of its field declarations, read
/// from the `LineNumberTable`. Empty when the table is absent or says nothing.
///
/// The constructor's own line is what the table records for its first instruction,
/// which is where the delegation (or an inner class's capture stores) sits: the body's
/// text and the copied declarations divide there.
fn copied_declaration_initializers(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    block: &JavaStatementSemantic,
) -> Vec<CopiedField> {
    let Some(header) = method.line_at(0) else {
        return Vec::new();
    };
    let mut copied: Vec<CopiedField> = Vec::new();
    for child in &block.children {
        // What the table reads at or after the constructor's own line opens the
        // method: the delegation, and for an inner class the stores of its captures.
        // The copies follow them, so a body statement can only be recognised once one
        // copy has been read (JRX-M4-011 §6.5).
        if copied.is_empty() && is_prologue(method, index, child, header) {
            continue;
        }
        let Some((name, value)) = copied_initializer(class, method, index, child, Some(header))
        else {
            break;
        };
        if copied.iter().any(|field| field.name == name) {
            // A second write to one field: the first is not provably the
            // declaration's, so nothing here is.
            break;
        }
        copied.push(CopiedField {
            name,
            statement: child.clone(),
            value,
        });
    }
    copied
}

/// The copies an anonymous class's generated constructor holds, and whether the body
/// states nothing else (JLS 8.7, 15.9.5.1).
///
/// javac compiles the entire body of `new T(...) { ... }` into the constructor it makes:
/// the stores of the `this$0`/`val$x` links, the delegation to the superclass, the copies
/// of the field declarations, and any instance initializer block the author spelled. The
/// graft prints no constructor, so the first three land safely - the links were never
/// source, the delegation is implicit, and the copies go back onto their declarations -
/// while a block has no home an anonymous class declaration can state. A body holding one
/// reports itself unaccounted, and the class is published as a compilation unit rather
/// than losing text.
fn anonymous_declaration_initializers(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    block: &JavaStatementSemantic,
) -> (Vec<CopiedField>, bool) {
    let mut copied: Vec<CopiedField> = Vec::new();
    let mut stores: BTreeSet<String> = BTreeSet::new();
    for child in &block.children {
        if copied.is_empty() {
            if is_delegation(index, child) {
                continue;
            }
            let position = u16::try_from(stores.len()).unwrap_or(u16::MAX);
            if let Some(name) = capture_store(class, method, index, child, position, &stores) {
                stores.insert(name);
                continue;
            }
        }
        // With no line to read the store against, the shape alone has to carry it: a
        // plain `this.field = value;` onto a field the output declares.
        let Some((name, value)) = copied_initializer(class, method, index, child, None) else {
            return (copied, false);
        };
        if copied.iter().any(|field| field.name == name) {
            return (copied, false);
        }
        copied.push(CopiedField {
            name,
            statement: child.clone(),
            value,
        });
    }
    (copied, true)
}

/// One constructor statement that is the copy of a declaration initializer: a
/// plain `this.field = value;` the `LineNumberTable` attributes to a line before
/// the constructor's own.
fn copied_initializer(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    id: &JavaStatementId,
    header: Option<u16>,
) -> Option<(String, JavaExpressionId)> {
    let statement = index.statements.get(id)?;
    if statement.statement_kind != JavaStatementKind::Expression {
        return None;
    }
    // A store the table places at or after the constructor's own first line is
    // the body's; only one before it can be a declaration's copy. `None` is the
    // anonymous reading, which has no line to divide the body at and decides on
    // the store's destination instead (JLS 15.9.5.1).
    if let Some(header) = header
        && statement_line(method, statement).is_none_or(|line| line >= header)
    {
        return None;
    }
    let [assignment_id] = statement.expressions.as_slice() else {
        return None;
    };
    let assignment = index.expressions.get(assignment_id)?;
    if assignment.expression_kind != JavaExpressionKind::Assignment {
        return None;
    }
    let [target_id, value_id] = assignment.operands.as_slice() else {
        return None;
    };
    let name = this_field_write(class, index, target_id)?;
    let field = class.fields.iter().find(|field| field.name == name)?;
    if field.modifiers.contains(JavaModifier::Static)
        || field.is_synthetic
        || field.constant_value.is_some()
    {
        return None;
    }
    if !initializer_value_is_declared(class, method, index, value_id) {
        return None;
    }
    Some((name, value_id.clone()))
}

/// The field a statement writes on the current object: the name of a field this
/// class declares, reached through `this.` spelled or implicit. `None` for a
/// write through another receiver, through `super`, or to a name the class does
/// not declare.
fn this_field_write(
    class: &super::model::JavaClassSemantic,
    index: &BodyIndex<'_>,
    target_id: &JavaExpressionId,
) -> Option<String> {
    let target = index.expressions.get(target_id)?;
    let JavaExpressionKind::FieldAccess {
        target: receiver,
        name,
        is_super: false,
        ..
    } = &target.expression_kind
    else {
        return None;
    };
    // `this.field`, spelled or implicit: a write through anything else is the
    // body's own work on another object.
    if !matches!(
        receiver
            .as_ref()
            .and_then(|id| index.expressions.get(id))
            .map(|node| &node.expression_kind),
        None | Some(JavaExpressionKind::ThisReference)
    ) {
        return None;
    }
    if !class.fields.iter().any(|field| field.name == *name) {
        return None;
    }
    Some(name.clone())
}

/// The compiler's own links a constructor opens with: the stores, the delegation
/// arguments, and the formals that fed them.
struct CaptureLinks {
    statements: Vec<JavaStatementId>,
    /// Leading arguments of the delegation that are links rather than values the author
    /// passed; the rendered call has to drop as many as the declaration does formals.
    delegation: u16,
    formals: u16,
}

/// JLS 8.8.1 gives the constructor of an inner class a first parameter naming the
/// immediately enclosing instance, and JLS 8.1.3 adds one per captured local for a
/// local or anonymous class. None of them is source text.
///
/// Three facts fix where they sit. The `this$0`/`val$x` fields carrying them later are
/// `ACC_SYNTHETIC` and never printed (§5.4), so a store into one names a symbol the
/// output does not declare and can only be the compiler's. JLS 8.8.7.1 makes the
/// delegation the first statement of a constructor body, so anything placed above it is
/// machine detail rather than text the author wrote. And a constructor that delegates
/// instead of initializing hands those same arguments to the other constructor, which
/// puts the links at the front of the delegation's argument list. Together they decide
/// what leaves the front of the declared parameter list (JRX-M4-011 §6.5).
fn capture_links(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
) -> CaptureLinks {
    let none = CaptureLinks {
        statements: Vec::new(),
        delegation: 0,
        formals: 0,
    };
    if !class.fields.iter().any(|field| field.is_synthetic) {
        return none;
    }
    let Some(entry) = method
        .body
        .as_ref()
        .and_then(|body| body.entry_block.as_ref())
    else {
        return none;
    };
    let Some(block) = index.statements.get(entry) else {
        return none;
    };
    if block.statement_kind != JavaStatementKind::Block {
        return none;
    }
    // Without the delegation there is nothing to read the run of stores against.
    let Some(delegation) = block
        .children
        .iter()
        .position(|child| is_delegation(index, child))
    else {
        return none;
    };
    if delegation > method.parameters.len() {
        return none;
    }
    let mut links = CaptureLinks {
        statements: Vec::new(),
        delegation: 0,
        formals: 0,
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    for child in block.children.iter().take(delegation) {
        let Some(name) = capture_store(class, method, index, child, links.formals, &names) else {
            // A statement above the delegation that is not a link store: the run is
            // not the compiler's, so none of it is.
            return none;
        };
        links.statements.push(child.clone());
        links.formals += 1;
        names.insert(name);
    }
    // A constructor that delegates to another constructor of its own class stores no
    // link, because the constructor below it does; the value travels through the front
    // of the delegation's argument list instead.
    if let Some(child) = block.children.get(delegation) {
        while let Some(name) = delegation_link(class, method, index, child, links.formals, &names) {
            links.delegation += 1;
            links.formals += 1;
            names.insert(name);
        }
    }
    links
}

/// The delegation JLS 8.8.7.1 opens a constructor body with, whether the author spelled
/// `super(...)`/`this(...)` or the compiler inserted the bare form.
fn is_delegation(index: &BodyIndex<'_>, id: &JavaStatementId) -> bool {
    let Some(statement) = index.statements.get(id) else {
        return false;
    };
    if statement.statement_kind != JavaStatementKind::Expression {
        return false;
    }
    let [only] = statement.expressions.as_slice() else {
        return false;
    };
    index.expressions.get(only).is_some_and(|node| {
        // The delegation reaches the model as an `<init>` whose surface says it
        // was written on `super`/`this` rather than on an object (§7.1).
        let JavaExpressionKind::ConstructorInvocation(call) = &node.expression_kind else {
            return false;
        };
        call.method.name == "<init>"
            && matches!(
                call.surface,
                InvocationSurface::SuperCall | InvocationSurface::ChainedInitializer
            )
    })
}

/// One opening store of a compiler link: `this.<synthetic field> = <one value>`, where
/// the field carries one of the two names javac reserves for the links, no earlier store
/// already wrote it, and the formal beneath the ones already read declares the type the
/// field carries.
fn capture_store(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    id: &JavaStatementId,
    position: u16,
    taken: &BTreeSet<String>,
) -> Option<String> {
    let statement = index.statements.get(id)?;
    if statement.statement_kind != JavaStatementKind::Expression {
        return None;
    }
    let [assignment_id] = statement.expressions.as_slice() else {
        return None;
    };
    let assignment = index.expressions.get(assignment_id)?;
    if assignment.expression_kind != JavaExpressionKind::Assignment {
        return None;
    }
    let [target_id, value_id] = assignment.operands.as_slice() else {
        return None;
    };
    let name = this_field_write(class, index, target_id)?;
    if taken.contains(&name) || !is_link_field(&name) {
        return None;
    }
    let field = class
        .fields
        .iter()
        .find(|field| field.name == name && field.is_synthetic)?;
    // A store of one value, and of the value this link carries.
    let value = index.expressions.get(value_id)?;
    if !link_is_formal(method, index, field, value, position) {
        return None;
    }
    Some(name)
}

/// One leading argument of the delegation that is a compiler link rather than a value
/// the author passed: the argument reads a synthetic link field by its own name, and the
/// formal beneath the ones already counted carries the type that field declares. A
/// constructor that delegates stores nothing, so this is the only place its enclosing
/// instance shows up (JLS 8.8.1).
fn delegation_link(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    id: &JavaStatementId,
    position: u16,
    taken: &BTreeSet<String>,
) -> Option<String> {
    let statement = index.statements.get(id)?;
    if statement.statement_kind != JavaStatementKind::Expression {
        return None;
    }
    let [only] = statement.expressions.as_slice() else {
        return None;
    };
    let node = index.expressions.get(only)?;
    let JavaExpressionKind::ConstructorInvocation(call) = &node.expression_kind else {
        return None;
    };
    // Only the delegation counts, and only the implicit-this form of it.
    if !matches!(
        call.surface,
        InvocationSurface::SuperCall | InvocationSurface::ChainedInitializer
    ) {
        return None;
    };
    let argument = call.arguments.get(usize::from(position))?;
    let value = index.expressions.get(argument)?;
    // Unlike a store, the argument names the link instead of writing it, so the name is
    // the only thing tying it to a field the class does not print.
    let JavaExpressionKind::VariableReference { name: written, .. } = &value.expression_kind else {
        return None;
    };
    let read = written.as_deref()?;
    let field = class.fields.iter().find(|field| {
        field.is_synthetic && is_link_field(&field.name) && field.name.ends_with(read)
    })?;
    if taken.contains(&field.name) || !link_is_formal(method, index, field, value, position) {
        return None;
    }
    Some(field.name.clone())
}

/// Whether a value is the formal the compiler added at `position` for one link: a read
/// naming that field (the `LocalVariableTable` spells the formal `this$0`/`val$base`
/// beside the field it fills) of a variable that is a parameter, carrying the type the
/// field declares. Anything else is the body's own work with its own values.
fn link_is_formal(
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    field: &super::model::JavaFieldSemantic,
    value: &JavaExpressionSemantic,
    position: u16,
) -> bool {
    let JavaExpressionKind::VariableReference {
        variable,
        name: written,
    } = &value.expression_kind
    else {
        return false;
    };
    if written
        .as_deref()
        .is_some_and(|read| !field.name.ends_with(read))
    {
        return false;
    }
    if variable
        .as_ref()
        .and_then(|id| index.variables.get(id))
        .is_some_and(|found| found.variable_kind != JavaVariableKind::Parameter)
    {
        return false;
    }
    let Some(parameter) = method
        .parameters
        .iter()
        .find(|parameter| parameter.position == position)
    else {
        return false;
    };
    parameter.parameter_type.display_name == field.field_type.display_name
}

/// Whether a written name is one of the compiler's captured-local slots (JLS 8.1.3),
/// and the variable name the source gave it. The field has to be `ACC_SYNTHETIC` and
/// declared by a class this request recovered: a source field that merely spells
/// `val$` keeps its receiver and its name.
fn captured_local(builder: &Builder, index: &BodyIndex<'_>, name: &str) -> Option<String> {
    let local = name
        .strip_prefix("val$")
        .filter(|local| !local.is_empty())?;
    let declared = index
        .class
        .fields
        .iter()
        .any(|field| field.is_synthetic && field.name == name)
        || builder.captures.contains(name);
    declared.then(|| local.to_string())
}

/// Whether a field name is one of the two links javac gives a nested class: the
/// enclosing instance (`this$0`) or a captured local (`val$x`). `ACC_SYNTHETIC`
/// alone is not enough - an enum's `$VALUES` is synthetic too and no constructor
/// stores a parameter into it.
fn is_link_field(name: &str) -> bool {
    name.starts_with("this$") || name.starts_with("val$")
}

/// Per nested type, the leading constructor formals the compiler added, when every
/// constructor of that type states the same count.
///
/// The enclosing-instance parameters of an inner class (JLS 8.8.1) are a property of
/// the type rather than of one constructor, so a disagreement says the reading is not
/// the compiler's and the sites stay as they are (JRX-M4-011 §6.5).
fn nested_link_formals(models: &[&JavaSemanticModel]) -> BTreeMap<String, u16> {
    let mut table: BTreeMap<String, u16> = BTreeMap::new();
    for model in models {
        let mut agreed: Option<u16> = None;
        let mut uniform = true;
        for method in &model.class.methods {
            if method.method_kind != super::model::JavaMethodKind::Constructor
                || method.is_synthetic
            {
                continue;
            }
            let found =
                capture_links(&model.class, method, &body_index(model, &method.method_id)).formals;
            if agreed.is_some_and(|seen| seen != found) {
                uniform = false;
                break;
            }
            agreed = Some(found);
        }
        if let Some(formals) = uniform
            .then_some(agreed)
            .flatten()
            .filter(|count| *count > 0)
        {
            table.insert(model.class.binary_name.clone(), formals);
        }
    }
    table
}

/// The constructor formals an **anonymous** class file is given by the compiler, by
/// position (JLS 8.1.3, 15.9.5.1).
///
/// javac lays the generated constructor out as the enclosing instance, then the
/// arguments the author wrote for the superclass, then the captured locals - so the
/// leading-count reading a member class gets here would drop an argument the source
/// passed and keep one the compiler added. The two counts come from the class's own
/// `ACC_SYNTHETIC` link fields, and a constructor whose parameters and superclass
/// delegation do not add up to that shape reports nothing, which leaves its sites
/// exactly as they are.
fn anonymous_link_positions(models: &[&JavaSemanticModel]) -> BTreeMap<String, Vec<u16>> {
    let mut table: BTreeMap<String, Vec<u16>> = BTreeMap::new();
    for model in models {
        let class = &model.class;
        let count = |prefix: &str| {
            class
                .fields
                .iter()
                .filter(|field| field.is_synthetic && field.name.starts_with(prefix))
                .count()
        };
        let (leading, trailing) = (count("this$"), count("val$"));
        let mut agreed: Option<Vec<u16>> = None;
        let mut uniform = true;
        for method in &class.methods {
            if method.method_kind != super::model::JavaMethodKind::Constructor
                || method.is_synthetic
            {
                continue;
            }
            let index = body_index(model, &method.method_id);
            let links = capture_links(class, method, &index);
            let authored = delegation_arity(&index, method)
                .and_then(|arity| arity.checked_sub(usize::from(links.delegation)));
            // Every link the class declares has to be one the constructor reads, and
            // what the delegation states beyond them is exactly the parameters the
            // links do not account for.
            let middle = method.parameters.len().checked_sub(leading + trailing);
            if usize::from(links.formals) != leading + trailing || authored != middle {
                uniform = false;
                break;
            }
            let last = method.parameters.len();
            let positions: Vec<u16> = (0..leading)
                .chain((last - trailing)..last)
                .filter_map(|position| u16::try_from(position).ok())
                .collect();
            if agreed
                .as_deref()
                .is_some_and(|seen| seen != positions.as_slice())
            {
                uniform = false;
                break;
            }
            agreed = Some(positions);
        }
        if let Some(positions) = uniform
            .then_some(agreed)
            .flatten()
            .filter(|p| !p.is_empty())
        {
            table.insert(class.binary_name.clone(), positions);
        }
    }
    table
}

/// How many arguments the delegation JLS 8.8.7.1 opens a constructor body with, which
/// is what separates the superclass arguments the author wrote from the compiler's
/// links.
fn delegation_arity(index: &BodyIndex<'_>, method: &JavaMethodSemantic) -> Option<usize> {
    let block = method
        .body
        .as_ref()
        .and_then(|body| body.entry_block.as_ref())
        .and_then(|entry| index.statements.get(entry))?;
    if block.statement_kind != JavaStatementKind::Block {
        return None;
    }
    let child = block
        .children
        .iter()
        .find(|child| is_delegation(index, child))?;
    let statement = index.statements.get(child)?;
    let [only] = statement.expressions.as_slice() else {
        return None;
    };
    let node = index.expressions.get(only)?;
    let JavaExpressionKind::ConstructorInvocation(call) = &node.expression_kind else {
        return None;
    };
    Some(call.arguments.len())
}

/// Every `val$<name>` field the class group declares as `ACC_SYNTHETIC` (JLS 8.1.3).
/// A read of one of these is a captured local, and the source spelled it by the
/// variable's own name.
fn capture_fields(models: &[&JavaSemanticModel]) -> BTreeSet<String> {
    models
        .iter()
        .flat_map(|model| model.class.fields.iter())
        .filter(|field| field.is_synthetic && field.name.starts_with("val$"))
        .map(|field| field.name.clone())
        .collect()
}

/// Every `this$<n>` field the class group declares as `ACC_SYNTHETIC` (JLS 8.1.3,
/// 8.8.1). Each class states only its own hop of the chain, so a read that walks two -
/// `this$1.this$0`, which is how an anonymous class nested in another one reaches the
/// host - can only be recognised as the compiler's link against the group.
fn link_fields(models: &[&JavaSemanticModel]) -> BTreeSet<String> {
    models
        .iter()
        .flat_map(|model| model.class.fields.iter())
        .filter(|field| field.is_synthetic && field.name.starts_with("this$"))
        .map(|field| field.name.clone())
        .collect()
}

/// Projects each anonymous class file into the nodes its creating expression needs,
/// deepest first: the body of one anonymous class may create another, and that site
/// has to find the inner declaration already minted (§5.2, JLS 15.9.5).
fn project_anonymous(builder: &mut Builder, models: &[&JavaSemanticModel]) {
    let mut ordered: Vec<&JavaSemanticModel> = models.to_vec();
    ordered.sort_by_key(|model| std::cmp::Reverse(model.class.binary_name.matches('$').count()));
    for model in ordered {
        let binary = model.class.binary_name.clone();
        if builder.anonymous.contains_key(&binary) {
            continue;
        }
        // The body's members are projected under the anonymous class itself, so a
        // bridge call or a captured read inside it resolves against the type the
        // compiler made rather than against the host (§8.8).
        builder.class_name = Some(model.class.name.clone());
        builder.class_tail = model
            .class
            .internal_name
            .rsplit('/')
            .next()
            .map(str::to_string);
        // The graft prints no constructor, which is free only while the generated one
        // holds links, a delegation and the copies of the field declarations. A body
        // with instance initializer text has nowhere to go, so the class is not grafted
        // and A2c publishes it as a compilation unit instead of losing statements.
        if !instance_initializer_folds(&model.class, model, true).accounted {
            continue;
        }
        let Some(created) = anonymous_header(builder, model) else {
            continue;
        };
        let declaration = build_type_declaration(builder, model, true);
        builder.anonymous.insert(
            binary,
            AnonymousGraft {
                created,
                declaration,
            },
        );
    }
}

/// The supertype a `new T(...) { ... }` expression wrote (JLS 15.9.5): the class the
/// anonymous type extends, unless that is only the implicit `java.lang.Object`, in
/// which case the interface it implements is what the source named. An anonymous class
/// can state exactly one of the two, so anything else is not a shape this reading can
/// write.
fn anonymous_header(builder: &mut Builder, model: &JavaSemanticModel) -> Option<AstNodeId> {
    let class = &model.class;
    let is_object = |ty: &JavaTypeRef| ty.binary_name.as_deref() == Some("java.lang.Object");
    let header: &JavaTypeRef = match class.superclass.as_ref() {
        Some(superclass) if !is_object(superclass) => {
            if !class.interfaces.is_empty() {
                return None;
            }
            superclass
        }
        Some(superclass) => match &class.interfaces[..] {
            [] => superclass,
            [only] => only,
            _ => return None,
        },
        // The adapter drops `java.lang.Object` from the model because source never writes
        // it, so "no superclass and no interface" is not missing evidence here: it is the
        // one anonymous shape whose header the author did spell, `new Object() { ... }`.
        None => match &class.interfaces[..] {
            [] => {
                let kind = named_type_kind(builder, "Object");
                return Some(builder.push(
                    kind,
                    AstNodeStatus::Complete,
                    AstProvenance::synthetic(),
                ));
            }
            [only] => only,
            _ => return None,
        },
    };
    Some(build_type_ref(builder, header))
}

/// What one of the compiler's synthetic accessors really does (JLS 6.6.1).
///
/// A private member reached from outside the class that declares it is not accessible at
/// the instruction level either, so javac writes a static bridge into the owner and
/// rewrites every use into a call of it. The bridge is `ACC_SYNTHETIC`, so §5.4 never
/// prints it: a call left standing names a method the output does not declare, and its
/// arguments arrive as reads of the link fields that are likewise never printed. Each
/// shape records the author's expression the call was written for, naming its parts by
/// the bridge parameter that carries them.
#[derive(Clone)]
enum Access {
    /// A read of `field`, on the parameter `receiver` (`None`: a static field).
    Read {
        /// Which argument holds the instance, if the member is not static.
        receiver: Option<usize>,
        /// The field the source named.
        field: String,
    },
    /// A write `field = <the parameter `value`>`.
    Write {
        /// Which argument holds the instance, if the member is not static.
        receiver: Option<usize>,
        /// The field the source assigned to.
        field: String,
        /// Which argument holds the value.
        value: usize,
    },
    /// A call of `name` on the parameter `receiver`, forwarding `arguments`.
    Call {
        /// Which argument holds the receiver (`None`: a static method).
        receiver: Option<usize>,
        /// The method the source called.
        name: String,
        /// Which arguments the source passed on, in order.
        arguments: Vec<usize>,
    },
}

/// Whether a bridge states one operation on one member of the class that hosts it.
///
/// The shape is read out of a body the recovery stages rebuilt, so it is only trusted
/// once the member it names really belongs to the class: a misread would rewrite a call
/// into an access the output cannot resolve.
fn describes(access: &Access, class: &JavaClassSemantic) -> bool {
    match access {
        Access::Read { field, .. } | Access::Write { field, .. } => {
            class.fields.iter().any(|found| &found.name == field)
        }
        Access::Call { name, .. } => class.methods.iter().any(|found| &found.name == name),
    }
}

/// The operation a bridge body states, or `None` when it states more than one.
fn access_shape(
    class: &JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
) -> Option<Access> {
    let entry = method.body.as_ref()?.entry_block.as_ref()?;
    let block = index.statements.get(entry)?;
    if block.statement_kind != JavaStatementKind::Block {
        return None;
    }
    // The body is the one operation the source wrote, plus - for a write - the
    // hand-back of the value the caller was compiled to discard.
    let mut core: Option<&JavaExpressionId> = None;
    for child in &block.children {
        let statement = index.statements.get(child)?;
        if !matches!(
            statement.statement_kind,
            JavaStatementKind::Expression | JavaStatementKind::Return { .. }
        ) {
            return None;
        }
        let [only] = statement.expressions.as_slice() else {
            // A bare `return;` says nothing the caller needs.
            if statement.expressions.is_empty() && core.is_some() {
                continue;
            }
            return None;
        };
        match core {
            None => core = Some(only),
            Some(_) if bridge_slot(class, method, index, only).is_some() => {}
            Some(_) => return None,
        }
    }
    let node = index.expressions.get(core?)?;
    match &node.expression_kind {
        JavaExpressionKind::FieldAccess {
            target,
            name,
            is_super: false,
            ..
        } => Some(Access::Read {
            receiver: link_slot(class, method, index, target.as_ref())?,
            field: name.clone(),
        }),
        // The store reaches the model as an assignment whose operands are the
        // target and the value, exactly the two the source named.
        JavaExpressionKind::Assignment => {
            let [target, value] = node.operands.as_slice() else {
                return None;
            };
            let write = index.expressions.get(target)?;
            let JavaExpressionKind::FieldAccess {
                target: receiver,
                name: field,
                is_super: false,
                ..
            } = &write.expression_kind
            else {
                return None;
            };
            Some(Access::Write {
                receiver: link_slot(class, method, index, receiver.as_ref())?,
                field: field.clone(),
                value: bridge_slot(class, method, index, value)?,
            })
        }
        JavaExpressionKind::MethodInvocation(call) => Some(Access::Call {
            receiver: link_slot(class, method, index, call.receiver.as_ref())?,
            name: call.method.name.clone(),
            arguments: call
                .arguments
                .iter()
                .map(|argument| bridge_slot(class, method, index, argument))
                .collect::<Option<Vec<_>>>()?,
        }),
        _ => None,
    }
}

/// Which bridge parameter an expression reads: javac names them `x0`, `x1` … and the
/// `LocalVariableTable` carries those, so a read reaches the model by that name.
fn bridge_slot(
    class: &JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    id: &JavaExpressionId,
) -> Option<usize> {
    let node = index.expressions.get(id)?;
    let name = match &node.expression_kind {
        JavaExpressionKind::VariableReference { name, .. } => name.clone()?,
        other => {
            let JavaExpressionKind::FieldAccess {
                target: None, name, ..
            } = other
            else {
                return None;
            };
            name.clone()
        }
    };
    let slot = name.strip_prefix('x')?.parse::<usize>().ok()?;
    (slot < method.parameters.len() && !declared_field(class, &name)).then_some(slot)
}

/// The receiver a bridge reaches its member through: the parameter holding it, or
/// `None` when the member is static and the body reads the class itself.
fn link_slot(
    class: &JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    id: Option<&JavaExpressionId>,
) -> Option<Option<usize>> {
    Some(match id {
        None => None,
        Some(id) => Some(bridge_slot(class, method, index, id)?),
    })
}

/// Whether the class declares a field of that name.
fn declared_field(class: &JavaClassSemantic, name: &str) -> bool {
    class.fields.iter().any(|field| field.name == name)
}

/// Per class that hosts them, what each of its synthetic accessors does.
///
/// The bridge always sits in the class owning the private member, which for a use inside
/// a nested class is a model the request delivers alongside (§5.2), so one table can say
/// what a call written in one class stood for in another. Two bridges sharing one name
/// are dropped rather than guessed at.
fn access_shapes(models: &[&JavaSemanticModel]) -> BTreeMap<(String, String), Access> {
    let mut table: BTreeMap<(String, String), Access> = BTreeMap::new();
    let mut ambiguous: BTreeSet<(String, String)> = BTreeSet::new();
    for model in models {
        for method in &model.class.methods {
            if !method.is_synthetic || !method.name.starts_with("access$") {
                continue;
            }
            let key = (model.class.binary_name.clone(), method.name.clone());
            if ambiguous.contains(&key) {
                continue;
            }
            let index = body_index(model, &method.method_id);
            let Some(access) = access_shape(&model.class, method, &index) else {
                continue;
            };
            if !describes(&access, &model.class) {
                continue;
            }
            if table.insert(key.clone(), access).is_some() {
                table.remove(&key);
                ambiguous.insert(key);
            }
        }
    }
    table
}

/// Where an expression that reads a compiler link leaves the receiver of the member
/// access written on it (JLS 8.5.1, 8.1.3).
enum LinkTrace {
    /// Not an enclosing-instance read.
    NotALink,
    /// This class's own enclosing instance, which the source never names.
    This,
    /// Another instance's enclosing instance, which the source named by that instance.
    Through(AstNodeId),
}

/// The receiver an access written on an enclosing-instance link is spelled with. The
/// field is `ACC_SYNTHETIC` and §5.4 never prints it, so `this$0` leaves no receiver,
/// `other.this$0` leaves `other`, and `this.this$0` leaves nothing to spell either.
/// A captured-local link (`val$base`) is deliberately absent: its receiver is a local
/// this class may not even be printed beside, so dropping it would lose a value.
fn link_of(
    builder: &mut Builder,
    index: &BodyIndex<'_>,
    id: &JavaExpressionId,
    method_id: &JavaMethodId,
) -> LinkTrace {
    let Some(node) = index.expressions.get(id) else {
        return LinkTrace::NotALink;
    };
    let is_link = |name: &str| {
        name.starts_with("this$")
            && (index
                .class
                .fields
                .iter()
                .any(|field| field.is_synthetic && field.name == name)
                || builder.links.contains(name))
    };
    let target = match &node.expression_kind {
        JavaExpressionKind::VariableReference {
            name: Some(read), ..
        } if is_link(read) => {
            return LinkTrace::This;
        }
        JavaExpressionKind::FieldAccess {
            target,
            name,
            is_super: false,
            ..
        } if is_link(name) => target.as_ref(),
        _ => return LinkTrace::NotALink,
    };
    let Some(target) = target else {
        return LinkTrace::This;
    };
    match link_of(builder, index, target, method_id) {
        // A link read through another link is still only that other instance.
        found @ (LinkTrace::This | LinkTrace::Through(_)) => found,
        // The receiver is an expression in its own right; rendering it is what the
        // source wrote before the dot - and `this` is the one spelling that says
        // nothing, because the enclosing instance is reached implicitly (JLS 8.5.1).
        LinkTrace::NotALink => {
            let base = build_expression(builder, target, method_id, index);
            if matches!(
                node_slot(builder, base).map(|slot| &slot.kind),
                Some(AstNodeKind::This { qualifier: None })
            ) {
                LinkTrace::This
            } else {
                LinkTrace::Through(base)
            }
        }
    }
}

/// Whether a *field* named `name` is still reachable with no receiver once the link drops
/// (JLS 6.5.2). A field declared here, or a variable in scope, answers to the bare spelling
/// first, and then the instance has to be named instead - [`Builder::enclosing_this`] carries
/// that reading (JLS 15.8.4).
/// Methods are not consulted: they sit in a namespace of their own, so a nested class may
/// declare `priv()` and still read the enclosing `priv` through the bare name
/// (JLS 6.5.6.1).
fn outer_field_visible(index: &BodyIndex<'_>, name: &str) -> bool {
    let taken = |declared: &Option<String>| declared.as_deref() == Some(name);
    !(index.class.fields.iter().any(|field| field.name == name)
        || index
            .variables
            .values()
            .any(|variable| taken(&variable.name))
        || index.materialized.values().any(|stored| stored == name))
}

/// The same question for a *method* (JLS 6.5.3). Only a method declared by the accessing
/// class can win the bare name away - a field or a local of the same spelling is in the
/// other namespace and never obscures a call.
fn outer_method_visible(index: &BodyIndex<'_>, name: &str) -> bool {
    !index.class.methods.iter().any(|method| method.name == name)
}

/// Renders the author's expression a bridge call was written for (§12, JLS 6.6.1), or
/// `None` when the call site does not carry the arguments the reading assumed - the
/// call is then left standing rather than rewritten into a guess.
fn inline_access(
    builder: &mut Builder,
    access: Access,
    owner: Option<&JavaTypeRef>,
    actuals: &[JavaExpressionId],
    method_id: &JavaMethodId,
    index: &BodyIndex<'_>,
) -> Option<AstNodeKind> {
    match access {
        Access::Read { receiver, field } => {
            let mut target = match receiver {
                // A static member of another class keeps its owner: bare `stat` would
                // resolve to nothing here (§8.5).
                None => builder.owner_node(owner),
                Some(slot) => builder.bridge_target(actuals.get(slot)?, method_id, index),
            };
            // An implicit receiver is the bare name the source spelled, which has to
            // still reach this member rather than one of the same name here (JLS 6.5).
            // Where it does not, the source can only have named the instance (JLS 15.8.4).
            if receiver.is_some() && target.is_none() && !outer_field_visible(index, &field) {
                target = Some(builder.enclosing_this(owner)?);
            }
            Some(AstNodeKind::FieldAccess {
                receiver: target,
                name: field,
                is_super: false,
            })
        }
        Access::Write {
            receiver,
            field,
            value,
        } => {
            let mut left = match receiver {
                None => builder.owner_node(owner),
                Some(slot) => builder.bridge_target(actuals.get(slot)?, method_id, index),
            };
            let right = build_expression(builder, actuals.get(value)?, method_id, index);
            if receiver.is_some() && left.is_none() && !outer_field_visible(index, &field) {
                left = Some(builder.enclosing_this(owner)?);
            }
            let target = builder.push(
                AstNodeKind::FieldAccess {
                    receiver: left,
                    name: field,
                    is_super: false,
                },
                AstNodeStatus::Complete,
                AstProvenance::synthetic(),
            );
            Some(AstNodeKind::Assignment {
                target,
                operator: "=".to_string(),
                value: right,
            })
        }
        Access::Call {
            receiver,
            name,
            arguments,
        } => {
            let mut forwarded: Vec<AstNodeId> = Vec::with_capacity(arguments.len());
            for slot in &arguments {
                let id = actuals.get(*slot)?;
                forwarded.push(build_expression(builder, id, method_id, index));
            }
            let (mut recv, qualifier) = match receiver {
                None => (None, builder.foreign_owner(owner)),
                Some(slot) => (
                    builder.bridge_target(actuals.get(slot)?, method_id, index),
                    None,
                ),
            };
            if receiver.is_some() && recv.is_none() && !outer_method_visible(index, &name) {
                recv = Some(builder.enclosing_this(owner)?);
            }
            Some(AstNodeKind::MethodInvocation(MethodInvocationPayload {
                receiver: recv,
                qualifier,
                name,
                arguments: forwarded,
            }))
        }
    }
}

/// Whether one statement sits in the constructor's prologue, the part the
/// `LineNumberTable` reads at or after the constructor's own line: the delegation
/// to `super`/`this`, and an inner class's stores of its captured names.
fn is_prologue(
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    id: &JavaStatementId,
    header: u16,
) -> bool {
    index
        .statements
        .get(id)
        .and_then(|statement| statement_line(method, statement))
        .is_some_and(|line| line >= header)
}

/// The source line a statement begins on, read off the method's
/// `LineNumberTable` at the earliest offset its evidence names (JVMS 4.7.12).
fn statement_line(method: &JavaMethodSemantic, statement: &JavaStatementSemantic) -> Option<u16> {
    let offset = statement
        .origin
        .sources
        .iter()
        .filter_map(|source| source.bytecode_offset())
        .min()?;
    method.line_at(offset)
}

/// Whether the value of a copied initializer states nothing but what a field
/// declaration is allowed to state.
///
/// JLS 8.3.3 keeps a constructor's parameters and locals out of its class's
/// variable initializers, so a value reading one is the body's own work whatever
/// the line table claims. A `val$` capture of an enclosing method's local is the
/// same value wearing a field's name, and a lambda is not hoistable either: its
/// text lives in a synthetic method this graph cannot see into, so moving it onto
/// a declaration could print a name only that method knows.
fn initializer_value_is_declared(
    class: &super::model::JavaClassSemantic,
    method: &JavaMethodSemantic,
    index: &BodyIndex<'_>,
    root: &JavaExpressionId,
) -> bool {
    let mut pending = vec![root.clone()];
    let mut seen: BTreeSet<JavaExpressionId> = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(node) = index.expressions.get(&id) else {
            return false;
        };
        match &node.expression_kind {
            JavaExpressionKind::Unknown | JavaExpressionKind::Lambda { .. } => return false,
            JavaExpressionKind::MethodInvocation(call)
                if call.invocation_kind == InvocationKind::Dynamic =>
            {
                return false;
            }
            JavaExpressionKind::VariableReference { variable, name } => {
                if name.as_deref().is_some_and(|written| {
                    method
                        .parameters
                        .iter()
                        .any(|parameter| parameter.name.as_deref() == Some(written))
                }) {
                    return false;
                }
                let reads_field = variable
                    .as_ref()
                    .and_then(|id| index.variables.get(id))
                    .is_some_and(|found| found.variable_kind == JavaVariableKind::Field);
                if !reads_field {
                    return false;
                }
            }
            JavaExpressionKind::FieldAccess { name, .. }
                if class
                    .fields
                    .iter()
                    .any(|field| field.name == *name && field.is_synthetic) =>
            {
                return false;
            }
            _ => {}
        }
        pending.extend(expression_children(node).into_iter().cloned());
    }
    true
}

/// Every expression one node nests, whether or not `operands` already lists it.
///
/// `operands` is the source-order list the renderer walks (JRX-M4-002 §7.1); an
/// invocation keeps its receiver and arguments in its own struct and an array
/// creation its dimensions, so a walk looking for a name has to ask both places.
fn expression_children(node: &JavaExpressionSemantic) -> Vec<&JavaExpressionId> {
    let mut ids: Vec<&JavaExpressionId> = node.operands.iter().collect();
    match &node.expression_kind {
        JavaExpressionKind::MethodInvocation(call)
        | JavaExpressionKind::ConstructorInvocation(call) => {
            ids.extend(call.receiver.iter());
            ids.extend(call.arguments.iter());
        }
        JavaExpressionKind::NewObject { arguments, .. } => ids.extend(arguments.iter()),
        JavaExpressionKind::NewArray {
            dimensions,
            initializer,
            ..
        } => {
            ids.extend(dimensions.iter());
            ids.extend(initializer.iter());
        }
        JavaExpressionKind::Lambda { captures, .. } => ids.extend(captures.iter()),
        _ => {}
    }
    ids
}

fn build_field(
    builder: &mut Builder,
    field: &super::model::JavaFieldSemantic,
    initializer: Option<(&JavaExpressionId, &JavaMethodId, &BodyIndex<'_>)>,
) -> AstNodeId {
    // The `Signature` attribute is the only place a field's type arguments
    // survive: the descriptor erases them, so `AtomicReference<State>` and
    // `AtomicReference` are the same descriptor. When a signature is present and
    // parses completely it is the declared type; otherwise the erased one is kept,
    // never a guessed generic (§4.6, JRX-M4-002 §5.5).
    builder.needs_signature(field.signature.as_ref());
    let generic = field.signature.as_ref().and_then(|facts| {
        super::model::signature_display_in(
            &facts.text,
            builder.class_tail.as_deref().unwrap_or_default(),
        )
    });
    let declared_type = match generic {
        Some(display) => build_type_ref(builder, &JavaTypeRef::raw_fallback(display)),
        None => build_type_ref(builder, &field.field_type),
    };
    let initializer = match initializer {
        Some((value, method_id, index)) => {
            builder.method_id = Some(method_id.clone());
            let node = build_expression(builder, value, method_id, index);
            builder.method_id = None;
            Some(node)
        }
        // A compile-time constant reaches the class file as a `ConstantValue`
        // attribute and never passes through `<clinit>` (JVMS 4.7.2).
        None => match (&field.constant_value, &field.initializer) {
            (Some(constant), _) => literal_text(constant).map(|text| {
                builder.push(
                    AstNodeKind::Literal(LiteralPayload { text }),
                    AstNodeStatus::Complete,
                    AstProvenance::synthetic(),
                )
            }),
            (None, Some(_)) => Some(builder.unknown_expr("field initializer expression")),
            (None, None) => None,
        },
    };
    let payload = FieldPayload {
        name: field.name.clone(),
        declared_type,
        modifiers: field.modifiers.clone(),
        initializer,
        is_enum_constant: field.is_enum_constant,
        is_synthetic: field.is_synthetic,
        annotations: Vec::new(),
    };
    builder.push(
        AstNodeKind::Field(payload),
        status_from_node(field.status),
        AstProvenance {
            bytecode_offsets: Vec::new(),
            method_id: None,
            expression_ids: Vec::new(),
            statement_ids: Vec::new(),
            source_refs: vec![AstSourceReference::ClassMember],
        },
    )
}

/// A3/A6/A8：方法与方法体。
fn build_method(
    builder: &mut Builder,
    method: &super::model::JavaMethodSemantic,
    model: &JavaSemanticModel,
    retired: Option<&BTreeSet<JavaStatementId>>,
) -> AstNodeId {
    builder.method_id = Some(method.method_id.clone());
    // A generic method names its parameter, return and bound types only in the
    // signature; the erased descriptor reduces all of them to `Object` (§4.6).
    builder.needs_signature(method.signature.as_ref());
    // The signature states the parameter and return types the source wrote; the
    // erased descriptor reduces type variables to Object. It is only usable when
    // its parameter count matches the descriptor's: javac prepends synthetic
    // formals (enum name/ordinal, an inner class's enclosing instance) that no
    // signature mentions, and aligning past them would name the wrong types.
    let generic = method
        .signature
        .as_ref()
        .and_then(|facts| {
            super::model::method_signature_display_in(
                &facts.text,
                builder.class_tail.as_deref().unwrap_or_default(),
            )
        })
        .filter(|(parameters, _)| parameters.len() == method.parameters.len());
    builder.return_is_boolean = method.return_type.display_name.as_deref() == Some("boolean");
    let is_enum_constructor = model.class.class_kind == JavaClassKind::Enum
        && method.method_kind == super::model::JavaMethodKind::Constructor;
    let is_constructor = method.method_kind == super::model::JavaMethodKind::Constructor;
    // The links an inner, local or anonymous class's constructor takes on the
    // compiler's behalf, read once because they decide both the formal list and
    // the statements opening the body.
    let links = if is_constructor {
        capture_links(&model.class, method, &body_index(model, &method.method_id))
    } else {
        CaptureLinks {
            statements: Vec::new(),
            delegation: 0,
            formals: 0,
        }
    };
    let return_type = if method.method_kind == super::model::JavaMethodKind::Constructor {
        None
    } else {
        Some(match &generic {
            Some((_, returned)) => {
                build_type_ref(builder, &JavaTypeRef::raw_fallback(returned.clone()))
            }
            None => build_type_ref(builder, &method.return_type),
        })
    };
    let parameters: Vec<AstNodeId> = method
        .parameters
        .iter()
        .enumerate()
        // JLS 8.9.2: the compiler prepends `String name, int ordinal` to every
        // declared enum constructor, and writing that pair by hand is not what
        // the source did. Dropping the two - only when the shape matches exactly -
        // recovers the declared parameter list (§5.4).
        .filter(|(index, _parameter)| {
            !(is_enum_constructor && *index < 2 && enum_implicit_formals(&method.parameters))
        })
        // JLS 8.8.1, 8.1.3: the enclosing-instance and captured-local formals go
        // with the stores retired below, so the declared list starts after them.
        .filter(|(index, _parameter)| *index >= usize::from(links.formals))
        .map(|(index, parameter)| {
            let ty = match &generic {
                Some((parameters, _)) => build_type_ref(
                    builder,
                    &JavaTypeRef::raw_fallback(parameters[index].clone()),
                ),
                None => build_type_ref(builder, &parameter.parameter_type),
            };
            builder.push(
                AstNodeKind::Parameter(ParameterPayload {
                    name: parameter.name.clone(),
                    parameter_type: ty,
                    modifiers: parameter.modifiers.clone(),
                    position: parameter.position,
                }),
                status_from_node(parameter.status),
                AstProvenance {
                    bytecode_offsets: Vec::new(),
                    method_id: Some(method.method_id.clone()),
                    expression_ids: Vec::new(),
                    statement_ids: Vec::new(),
                    source_refs: vec![AstSourceReference::ClassMember],
                },
            )
        })
        .collect();
    // A8/A9：方法体。
    let body = method.body.as_ref().and_then(|body| {
        body.entry_block.as_ref().map(|entry| {
            let index = body_index(model, &body.method_id);
            // Which names this body minted is the only surviving record of which
            // locals the source never declared, and JLS 14.14.2 folds on nothing
            // less (§11.7).
            let minted = index.minted_names();
            // The copies this constructor made of its class's declaration
            // initializers now live on the fields, so they are dropped here.
            if let Some(retired) = retired {
                builder.retiring.clone_from(retired);
            }
            for statement in &links.statements {
                builder.retiring.insert(statement.clone());
            }
            builder.delegation_links = usize::from(links.delegation);
            let node = build_statement(builder, entry, &method.method_id, &index);
            builder.retiring.clear();
            builder.delegation_links = 0;
            hoist_escapes(builder, node);
            fold_array_seeds(builder, node);
            fold_enhanced_for(builder, node, &minted);
            drop_redundant_this(builder, node, &parameters);
            node
        })
    });
    // A constructor is the only member that can hold a delegation call, so this
    // is where an inserted `super()` has to be retired - and an enum constructor
    // retires its argument list along with it.
    if is_constructor {
        strip_inserted_super_call(builder, body, is_enum_constructor);
    }
    let payload = MethodPayload {
        name: method.name.clone(),
        method_id: method.method_id.clone(),
        return_type,
        parameters,
        thrown: method
            .thrown_types
            .iter()
            .map(|ty| build_type_ref(builder, ty))
            .collect(),
        formal_type_parameters: spelled_formal_type_parameters(builder, method.signature.as_ref()),
        modifiers: method.modifiers.clone(),
        body,
        is_varargs: method.is_varargs,
        annotations: Vec::new(),
    };
    builder.push(
        if is_constructor {
            AstNodeKind::Constructor(payload)
        } else {
            AstNodeKind::Method(payload)
        },
        status_from_node(method.status),
        AstProvenance {
            bytecode_offsets: Vec::new(),
            method_id: Some(method.method_id.clone()),
            expression_ids: Vec::new(),
            statement_ids: Vec::new(),
            source_refs: vec![AstSourceReference::ClassMember],
        },
    )
}

/// 方法体索引：statements/expressions/variables 按 id 建映射。
struct BodyIndex<'m> {
    /// The class the body belongs to, so a read can be checked against the members it
    /// declares: which names are the compiler's links, and which are still reachable
    /// once a link receiver drops (§5.4, JLS 6.5).
    class: &'m JavaClassSemantic,
    statements: BTreeMap<JavaStatementId, &'m JavaStatementSemantic>,
    expressions: BTreeMap<JavaExpressionId, &'m JavaExpressionSemantic>,
    /// M4-F's recovered variables, so a declaration can be spelled with the
    /// name and type the variable stage settled on rather than its identity.
    variables: BTreeMap<JavaVariableId, &'m JavaVariableSemantic>,
    /// Expression node -> the name of the local it was stored into.
    ///
    /// SSA has no variables: a read of a local *is* the value the store wrote, so
    /// one node stands for the expression and for every later read of it.
    /// Rendering the expression at each read prints `new StringBuilder(head)`
    /// where the source wrote `builder` - it reads wrong and runs the allocation
    /// again. A value the source named is therefore read by its name (§9.3,
    /// JRX-M4-007 §7).
    materialized: BTreeMap<JavaExpressionId, String>,
    /// Synthetic `lambda$*` methods indexed by name, so a dynamic call site
    /// can graft the recovered body inline as a lambda expression (§14.5).
    lambdas: BTreeMap<&'m str, &'m JavaMethodSemantic>,
}

fn body_index<'m>(model: &'m JavaSemanticModel, method_id: &JavaMethodId) -> BodyIndex<'m> {
    let mut statements = BTreeMap::new();
    let mut expressions = BTreeMap::new();
    let mut variables = BTreeMap::new();
    let mut lambdas: BTreeMap<&'m str, &'m JavaMethodSemantic> = BTreeMap::new();
    for method in &model.class.methods {
        // Index the target method AND synthetic lambda$ methods so a dynamic
        // call site can graft the recovered synthetic body inline (§14.5).
        let is_target = method.method_id == *method_id;
        let is_lambda_synthetic =
            method.is_synthetic && method.name.starts_with("lambda$") && method.body.is_some();
        if !is_target && !is_lambda_synthetic {
            continue;
        }
        let Some(body) = &method.body else {
            continue;
        };
        for statement in &body.statements {
            statements.insert(statement.statement_id.clone(), statement);
        }
        for expression in &body.expressions {
            expressions.insert(expression.expression_id.clone(), expression);
        }
        for variable in &body.variables {
            variables.insert(variable.variable_id.clone(), variable);
        }
        if is_lambda_synthetic {
            lambdas.insert(method.name.as_str(), method);
        }
    }
    let mut index = BodyIndex {
        class: &model.class,
        statements,
        expressions,
        variables,
        materialized: BTreeMap::new(),
        lambdas,
    };
    index.record_materialized_values();
    index
}

impl BodyIndex<'_> {
    /// Records which expression nodes the body gave a name to.
    fn record_materialized_values(&mut self) {
        self.record_declared_values();
        self.record_reassigned_values();
    }

    /// Records which expression nodes a declaration gave a name to.
    ///
    /// Only a single-declarator statement whose variable actually has a name is
    /// recorded: an unnamed synthetic slot has nothing to print, and re-rendering
    /// its expression is the honest fallback.
    fn record_declared_values(&mut self) {
        let statements: Vec<_> = self
            .statements
            .values()
            .filter(|statement| {
                matches!(
                    statement.statement_kind,
                    JavaStatementKind::VariableDeclaration
                ) && statement.declared.len() == 1
            })
            .cloned()
            .collect();
        for statement in statements {
            let Some(name) = statement
                .declared
                .first()
                .and_then(|var| self.variables.get(var))
                .and_then(|variable| variable.name.clone())
            else {
                continue;
            };
            let Some(value) = statement
                .expressions
                .first()
                .and_then(|id| declaration_value(self, id))
            else {
                continue;
            };
            // A node that already spells a name is not an alias waiting to be made;
            // the guard and its reason live on [`Self::record_alias`].
            self.record_alias(&value, name);
        }
    }

    /// Records what a write into an already-declared local stored.
    ///
    /// A declaration is not the only statement that gives a value a name. JLS 6.2
    /// keeps a local on one name for its whole scope, so `buffer = new
    /// ByteArrayOutputStream();` below the declaration puts that value in the slot
    /// every later read of `buffer` resolves to - and SSA hands those reads the very
    /// node the store wrote. Nothing named it, so each one printed the expression
    /// again: the Hmmp `chunkBuffer.put(key, assembly)` came out as a second
    /// allocation, registering an object the method no longer held, and its
    /// `it = next.iterator(); while (it.hasNext())` rebuilt the iterator on every
    /// test and again on every `next()` (§9.3, JRX-M4-007 §7).
    fn record_reassigned_values(&mut self) {
        let statements: Vec<_> = self
            .statements
            .values()
            .filter(|statement| statement.statement_kind == JavaStatementKind::Expression)
            .cloned()
            .collect();
        for statement in statements {
            // One anchored expression spelling a plain store into a named local.
            let Some((value, name)) = statement
                .expressions
                .first()
                .and_then(|id| self.named_store(id))
            else {
                continue;
            };
            // A declaration already owns the name this value answers to; a second
            // write has to reuse it rather than shadow it with its own spelling.
            if self.materialized.contains_key(&value) {
                continue;
            }
            self.record_alias(&value, name);
        }
    }

    /// The value an anchored expression stores, and the local name it goes under.
    ///
    /// Two places have to agree on what such a write is: the record of the names a
    /// body materializes, and the statement that spells the write out. Read
    /// separately, one of them renames the value while the other is still printing
    /// it, and the source's `buffer = new ByteArrayOutputStream();` comes back as
    /// the self-assignment `buffer = buffer;` (§9.3).
    ///
    /// `x += 1` is not such a write: it reads the old value, so its node is not
    /// what the later reads of `x` stand for. A field store names nothing the body
    /// can print, and the target's own name is what a read of that local prints,
    /// so the alias cannot introduce an identifier the body never declared.
    fn named_store(&self, id: &JavaExpressionId) -> Option<(JavaExpressionId, String)> {
        let expression = self.expressions.get(id)?;
        if !matches!(expression.expression_kind, JavaExpressionKind::Assignment) {
            return None;
        }
        let [target, value] = expression.operands.as_slice() else {
            return None;
        };
        let name = self
            .expressions
            .get(target)
            .and_then(|node| match &node.expression_kind {
                JavaExpressionKind::VariableReference { name, .. } => name.clone(),
                _ => None,
            })?;
        if name.is_empty() {
            return None;
        }
        Some((value.clone(), name))
    }

    /// Binds one expression node to a name, unless the node already spells one.
    ///
    /// The recording exists so a read does not re-emit the expression the source
    /// stored - a second `new StringBuilder(head)` where the method wrote
    /// `builder`. A node that already spells a name needs no alias: `SubscriptionKey
    /// that = o;` shares its initializer node with every read of `o`, because SSA
    /// keeps an unmodified local as one value, so recording `that` for it renamed
    /// those reads and an `equals` that starts with `this == o` printed `this ==
    /// that` - a variable its own declaration has not introduced yet (§9.3).
    fn record_alias(&mut self, value: &JavaExpressionId, name: String) {
        let already_named = self.expressions.get(value).is_some_and(|node| {
            matches!(
                node.expression_kind,
                JavaExpressionKind::VariableReference { .. } | JavaExpressionKind::ThisReference
            )
        });
        if already_named {
            return;
        }
        self.materialized.insert(value.clone(), name);
    }

    /// The names this body minted for slots no debug row named.
    ///
    /// `synthetic_local_name` only answers when the `LocalVariableTable` states
    /// nothing for the slot, so a name in here is one the author never wrote -
    /// which is the difference between the iterator loop JLS 14.14.2 compiles an
    /// enhanced `for` into and the one a programmer spells out (§11.7).
    fn minted_names(&self) -> BTreeSet<String> {
        self.variables
            .values()
            .filter(|variable| variable.name_is_synthetic)
            .filter_map(|variable| variable.name.clone())
            .collect()
    }
}

/// Whether the node already in the arena is a block holding no statement.
/// p3c uses it to spot an `if` whose arms collapsed to nothing, in which case
/// the shape is noise the source never had. An arm holding only other empty
/// blocks is the same noise one level down: the region stage wraps a block
/// around whatever it absorbs, so an absorbed test body leaves `{ { } }`
/// behind, and dropping only the outermost pair would still print a branch.
fn is_empty_block(builder: &Builder, id: AstNodeId) -> bool {
    let Some(node) = usize::try_from(id.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
    else {
        return false;
    };
    match &node.kind {
        AstNodeKind::EmptyStatement => true,
        AstNodeKind::Block(children) => {
            children.iter().all(|child| is_empty_block(builder, *child))
        }
        _ => false,
    }
}

/// Whether the node in the arena is one JLS 14.8 accepts as an expression
/// statement: a method invocation, an assignment or an increment. p3c drops an
/// `if` whose arms are empty; the guard is kept as a bare statement only when
/// that spelling is legal Java, otherwise the whole shape disappears.
fn is_statement_shaped(builder: &Builder, id: AstNodeId) -> bool {
    builder.nodes.get(id.0 as usize).is_some_and(|node| {
        matches!(
            &node.kind,
            AstNodeKind::MethodInvocation(_) | AstNodeKind::Assignment { .. }
        )
    })
}

/// A8：语句投影。
fn build_statement(
    builder: &mut Builder,
    id: &JavaStatementId,
    method_id: &JavaMethodId,
    index: &BodyIndex<'_>,
) -> AstNodeId {
    let Some(statement) = index.statements.get(id) else {
        return builder.unknown_stmt(format!("unresolved statement {id}"));
    };
    let status = status_from_node(statement.status);
    let provenance = AstProvenance::from_statement(statement, method_id);
    let kind = match &statement.statement_kind {
        JavaStatementKind::Block => {
            let keeping: Vec<&JavaStatementId> = if builder.retiring.is_empty() {
                statement.children.iter().collect()
            } else {
                statement
                    .children
                    .iter()
                    .filter(|child| !builder.retiring.contains(*child))
                    .collect()
            };
            let children = keeping
                .into_iter()
                .map(|child| build_statement(builder, child, method_id, index))
                .collect();
            AstNodeKind::Block(children)
        }
        JavaStatementKind::Expression => {
            let expr = statement
                .expressions
                .first()
                .map(|id| {
                    // A store into a named local writes the value the rest of the
                    // body reads by that name. This statement is where the
                    // expression itself belongs, so the alias stays off it (§9.3).
                    let stored = index.named_store(id).map(|(value, _)| value);
                    if let Some(stored) = stored {
                        builder.declaring = Some(stored);
                    }
                    let node = build_expression(builder, id, method_id, index);
                    builder.declaring = None;
                    node
                })
                .unwrap_or_else(|| builder.unknown_expr("empty expression statement"));
            AstNodeKind::ExpressionStatement(expr)
        }
        JavaStatementKind::VariableDeclaration => {
            // A single declared variable takes the statement's one initializer
            // expression; with several declarators the mapping is not recoverable
            // from the model, so none is invented (§9.3).
            //
            // The statement anchors on the write itself, which for a first store
            // is an assignment expression. A declaration already names that
            // variable, so the assignment is unwrapped to its value: leaving it
            // rendered `StringBuilder builder = builder = new StringBuilder(head)`.
            let initializer = if statement.declared.len() == 1 {
                statement
                    .expressions
                    .first()
                    .and_then(|id| declaration_value(index, id))
                    .map(|id| {
                        // The declaration is the one place this value is written
                        // out in full; the guard keeps it from naming itself.
                        builder.declaring = Some(id.clone());
                        let node = build_expression(builder, &id, method_id, index);
                        builder.declaring = None;
                        node
                    })
            } else {
                None
            };
            // The name and the type come from M4-F. Spelling a declarator with
            // its identity instead printed `var:Class.method:(...)V:s2@9 = ...`
            // into the source: not Java, and it hid the fact that the variable
            // stage had already settled both (§11.2, AC-021).
            let resolved = statement
                .declared
                .iter()
                .map(|var| index.variables.get(var).copied())
                .collect::<Vec<Option<&JavaVariableSemantic>>>();
            // A generic local's type was spelled from its `LocalVariableTypeTable`
            // signature; the qualified names that signature mentions are the import
            // evidence the rendered display dropped (§8.3).
            for variable in resolved.iter().flatten() {
                let facts = variable
                    .signature
                    .as_deref()
                    .map(super::model::SignatureFacts::parse);
                builder.needs_signature(facts.as_ref());
            }
            let declared_type = resolved
                .iter()
                .flatten()
                .next()
                .map(|variable| build_type_ref(builder, &variable.variable_type))
                .unwrap_or_else(|| {
                    builder.push(
                        AstNodeKind::UnknownType,
                        AstNodeStatus::Partial,
                        AstProvenance::synthetic(),
                    )
                });
            let declarators = resolved
                .iter()
                .map(|found| VariableDeclarator {
                    name: found
                        .and_then(|variable| variable.name.as_deref())
                        .unwrap_or(UNNAMED_LOCAL)
                        .to_string(),
                    initializer,
                })
                .collect();
            AstNodeKind::LocalVariableDeclaration(LocalVariablePayload {
                declared_type,
                declarators,
            })
        }
        JavaStatementKind::If { has_else } => {
            let condition = statement
                .expressions
                .first()
                .map(|id| build_expression(builder, id, method_id, index))
                .unwrap_or_else(|| builder.unknown_expr("if condition"));
            let then = statement
                .children
                .first()
                .map(|child| build_statement(builder, child, method_id, index))
                .unwrap_or_else(|| builder.unknown_stmt("empty then-branch"));
            let else_branch = if *has_else {
                statement
                    .children
                    .get(1)
                    .map(|child| build_statement(builder, child, method_id, index))
            } else {
                None
            };
            // p3c: when both arms collapsed to an empty block the source had no
            // `if` here at all - the region tree kept a branch the expression
            // stage short-circuited out. Drop the shape. Keep the guard's
            // evaluation only when the expression grammar accepts it as a
            // statement (a method call or a `new`); a bare `x == 16;` would be
            // an `illegal start of expression` for javac, so those get dropped
            // along with the surrounding shape.
            let both_arms_empty = is_empty_block(builder, then)
                && else_branch
                    .as_ref()
                    .is_none_or(|id| is_empty_block(builder, *id));
            if both_arms_empty {
                if is_statement_shaped(builder, condition) {
                    AstNodeKind::ExpressionStatement(condition)
                } else {
                    AstNodeKind::Block(Vec::new())
                }
            } else {
                AstNodeKind::If {
                    condition,
                    then,
                    else_branch,
                }
            }
        }
        JavaStatementKind::Return { carries_value } => AstNodeKind::Return {
            value: if *carries_value {
                Some(
                    statement
                        .expressions
                        .first()
                        .map(|id| {
                            let node = build_expression(builder, id, method_id, index);
                            if builder.return_is_boolean {
                                booleanize(builder, node);
                            }
                            node
                        })
                        .unwrap_or_else(|| builder.unknown_expr("return value")),
                )
            } else {
                None
            },
        },
        JavaStatementKind::Throw => AstNodeKind::Throw(
            statement
                .expressions
                .first()
                .map(|id| build_expression(builder, id, method_id, index))
                .unwrap_or_else(|| builder.unknown_expr("thrown value")),
        ),
        JavaStatementKind::Break => AstNodeKind::Break { label: None },
        JavaStatementKind::Continue => AstNodeKind::Continue { label: None },
        JavaStatementKind::While
        | JavaStatementKind::DoWhile
        | JavaStatementKind::For
        | JavaStatementKind::EnhancedFor => {
            let shape = match statement.statement_kind {
                JavaStatementKind::While => LoopShape::While,
                JavaStatementKind::DoWhile => LoopShape::DoWhile,
                JavaStatementKind::For => LoopShape::For,
                _ => LoopShape::EnhancedFor,
            };
            let body = statement
                .children
                .first()
                .map(|child| build_statement(builder, child, method_id, index))
                .unwrap_or_else(|| builder.unknown_stmt("loop body"));
            AstNodeKind::Loop(LoopPayload {
                shape,
                init: Vec::new(),
                condition: statement
                    .expressions
                    .first()
                    .map(|id| build_expression(builder, id, method_id, index)),
                update: Vec::new(),
                foreach_variable: None,
                foreach_iterable: None,
                body,
            })
        }
        JavaStatementKind::Switch { is_expression } => {
            let selector = statement
                .expressions
                .first()
                .map(|id| build_expression(builder, id, method_id, index))
                .unwrap_or_else(|| builder.unknown_expr("switch selector"));
            let cases = statement
                .children
                .iter()
                .map(|child| build_statement(builder, child, method_id, index))
                .collect();
            AstNodeKind::Switch {
                selector,
                cases,
                is_expression: *is_expression,
            }
        }
        JavaStatementKind::SwitchCase { keys, unknown } => {
            // The default arm has no label node (JLS 14.11); a key the jump
            // table names but no constant explains stays visible as such.
            let mut labels: Vec<AstNodeId> = keys
                .iter()
                .map(|key| {
                    let text = key.to_string();
                    builder.push(
                        AstNodeKind::Literal(LiteralPayload { text }),
                        AstNodeStatus::Complete,
                        AstProvenance::from_statement(statement, method_id),
                    )
                })
                .collect();
            for position in unknown {
                labels.push(builder.unknown_expr(format!("switch case {position}")));
            }
            let body = statement
                .children
                .first()
                .map(|child| build_statement(builder, child, method_id, index));
            let body = match body {
                Some(body) => match usize::try_from(body.0)
                    .ok()
                    .and_then(|at| builder.nodes.get(at))
                    .map(|slot| slot.kind.clone())
                {
                    Some(AstNodeKind::Block(children)) => children,
                    _ => vec![body],
                },
                None => Vec::new(),
            };
            AstNodeKind::SwitchCase {
                labels,
                body,
                falls_through: false,
            }
        }
        JavaStatementKind::Try => {
            let body = statement
                .children
                .first()
                .map(|child| build_statement(builder, child, method_id, index))
                .unwrap_or_else(|| builder.unknown_stmt("try body"));
            // 每一个后续 child 是一个 handler 块。handler 的第一条语句把
            // 异常值存进它的参数，而 Java 把这个声明写在 `catch` 头上而非体内：
            // 该语句因此变成 `(Type name)`，其余留在 body（JRX-M4-006 §9.2，
            // 名字由 M4-007 §7 定）。
            let mut catches = Vec::new();
            for child in statement.children.iter().skip(1) {
                let Some(handler) = index.statements.get(child) else {
                    continue;
                };
                if !matches!(handler.statement_kind, JavaStatementKind::Block) {
                    continue;
                }
                let statements = handler.children.clone();
                let Some(head) = statements.first().and_then(|id| index.statements.get(id)) else {
                    continue;
                };
                if !matches!(head.statement_kind, JavaStatementKind::VariableDeclaration) {
                    continue;
                }
                let Some(parameter) = head
                    .declared
                    .first()
                    .and_then(|var| index.variables.get(var))
                else {
                    continue;
                };
                let catch_type = build_type_ref(builder, &parameter.variable_type);
                let parameter_name = parameter.name.clone();
                let children = statements[1..]
                    .iter()
                    .map(|id| build_statement(builder, id, method_id, index))
                    .collect();
                let handler_body = builder.push(
                    AstNodeKind::Block(children),
                    status_from_node(handler.status),
                    AstProvenance::from_statement(handler, method_id),
                );
                let clause = builder.push(
                    AstNodeKind::Catch(CatchPayload {
                        catch_type,
                        parameter_name,
                        body: handler_body,
                    }),
                    status_from_node(handler.status),
                    AstProvenance::from_statement(handler, method_id),
                );
                catches.push(clause);
            }
            AstNodeKind::Try(TryPayload {
                resources: Vec::new(),
                body,
                catches,
                finally: None,
            })
        }
        JavaStatementKind::Synchronized => {
            let lock = statement
                .expressions
                .first()
                .map(|id| build_expression(builder, id, method_id, index))
                .unwrap_or_else(|| builder.unknown_expr("monitored lock"));
            let body = statement
                .children
                .first()
                .map(|child| build_statement(builder, child, method_id, index))
                .unwrap_or_else(|| builder.unknown_stmt("synchronized body"));
            AstNodeKind::Synchronized { lock, body }
        }
        JavaStatementKind::Labeled => {
            let statement_id = statement
                .children
                .first()
                .map(|child| build_statement(builder, child, method_id, index))
                .unwrap_or_else(|| builder.unknown_stmt("labeled statement"));
            AstNodeKind::Labeled {
                name: String::new(),
                statement: statement_id,
            }
        }
        JavaStatementKind::Assert => {
            let condition = statement
                .expressions
                .first()
                .map(|id| build_expression(builder, id, method_id, index))
                .unwrap_or_else(|| builder.unknown_expr("assert condition"));
            let detail = statement
                .expressions
                .get(1)
                .map(|id| build_expression(builder, id, method_id, index));
            AstNodeKind::Assert { condition, detail }
        }
        JavaStatementKind::Empty => AstNodeKind::EmptyStatement,
        JavaStatementKind::Unknown => AstNodeKind::UnknownStatement(
            // The statement stage records why nothing could be spelled (an
            // unlifted block, an operation with no expression node). Dropping
            // that reason made every placeholder read "unknown statement" and
            // sent the reader to the bytecode to find out what went wrong.
            statement
                .uncertainty
                .first()
                .map(|uncertainty| uncertainty.description.clone())
                .unwrap_or_else(|| "unknown statement".to_string()),
        ),
    };
    builder.push(kind, status, provenance)
}

/// Hoists a local declaration whose uses reach out of its nested block.
///
/// javac opens a `LocalVariableTable` range at a store inside one branch of an
/// if/else while a sibling branch writes the same slot
/// (`String content; if (chunked) { content = a(); } else { content = b(); }`),
/// and the statement stage anchors the declaration on that first store. The
/// projection renders the store where it happened, so the name escaped its
/// block and every later read was unresolvable. A declaration hidden under a
/// statement whose name is read anywhere outside that statement is therefore
/// rewritten: the bare `T name;` moves in front of the hiding statement and the
/// declaration site keeps a plain `name = value;` assignment. A declaration no
/// outer read reaches stays where the source had it, and one whose type never
/// settled cannot be spelled hoisted, so it stays too.
fn hoist_escapes(builder: &mut Builder, entry: AstNodeId) {
    let mut declarations: BTreeMap<AstNodeId, String> = BTreeMap::new();
    collect_hoist_candidates(builder, entry, &mut declarations);
    if declarations.is_empty() {
        return;
    }
    visit_scope(builder, entry, entry, &declarations);
}

/// Re-enters one statement with the hoist pass. A block decides the placement
/// of every declaration its direct children hide; any other statement only
/// carries the walk down into the blocks it nests, so an expression subtree -
/// a grafted lambda body included - is never rewritten here.
fn visit_scope(
    builder: &mut Builder,
    node: AstNodeId,
    root: AstNodeId,
    declarations: &BTreeMap<AstNodeId, String>,
) {
    let Some(at) = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
    else {
        return;
    };
    let kind = at.kind.clone();
    if matches!(kind, AstNodeKind::Block(_)) {
        hoist_in(builder, node, root, declarations);
        return;
    }
    for child in nested_scopes(builder, &kind) {
        visit_scope(builder, child, root, declarations);
    }
}

/// The statement bodies one node hides: a region's arms, a loop's body, a
/// try's blocks, a switch's cases and a bare block's own statements.
fn nested_scopes(builder: &Builder, kind: &AstNodeKind) -> Vec<AstNodeId> {
    match kind {
        AstNodeKind::If {
            then, else_branch, ..
        } => std::iter::once(*then)
            .chain(else_branch.iter().copied())
            .collect(),
        AstNodeKind::Loop(payload) => vec![payload.body],
        AstNodeKind::Try(payload) => {
            let mut out = vec![payload.body];
            for catch in &payload.catches {
                if let Some(slot) = usize::try_from(catch.0)
                    .ok()
                    .and_then(|at| builder.nodes.get(at))
                    && let AstNodeKind::Catch(payload) = &slot.kind
                {
                    out.push(payload.body);
                }
            }
            if let Some(finally) = payload.finally {
                out.push(finally);
            }
            out
        }
        AstNodeKind::Synchronized { body, .. }
        | AstNodeKind::Labeled {
            statement: body, ..
        } => {
            vec![*body]
        }
        AstNodeKind::Switch { cases, .. } => cases.clone(),
        AstNodeKind::SwitchCase { body, .. } => body.clone(),
        _ => Vec::new(),
    }
}

/// Places a bare declaration in front of each child statement whose hidden
/// declaration some outer read needs, and rewrites that declaration site into
/// a plain assignment. Decisions are taken after the whole level has been
/// read, so a rewrite here cannot confuse what the level still has to judge.
fn hoist_in(
    builder: &mut Builder,
    block: AstNodeId,
    root: AstNodeId,
    declarations: &BTreeMap<AstNodeId, String>,
) {
    let children = {
        let Some(at) = usize::try_from(block.0)
            .ok()
            .and_then(|at| builder.nodes.get(at))
        else {
            return;
        };
        match &at.kind {
            AstNodeKind::Block(children) => children.clone(),
            _ => return,
        }
    };
    let mut out: Vec<AstNodeId> = Vec::with_capacity(children.len());
    let mut seen: BTreeSet<AstNodeId> = BTreeSet::new();
    for child in &children {
        if !seen.insert(*child) {
            continue;
        }
        let bare_nodes = {
            let Some(node) = usize::try_from(child.0)
                .ok()
                .and_then(|at| builder.nodes.get(at))
            else {
                out.push(*child);
                continue;
            };
            let mut candidates = BTreeMap::new();
            for scope in nested_scopes(builder, &node.kind) {
                collect_declarations_under(builder, scope, declarations, &mut candidates);
            }
            let mut lifted: Vec<AstNodeId> = Vec::new();
            for (name, decl) in &candidates {
                if !is_declaration(builder, *decl) || !name_read_beyond(builder, root, *child, name)
                {
                    continue;
                }
                // The bare declaration is cut out of the node first: the rewrite
                // below turns that node into an assignment, and the hoisted
                // spelling has to come from what it still is here. A name whose
                // type never settled has nothing legal to print, so the
                // declaration is left exactly where the source had it.
                let Some(hoisted) = bare_declaration(builder, *decl, name) else {
                    continue;
                };
                convert_to_assignment(builder, *decl, name);
                lifted.push(hoisted);
            }
            lifted
        };
        out.extend(bare_nodes);
        out.push(*child);
    }
    if out != children {
        replace_kind(builder, block, AstNodeKind::Block(out));
    }
    // Descend after this level is settled, so an inner use-check reads the
    // declarations this level already rewrote into assignments.
    for child in &children {
        visit_scope(builder, *child, root, declarations);
    }
}

/// Whether the arena slot still holds a local declaration (an earlier
/// decision may already have rewritten it into an assignment).
fn is_declaration(builder: &Builder, node: AstNodeId) -> bool {
    matches!(
        usize::try_from(node.0)
            .ok()
            .and_then(|at| builder.nodes.get(at))
            .map(|slot| &slot.kind),
        Some(AstNodeKind::LocalVariableDeclaration(_))
    )
}

/// Adds every declared name under `root` that still sits on an in-place
/// declaration, first spelling of a repeated name winning.
fn collect_declarations_under(
    builder: &Builder,
    root: AstNodeId,
    declarations: &BTreeMap<AstNodeId, String>,
    out: &mut BTreeMap<String, AstNodeId>,
) {
    let Some(at) = usize::try_from(root.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
    else {
        return;
    };
    if let Some(name) = declarations.get(&root)
        && !out.contains_key(name)
    {
        out.insert(name.clone(), root);
    }
    for child in referenced_children(&at.kind) {
        collect_declarations_under(builder, child, declarations, out);
    }
}

/// Walks the statement tree below `node`, recording the declarations that sit
/// in a nested block and so may need to be lifted out of it.
fn collect_hoist_candidates(
    builder: &Builder,
    node: AstNodeId,
    declarations: &mut BTreeMap<AstNodeId, String>,
) {
    let Some(at) = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
    else {
        return;
    };
    match &at.kind {
        AstNodeKind::Block(children) | AstNodeKind::SwitchCase { body: children, .. } => {
            for child in children {
                collect_hoist_candidates(builder, *child, declarations);
            }
        }
        AstNodeKind::LocalVariableDeclaration(local) => {
            for declarator in &local.declarators {
                if declarator.name != UNNAMED_LOCAL {
                    declarations.insert(node, declarator.name.clone());
                }
            }
        }
        AstNodeKind::If {
            then, else_branch, ..
        } => {
            collect_hoist_candidates(builder, *then, declarations);
            if let Some(other) = else_branch {
                collect_hoist_candidates(builder, *other, declarations);
            }
        }
        AstNodeKind::Loop(loop_) => {
            collect_hoist_candidates(builder, loop_.body, declarations);
        }
        AstNodeKind::Try(try_) => {
            collect_hoist_candidates(builder, try_.body, declarations);
            for catch in &try_.catches {
                if let Some(at) = usize::try_from(catch.0)
                    .ok()
                    .and_then(|at| builder.nodes.get(at))
                    && let AstNodeKind::Catch(payload) = &at.kind
                {
                    collect_hoist_candidates(builder, payload.body, declarations);
                }
            }
            if let Some(finally) = try_.finally {
                collect_hoist_candidates(builder, finally, declarations);
            }
        }
        AstNodeKind::Synchronized { body, .. } => {
            collect_hoist_candidates(builder, *body, declarations);
        }
        AstNodeKind::Labeled { statement, .. } => {
            collect_hoist_candidates(builder, *statement, declarations);
        }
        AstNodeKind::Switch { cases, .. } => {
            for case in cases {
                collect_hoist_candidates(builder, *case, declarations);
            }
        }
        _ => {}
    }
}

/// Whether `name` is read anywhere in `root` except under `exclude`. A use that
/// stays inside the statement hiding the declaration is already in scope; only
/// one the statement cannot reach makes the declaration escape its block.
fn name_read_beyond(builder: &Builder, root: AstNodeId, exclude: AstNodeId, name: &str) -> bool {
    let mut stack = vec![root];
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if id == exclude || !seen.insert(id.0) {
            continue;
        }
        let Some(at) = usize::try_from(id.0)
            .ok()
            .and_then(|at| builder.nodes.get(at))
        else {
            continue;
        };
        if let AstNodeKind::Name(payload) = &at.kind
            && payload.name == name
        {
            return true;
        }
        stack.extend(referenced_children(&at.kind));
    }
    false
}

/// Splices a hoisted declaration's bare `T name;` node out of the original,
/// unnamed or unsettled types excluded (nothing legal to print exists then).
fn bare_declaration(builder: &mut Builder, node: AstNodeId, name: &str) -> Option<AstNodeId> {
    let at = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))?;
    let AstNodeKind::LocalVariableDeclaration(local) = &at.kind else {
        return None;
    };
    let status = at.header.status;
    if matches!(
        builder
            .nodes
            .get(usize::try_from(local.declared_type.0).ok()?)
            .map(|slot| &slot.kind),
        Some(AstNodeKind::UnknownType) | None
    ) {
        return None;
    }
    let declared_type = local.declared_type;
    Some(builder.push(
        AstNodeKind::LocalVariableDeclaration(LocalVariablePayload {
            declared_type,
            declarators: vec![VariableDeclarator {
                name: name.to_string(),
                initializer: None,
            }],
        }),
        status,
        AstProvenance::synthetic(),
    ))
}

/// Rewrites a hoisted declaration node into a plain `name = value;` statement.
fn convert_to_assignment(builder: &mut Builder, node: AstNodeId, name: &str) {
    let Some(at) = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
    else {
        return;
    };
    let AstNodeKind::LocalVariableDeclaration(local) = &at.kind else {
        return;
    };
    let Some(first) = local
        .declarators
        .iter()
        .find(|d| d.name == name && d.initializer.is_some())
    else {
        return;
    };
    let Some(value) = first.initializer else {
        return;
    };
    let status = at.header.status;
    let target = builder.push(
        AstNodeKind::Name(NamePayload {
            name: name.to_string(),
            symbol: None,
        }),
        status,
        AstProvenance::synthetic(),
    );
    let assign = builder.push(
        AstNodeKind::Assignment {
            target,
            operator: "=".to_string(),
            value,
        },
        status,
        AstProvenance::synthetic(),
    );
    replace_kind(builder, node, AstNodeKind::ExpressionStatement(assign));
}

/// Swaps the kind of an arena slot, keeping its identity.
fn replace_kind(builder: &mut Builder, node: AstNodeId, kind: AstNodeKind) {
    if let Some(at) = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get_mut(at))
    {
        at.kind = kind;
    }
}

/// A declaration that opens an array the source filled with a literal.
struct Seed {
    /// The local the creation is stored into.
    name: String,
    /// The constant length the creation states.
    size: usize,
    /// The creation node, whose element type the folded literal reuses.
    creation: AstNodeId,
    /// The declared type, carried over untouched.
    declared_type: AstNodeId,
}

/// Reads javac's array-initializer desugaring back into the element list the
/// source wrote.
///
/// `new Object[] {metadata, copied}` compiles to an allocation, one
/// `dup`/`iconst_k`/`aastore` triple per element, and only then the `astore` that
/// binds the reference (JVMS 6.5, JLS 10.6). A scope opens at the store (§9 of
/// JRX-M4-004), so the walk published
///
/// ```java
/// replay[0] = metadata;
/// replay[1] = copied;
/// Object[] replay = new Object[2];
/// ```
///
/// where the two writes name an array no statement has declared yet - a
/// `cannot find symbol` rather than a fidelity loss. The triples are the
/// initializer, so they move into the creation and the statements go away.
///
/// Only that spelling folds: a one-dimension creation of a constant size, a
/// contiguous run of `name[k] = v;` stores sitting directly above the declaration
/// and covering every index `0..size` in order, and the name mentioned nowhere
/// above the run. A compound assignment, a computed index, a value that reads the
/// array itself, or a creation bigger than its seeds leaves the level alone.
///
/// The array the source never named goes through the same fold one level later,
/// where the statement reading it takes the declaration's place.
fn fold_array_seeds(builder: &mut Builder, node: AstNodeId) {
    let mut visited: BTreeSet<AstNodeId> = BTreeSet::new();
    fold_scope(builder, node, &mut visited);
}

/// Folds one statement level, then everything it nests.
fn fold_scope(builder: &mut Builder, node: AstNodeId, visited: &mut BTreeSet<AstNodeId>) {
    if !visited.insert(node) {
        return;
    }
    let members = level_members(builder, node);
    let mut current = members.clone();
    // Retiring an `else` comes first: the arm it splices into this level is not
    // walked as a level of its own again, so the folds below have to see it here.
    if let Some(children) = current.clone() {
        let flattened = flatten_else_level(builder, &children);
        if flattened != children {
            rewrite_level(builder, node, &flattened);
            current = Some(flattened);
        }
    }
    if let Some(children) = current.clone() {
        let folded = fold_level(builder, &children);
        if folded != children {
            rewrite_level(builder, node, &folded);
            current = Some(folded);
        }
    }
    if let Some(children) = current.clone() {
        let folded = fold_anonymous_level(builder, &children);
        if folded != children {
            rewrite_level(builder, node, &folded);
            current = Some(folded);
        }
    }
    // Retiring an `else` has to come first because it scatters a block this level
    // would otherwise lose, and every fold below reads the level as the statements
    // the source wrote.
    for child in current.unwrap_or_default() {
        fold_scope(builder, child, visited);
    }
    // A loop body, an `if` arm or a switch case is not a member of the level it
    // belongs to, so the nesting has to be walked on its own.
    let scopes = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
        .map(|slot| nested_scopes(builder, &slot.kind))
        .unwrap_or_default();
    for scope in scopes {
        fold_scope(builder, scope, visited);
    }
    // A lambda body is a level of its own, and javac seeds an array literal inside
    // it the same way it does anywhere else. The body hangs off an expression - a
    // statement's child, not a member of the level - so the walk above cannot see
    // it. `nested_scopes` is left alone: the declaration hoist shares that list,
    // and a hoist may not carry a declaration across a boundary the enclosing
    // method's run order does not control.
    for body in lambda_bodies(builder, node) {
        fold_scope(builder, body, visited);
    }
}

/// Retires the loops javac wrote for an enhanced `for`, deepest level first.
///
/// JLS 14.14.2 compiles `for (byte[] row : tables)` into an iteration the author
/// never spelled, and the recovery's region stage publishes what the bytecode
/// carries: `#arr = tables; #len = #arr.length; #i = 0; while (#i < #len) { byte[]
/// row = #arr[#i]; ... #i++; }`. Four statements pin the reading - a copy of the
/// array, a length read off that copy, a counter at zero, and a `while` testing it
/// against the length - and the loop retires all four once its body is known to
/// open on the element and close on the step.
///
/// The same section spells the loop over an `Iterable` in two statements instead
/// of four - `#it = coll.iterator(); while (#it.hasNext()) { T value = #it.next();
/// ... }` - and this pass retires those as well, on evidence the shape alone
/// cannot carry (§11.7).
///
/// This is a pass of its own rather than a stage of `fold_scope` because the loop
/// it reads is not finished until the level *below* it has been folded: javac
/// reaches its counter with an `iinc` sitting on the branch that falls through,
/// so the step lands in an `else` the source never wrote, and it is that arm's
/// retirement which puts it last in the body. Walking top-down looked at a body
/// still holding an `if` instead.
fn fold_enhanced_for(builder: &mut Builder, node: AstNodeId, minted: &BTreeSet<String>) {
    let mut visited: BTreeSet<AstNodeId> = BTreeSet::new();
    fold_enhanced_for_scope(builder, node, &mut visited, minted);
}

/// Folds everything one node nests, then the level it states.
fn fold_enhanced_for_scope(
    builder: &mut Builder,
    node: AstNodeId,
    visited: &mut BTreeSet<AstNodeId>,
    minted: &BTreeSet<String>,
) {
    if !visited.insert(node) {
        return;
    }
    let members = level_members(builder, node).unwrap_or_default();
    for child in members {
        fold_enhanced_for_scope(builder, child, visited, minted);
    }
    let scopes = node_slot(builder, node)
        .map(|slot| nested_scopes(builder, &slot.kind))
        .unwrap_or_default();
    for scope in scopes {
        fold_enhanced_for_scope(builder, scope, visited, minted);
    }
    for body in lambda_bodies(builder, node) {
        fold_enhanced_for_scope(builder, body, visited, minted);
    }
    // Read the level again: folding what it nests can retire a statement of its own.
    let Some(children) = level_members(builder, node) else {
        return;
    };
    let folded = fold_enhanced_for_level(builder, &children, minted);
    if folded != children {
        rewrite_level(builder, node, &folded);
    }
}

/// One enhanced `for`, in the statements the compiler wrote for it.
struct EnhancedForRun {
    /// Where the seed starts in the level.
    seed: usize,
    /// How many statements the seed holds: three for the array form, one for the
    /// iterator form. The loop head follows them.
    span: usize,
    /// The `while` the loop head becomes.
    head: AstNodeId,
    /// The temporaries the source never named: the array, its length and the
    /// counter, or the iterator on its own.
    temps: Vec<String>,
    /// What the source iterated over, which the seed copied out.
    iterable: AstNodeId,
    /// The element declaration lifted into the loop header.
    element: AstNodeId,
    /// The loop body, which loses that declaration and the step.
    body: AstNodeId,
    /// Its statements, in order.
    rest: Vec<AstNodeId>,
}

/// Folds the loops sitting in one statement level.
///
/// Nothing else may still be holding one of the temporaries, and each of
/// them is a declaration or a plain store, because javac hands one slot to
/// consecutive loops: the second loop overwrites the first array, whose own
/// declaration this fold has already retired.
///
/// The iterator form has to clear a bar the array form does not. Its two
/// statements are exactly what an author writes on reaching for the traversal by
/// hand, and JRX-M4-005 §11.7 forbids simplifying an arbitrary iterator loop:
/// `while (it.hasNext()) { String value = it.next(); total += value.length(); }
/// has to come back as the loop that was spelled. The shape cannot separate the
/// two readings, so the name does - an iterator this recovery minted answers to
/// no `LocalVariableTable` row, and a row is the only record the class keeps of
/// a local the source declared. The element then has to arrive with no cast,
/// because an `Iterator` does carry its element type: `T value = #it.next()`
/// compiles under the declared `T`, while a cast left standing proves the view
/// could not be typed and the enhanced `for` could not have been written.
fn fold_enhanced_for_level(
    builder: &mut Builder,
    children: &[AstNodeId],
    minted: &BTreeSet<String>,
) -> Vec<AstNodeId> {
    // One level can hold two loops over the same slots - javac hands them to the
    // second once the first dies - and each of them then names one in a seed the
    // other retires. So the runs are collected first and judged together: a
    // mention inside a statement this fold is about to retire is no reason to
    // stop, while one surviving outside of it is.
    let mut runs: Vec<EnhancedForRun> = Vec::new();
    let mut index = 0usize;
    while index + 1 < children.len() {
        let run = array_loop_run(builder, children, index)
            .or_else(|| iterator_loop_run(builder, children, index, minted));
        match run {
            Some(run) => {
                // A seed feeds one loop, and the next run starts after its span
                // and the head the seed drives.
                let step = run.span + 1;
                runs.push(run);
                index += step;
            }
            None => index += 1,
        }
    }
    let retired: BTreeSet<AstNodeId> = runs
        .iter()
        .flat_map(|run| (0..=run.span).map(|offset| children[run.seed + offset]))
        .collect();
    let survivors: Vec<AstNodeId> = children
        .iter()
        .filter(|child| !retired.contains(child))
        .copied()
        .collect();
    let mut applied: BTreeSet<usize> = BTreeSet::new();
    for run in &runs {
        // The loop body is not a member of this level, so what survives inside it
        // has to be walked alongside what survives outside.
        let left: Vec<AstNodeId> = survivors.iter().chain(run.rest.iter()).copied().collect();
        let free = run
            .temps
            .iter()
            .all(|temp| !left.iter().any(|node| mentions(builder, *node, temp)));
        if free {
            applied.insert(run.seed);
        }
    }
    // A run is retired by dropping its three seeds and rewriting the loop head in
    // place, so the level keeps the statements it was handed between the seeds.
    let applied_runs: Vec<&EnhancedForRun> = runs
        .iter()
        .filter(|run| applied.contains(&run.seed))
        .collect();
    let folded: BTreeMap<AstNodeId, &EnhancedForRun> = applied_runs
        .iter()
        .map(|run| (children[run.seed + run.span], *run))
        .collect();
    let seeds: BTreeSet<AstNodeId> = applied_runs
        .iter()
        .flat_map(|run| (0..run.span).map(|offset| children[run.seed + offset]))
        .collect();
    let mut out: Vec<AstNodeId> = Vec::with_capacity(children.len());
    for child in children {
        if seeds.contains(child) {
            continue;
        }
        if let Some(run) = folded.get(child) {
            rewrite_level(builder, run.body, &run.rest);
            replace_kind(
                builder,
                run.head,
                AstNodeKind::Loop(LoopPayload {
                    shape: LoopShape::EnhancedFor,
                    init: Vec::new(),
                    condition: None,
                    update: Vec::new(),
                    foreach_variable: Some(run.element),
                    foreach_iterable: Some(run.iterable),
                    body: run.body,
                }),
            );
        }
        out.push(*child);
    }
    out
}

/// The array loop one level states at `seed`: three temporaries, then the `while`.
fn array_loop_run(
    builder: &Builder,
    children: &[AstNodeId],
    seed: usize,
) -> Option<EnhancedForRun> {
    // The copy of the array, its length read off that copy, and a counter at zero,
    // in the order the bytecode runs them.
    let (array, iterable) = temp_write(builder, *children.get(seed)?)?;
    // A temporary holding a value the source already named is transparent: every
    // read of it comes back under that name, so the length is written
    // `chunks.length` as readily as `#arr.length`. Both spell the loop's array.
    let mut names = vec![array.clone()];
    if let Some(spelled) = name_text(builder, iterable) {
        names.push(spelled);
    }
    let (length, sized) = temp_write(builder, *children.get(seed + 1)?)?;
    if !length_of(builder, sized, &names) {
        return None;
    }
    let (counter, start) = temp_write(builder, *children.get(seed + 2)?)?;
    if literal_index(builder, start)? != 0 {
        return None;
    }
    let head = *children.get(seed + 3)?;
    let (element, body, rest) = array_loop(builder, head, &names, &length, &counter)?;
    Some(EnhancedForRun {
        seed,
        span: 3,
        head,
        temps: vec![array, length, counter],
        iterable,
        element,
        body,
        rest,
    })
}

/// The iterator loop one level states at `seed`: one temporary, then the `while`.
///
/// The name carries the decision (§11.7). Two statements over an iterator this
/// recovery minted are the compiler's own text; the same two statements under a
/// name the `LocalVariableTable` states are a traversal the author spelled out.
fn iterator_loop_run(
    builder: &Builder,
    children: &[AstNodeId],
    seed: usize,
    minted: &BTreeSet<String>,
) -> Option<EnhancedForRun> {
    // Either the declaration opening the lifetime or the plain store that reuses
    // the freed slot - `twice` walks two collections on one iterator.
    let (iterator, call) = temp_write(builder, *children.get(seed)?)?;
    if !minted.contains(&iterator) {
        return None;
    }
    // `#it = coll.iterator()`: the receiver is the expression the source put
    // after the colon, and only the bare `iterator()` JLS 14.14.2 calls counts.
    let iterable = bare_receiver(builder, call, "iterator")?;
    let head = *children.get(seed + 1)?;
    let (element, body, rest) = iterator_loop(builder, head, &iterator)?;
    Some(EnhancedForRun {
        seed,
        span: 1,
        head,
        temps: vec![iterator],
        iterable,
        element,
        body,
        rest,
    })
}

/// The receiver of a call answering to `method`, when the node is exactly one.
///
/// The compiler's `iterator()`, `hasNext()` and `next()` take no argument and
/// carry no type qualifier; a call that does is the author reaching for some
/// other method, which this fold knows nothing about.
fn bare_receiver(builder: &Builder, node: AstNodeId, method: &str) -> Option<AstNodeId> {
    let AstNodeKind::MethodInvocation(call) = &node_slot(builder, node)?.kind else {
        return None;
    };
    if call.name != method || !call.arguments.is_empty() || call.qualifier.is_some() {
        return None;
    }
    call.receiver
}

/// The loop an iterator drives: the element it binds and what is left of the body
/// once that element moves into the loop header. The iterator form has no step to
/// lift out, since advancing the iterator *is* reading the element.
fn iterator_loop(
    builder: &Builder,
    node: AstNodeId,
    iterator: &str,
) -> Option<(AstNodeId, AstNodeId, Vec<AstNodeId>)> {
    let AstNodeKind::Loop(payload) = &node_slot(builder, node)?.kind else {
        return None;
    };
    if !matches!(payload.shape, LoopShape::While) {
        return None;
    }
    // The test is `#it.hasNext()` and nothing beside it: `while (it.hasNext() &&
    // ready)` was written, not compiled.
    let names = [iterator.to_string()];
    match bare_receiver(builder, payload.condition?, "hasNext") {
        Some(receiver) if reads_any(builder, receiver, &names) => {}
        _ => return None,
    }
    let AstNodeKind::Block(statements) = &node_slot(builder, payload.body)?.kind else {
        return None;
    };
    let [element, rest @ ..] = statements.as_slice() else {
        return None;
    };
    if !element_binds_next(builder, *element, iterator) {
        return None;
    }
    Some((*element, payload.body, rest.to_vec()))
}

/// Whether one statement is the `T value = #it.next();` the compiler binds.
fn element_binds_next(builder: &Builder, node: AstNodeId, iterator: &str) -> bool {
    let Some(AstNodeKind::LocalVariableDeclaration(local)) =
        node_slot(builder, node).map(|slot| &slot.kind)
    else {
        return false;
    };
    let [declarator] = local.declarators.as_slice() else {
        return false;
    };
    if declarator.name.is_empty() {
        return false;
    }
    let Some(initializer) = declarator.initializer else {
        return false;
    };
    match bare_receiver(builder, initializer, "next") {
        Some(receiver) => reads_any(builder, receiver, &[iterator.to_string()]),
        None => false,
    }
}

/// The single name one statement writes, and the value it writes into it.
///
/// A javac temporary is a declaration in the lifetime that opens it and a plain
/// store in the next one to reach the freed slot, so both spellings count. A
/// statement declaring two names at once writes neither of them on its own.
fn temp_write(builder: &Builder, node: AstNodeId) -> Option<(String, AstNodeId)> {
    match &node_slot(builder, node)?.kind {
        AstNodeKind::LocalVariableDeclaration(local) => {
            let [declarator] = local.declarators.as_slice() else {
                return None;
            };
            if declarator.name.is_empty() {
                return None;
            }
            Some((declarator.name.clone(), declarator.initializer?))
        }
        AstNodeKind::ExpressionStatement(inner) => {
            let AstNodeKind::Assignment {
                target,
                operator,
                value,
            } = &node_slot(builder, *inner)?.kind
            else {
                return None;
            };
            if operator != "=" {
                return None;
            }
            Some((name_text(builder, *target)?, *value))
        }
        _ => None,
    }
}

/// Whether one node is a `length` read off a name this loop's array answers to.
/// `arraylength` has no name in the constant pool, so the recovery publishes it
/// as a field selection (JVMS 6.5).
fn length_of(builder: &Builder, node: AstNodeId, names: &[String]) -> bool {
    let Some(AstNodeKind::FieldAccess {
        receiver,
        name,
        is_super,
    }) = node_slot(builder, node).map(|slot| &slot.kind)
    else {
        return false;
    };
    !is_super && name == "length" && receiver.is_some_and(|node| reads_any(builder, node, names))
}

/// Whether one node is a bare name this loop's array answers to.
fn reads_any(builder: &Builder, node: AstNodeId, names: &[String]) -> bool {
    name_text(builder, node).is_some_and(|spelled| names.contains(&spelled))
}

/// The loop the temporaries drive: the element it binds, its body, and what is
/// left of that body once the element and the step move into the loop header.
fn array_loop(
    builder: &Builder,
    node: AstNodeId,
    names: &[String],
    length: &str,
    counter: &str,
) -> Option<(AstNodeId, AstNodeId, Vec<AstNodeId>)> {
    let AstNodeKind::Loop(payload) = &node_slot(builder, node)?.kind else {
        return None;
    };
    if !matches!(payload.shape, LoopShape::While) {
        return None;
    }
    // The test is the counter against the length, never the other way around.
    let AstNodeKind::Binary {
        left,
        operator,
        right,
    } = &node_slot(builder, payload.condition?)?.kind
    else {
        return None;
    };
    if operator != "<"
        || name_text(builder, *left)? != counter
        || name_text(builder, *right)? != length
    {
        return None;
    }
    let AstNodeKind::Block(statements) = &node_slot(builder, payload.body)?.kind else {
        return None;
    };
    if statements.len() < 2 {
        return None;
    }
    let element = statements[0];
    // The body opens on the element read off the array at the counter ...
    if !element_reads_at(builder, element, names, counter) {
        return None;
    }
    // ... and closes on the step the source never wrote.
    if !steps(builder, *statements.last()?, counter) {
        return None;
    }
    Some((
        element,
        payload.body,
        statements[1..statements.len() - 1].to_vec(),
    ))
}

/// Whether one statement is the `T value = arr[i];` the compiler binds.
fn element_reads_at(builder: &Builder, node: AstNodeId, names: &[String], counter: &str) -> bool {
    let Some(AstNodeKind::LocalVariableDeclaration(local)) =
        node_slot(builder, node).map(|slot| &slot.kind)
    else {
        return false;
    };
    let [declarator] = local.declarators.as_slice() else {
        return false;
    };
    if declarator.name.is_empty() {
        return false;
    }
    let Some(initializer) = declarator.initializer else {
        return false;
    };
    let Some(AstNodeKind::ArrayAccess { array: base, index }) =
        node_slot(builder, initializer).map(|slot| &slot.kind)
    else {
        return false;
    };
    reads_any(builder, *base, names)
        && name_text(builder, *index).is_some_and(|spelled| spelled == counter)
}

/// Whether one statement moves the counter on by one.
fn steps(builder: &Builder, node: AstNodeId, counter: &str) -> bool {
    let Some(AstNodeKind::ExpressionStatement(expression)) =
        node_slot(builder, node).map(|slot| &slot.kind)
    else {
        return false;
    };
    let Some(at) = node_slot(builder, *expression) else {
        return false;
    };
    let names = |id: AstNodeId| name_text(builder, id).is_some_and(|spelled| spelled == counter);
    match &at.kind {
        AstNodeKind::Unary {
            operator, operand, ..
        } => operator == "++" && names(*operand),
        AstNodeKind::Assignment {
            target,
            operator,
            value,
        } => operator == "+=" && names(*target) && literal_index(builder, *value) == Some(1),
        _ => false,
    }
}

/// The bare name a node spells, when it is one.
fn name_text(builder: &Builder, node: AstNodeId) -> Option<String> {
    let AstNodeKind::Name(payload) = &node_slot(builder, node)?.kind else {
        return None;
    };
    Some(payload.name.clone())
}

/// The bodies of the lambdas written under one node, however deeply nested.
fn lambda_bodies(builder: &Builder, root: AstNodeId) -> Vec<AstNodeId> {
    let mut out: Vec<AstNodeId> = Vec::new();
    let mut stack = node_slot(builder, root)
        .map(|slot| referenced_children(&slot.kind))
        .unwrap_or_default();
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id.0) {
            continue;
        }
        let Some(at) = node_slot(builder, id) else {
            continue;
        };
        if let AstNodeKind::Lambda { body, .. } = &at.kind {
            out.push(*body);
        }
        stack.extend(referenced_children(&at.kind));
    }
    out
}

/// The direct statements of one foldable level.
fn level_members(builder: &Builder, node: AstNodeId) -> Option<Vec<AstNodeId>> {
    let at = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))?;
    match &at.kind {
        AstNodeKind::Block(children) => Some(children.clone()),
        AstNodeKind::SwitchCase { body, .. } => Some(body.clone()),
        _ => None,
    }
}

/// Writes a folded level back, keeping whichever statement list it came from.
fn rewrite_level(builder: &mut Builder, node: AstNodeId, children: &[AstNodeId]) {
    let kind = usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
        .and_then(|slot| match &slot.kind {
            AstNodeKind::Block(_) => Some(AstNodeKind::Block(children.to_vec())),
            AstNodeKind::SwitchCase {
                labels,
                falls_through,
                ..
            } => Some(AstNodeKind::SwitchCase {
                labels: labels.clone(),
                body: children.to_vec(),
                falls_through: *falls_through,
            }),
            _ => None,
        });
    if let Some(kind) = kind {
        replace_kind(builder, node, kind);
    }
}

/// Splices every `else` arm the preceding test can never fall through to.
///
/// `if (tenant != null) { return tenant; } else { return dataId; }` and
/// `if (tenant != null) { return tenant; } return dataId;` compile to the same two
/// branch targets: an arm that always leaves ends the run, so the else is reached
/// only when the test failed and is nothing but the statement after it (JLS 14.21
/// calls the fall-through unreachable). The region structurer reads the bytecode
/// and cannot tell which of the two the author wrote, so it publishes the one the
/// control flow shows. Guard clauses are what real code says, and the Hmmp corpus
/// carried 42 `} else` against the 15 its source wrote.
///
/// A splice moves the arm's declarations up into this block, so the run stops the
/// moment one would meet a name the level already states: redeclaring a local is a
/// compile error (JLS 6.4), while an `else` the source never wrote never is.
fn flatten_else_level(builder: &mut Builder, children: &[AstNodeId]) -> Vec<AstNodeId> {
    let mut level: Vec<AstNodeId> = children.to_vec();
    // Every round that changes the list retires at least one `else`, so no level
    // can be rewritten forever.
    loop {
        let next = splice_level(builder, &level);
        if next == level {
            return level;
        }
        level = next;
    }
}

/// One left-to-right pass over a level, splicing whatever it directly holds.
fn splice_level(builder: &mut Builder, children: &[AstNodeId]) -> Vec<AstNodeId> {
    let declared: BTreeSet<String> = children
        .iter()
        .flat_map(|child| level_declarations(builder, *child))
        .collect();
    let mut out: Vec<AstNodeId> = Vec::with_capacity(children.len());
    for child in children {
        let Some((arm, moved)) = spliced_else(builder, *child, &declared) else {
            out.push(*child);
            continue;
        };
        replace_kind(builder, *child, arm);
        out.push(*child);
        out.extend(moved);
    }
    out
}

/// The test with its else retired, and the statements that take its place.
fn spliced_else(
    builder: &Builder,
    node: AstNodeId,
    declared: &BTreeSet<String>,
) -> Option<(AstNodeKind, Vec<AstNodeId>)> {
    let AstNodeKind::If {
        condition,
        then,
        else_branch: Some(branch),
    } = &node_slot(builder, node)?.kind
    else {
        return None;
    };
    if !always_leaves(builder, *then) {
        return None;
    }
    let moved: Vec<AstNodeId> = match &node_slot(builder, *branch)?.kind {
        AstNodeKind::Block(children) => children.clone(),
        _ => vec![*branch],
    };
    if moved
        .iter()
        .flat_map(|statement| level_declarations(builder, *statement))
        .any(|name| declared.contains(&name))
    {
        return None;
    }
    Some((
        AstNodeKind::If {
            condition: *condition,
            then: *then,
            else_branch: None,
        },
        moved,
    ))
}

/// The names one statement opens for the rest of the block it sits in.
fn level_declarations(builder: &Builder, node: AstNodeId) -> Vec<String> {
    let Some(AstNodeKind::LocalVariableDeclaration(local)) =
        node_slot(builder, node).map(|slot| &slot.kind)
    else {
        return Vec::new();
    };
    local
        .declarators
        .iter()
        .map(|declarator| declarator.name.clone())
        .collect()
}

/// Whether control can still reach the statement after `node` in its own block.
fn always_leaves(builder: &Builder, node: AstNodeId) -> bool {
    let Some(kind) = node_slot(builder, node).map(|slot| slot.kind.clone()) else {
        return false;
    };
    if ends_the_run(&kind) {
        return true;
    }
    // Only the tail of a block decides it: whatever ran before could already have
    // left, and an empty block plainly falls through.
    let AstNodeKind::Block(children) = &kind else {
        return false;
    };
    children
        .last()
        .is_some_and(|tail| node_slot(builder, *tail).is_some_and(|slot| ends_the_run(&slot.kind)))
}

/// The statements that end a run rather than continue it.
fn ends_the_run(kind: &AstNodeKind) -> bool {
    matches!(
        kind,
        AstNodeKind::Return { .. }
            | AstNodeKind::Throw(_)
            | AstNodeKind::Break { .. }
            | AstNodeKind::Continue { .. }
    )
}

/// Walks one level, absorbing the seed stores a declaration below them takes
/// over. Decisions are taken against the list as it has been written so far, so
/// a fold cannot confuse what the level still has to judge.
fn fold_level(builder: &mut Builder, children: &[AstNodeId]) -> Vec<AstNodeId> {
    let mut out: Vec<AstNodeId> = Vec::with_capacity(children.len());
    for child in children {
        let seed = node_slot(builder, *child).and_then(|slot| seed_of(builder, slot));
        let values = seed
            .as_ref()
            .and_then(|seed| seed_elements(builder, &out, seed));
        match (seed, values) {
            (Some(seed), Some(values)) => {
                out.truncate(out.len() - seed.size);
                fold_seed(builder, *child, &seed, values);
                out.push(*child);
            }
            _ => out.push(*child),
        }
    }
    out
}

/// Gives one declaration the element list its seeds spelled out and drops the
/// statements that were writing it.
fn fold_seed(builder: &mut Builder, node: AstNodeId, seed: &Seed, values: Vec<AstNodeId>) {
    let planned = node_slot(builder, seed.creation).and_then(|slot| match &slot.kind {
        AstNodeKind::NewArray { element, .. } => {
            Some((*element, slot.header.status, slot.header.provenance.clone()))
        }
        _ => None,
    });
    let Some((element, status, provenance)) = planned else {
        return;
    };
    // `new T[] { a, b }` states its length through the elements, so the size the
    // creation carried is dropped and one trailing `[]` takes its place.
    let folded = builder.push(
        AstNodeKind::NewArray {
            element,
            dimensions: Vec::new(),
            empty_dimensions: 1,
            initializer: values,
        },
        status,
        provenance,
    );
    replace_kind(
        builder,
        node,
        AstNodeKind::LocalVariableDeclaration(LocalVariablePayload {
            declared_type: seed.declared_type,
            declarators: vec![VariableDeclarator {
                name: seed.name.clone(),
                initializer: Some(folded),
            }],
        }),
    );
}

/// The element list one declaration absorbs, with the seeds it needs.
fn seed_elements(builder: &mut Builder, out: &[AstNodeId], seed: &Seed) -> Option<Vec<AstNodeId>> {
    let start = out.len().checked_sub(seed.size)?;
    let mut values = Vec::with_capacity(seed.size);
    for (index, statement) in out[start..].iter().enumerate() {
        values.push(seed_store(builder, *statement, &seed.name, index)?);
    }
    // Above the first seed the array does not exist yet, so a name met there is
    // another local sharing the slot rather than this seed's array.
    if out[..start]
        .iter()
        .any(|earlier| mentions(builder, *earlier, &seed.name))
    {
        return None;
    }
    Some(values)
}

/// A declaration opening a sized array creation, ready to absorb its seeds.
fn seed_of(builder: &Builder, slot: &AstNode) -> Option<Seed> {
    let AstNodeKind::LocalVariableDeclaration(local) = &slot.kind else {
        return None;
    };
    let [declarator] = local.declarators.as_slice() else {
        return None;
    };
    if declarator.name == UNNAMED_LOCAL {
        return None;
    }
    let initializer = declarator.initializer?;
    let created = node_slot(builder, initializer)?;
    let AstNodeKind::NewArray {
        dimensions,
        empty_dimensions,
        initializer: elements,
        ..
    } = &created.kind
    else {
        return None;
    };
    if !elements.is_empty() || *empty_dimensions != 0 || dimensions.len() != 1 {
        return None;
    }
    let size = literal_index(builder, *dimensions.first()?)?;
    Some(Seed {
        name: declarator.name.clone(),
        size,
        creation: initializer,
        declared_type: local.declared_type,
    })
}

/// The value one `name[index] = value;` seed writes, if the statement is that
/// exact store.
fn seed_store(builder: &Builder, node: AstNodeId, name: &str, index: usize) -> Option<AstNodeId> {
    let statement = node_slot(builder, node)?;
    let AstNodeKind::ExpressionStatement(expression) = &statement.kind else {
        return None;
    };
    let assignment = node_slot(builder, *expression)?;
    let AstNodeKind::Assignment {
        target,
        operator,
        value,
    } = &assignment.kind
    else {
        return None;
    };
    if operator != "=" {
        return None;
    }
    let access = node_slot(builder, *target)?;
    let AstNodeKind::ArrayAccess { array, index: at } = &access.kind else {
        return None;
    };
    let base = node_slot(builder, *array)?;
    let AstNodeKind::Name(payload) = &base.kind else {
        return None;
    };
    if payload.name != name || literal_index(builder, *at)? != index {
        return None;
    }
    // A seed that reads the array it is filling is not a literal element.
    if mentions(builder, *value, name) {
        return None;
    }
    Some(*value)
}

/// A creation the source filled with a literal and gave no name.
struct AnonSeed {
    /// The element type the run's creations spell, kept by shape because the
    /// projection hands out a separate node for every read of one expression.
    element: AstNodeKind,
    /// The constant length those creations state.
    size: usize,
    /// The values read back by index, still `None` where a slot is missing.
    values: Vec<Option<AstNodeId>>,
    /// The store statements, held back until the fold is decided.
    sites: Vec<AstNodeId>,
}

/// Folds the element writes of an unnamed array into the expression carrying it.
///
/// `String.join("/", tenant, group, dataId)` compiles its varargs tail into an
/// `anewarray` plus one `dup`/`iconst_k`/`aastore` triple per argument (JVMS 6.5)
/// and never stores the array in a local. Nothing names it, so the fold a declared
/// seed goes through finds no declaration to reach, and each triple stood as a
/// statement of its own:
///
/// ```java
/// (new CharSequence[3])[0] = tenant;
/// (new CharSequence[3])[1] = group;
/// (new CharSequence[3])[2] = dataId;
/// return String.join("/", new CharSequence[3]);
/// ```
///
/// That is worse than un-source-like. The projection copies an expression at every
/// read - only a value the source named comes back as a `Name` (§9.3) - so the four
/// sites are four allocations: the writes land in three arrays nothing ever sees,
/// and the call receives the fourth, an array of three nulls. `path` returns `"/"`
/// for every input, javac says nothing, and the Hmmp corpus carried 120 of them,
/// every `log.error("... {}", tenant, group, dataId, e)` among them reporting empty
/// arguments.
///
/// Identity is gone by the time the level is walked, so a run is matched by shape:
/// creations of one element type and one constant length, indices covering
/// `0..size` exactly once, and the statement directly below the run holding exactly
/// one such creation. That node takes the element list and the stores go away.
/// Folding also returns the elements to the position the source wrote them in - an
/// argument inside a literal is read at the literal's own place in the call, not
/// before it.
fn fold_anonymous_level(builder: &mut Builder, children: &[AstNodeId]) -> Vec<AstNodeId> {
    let mut out: Vec<AstNodeId> = Vec::with_capacity(children.len());
    let mut pending: Option<AnonSeed> = None;
    for child in children {
        let Some((creation, index, value)) = anon_store(builder, *child) else {
            // Not a store: either this statement carries the array the run filled,
            // or it breaks the run and the writes stay as they were published.
            let host = pending
                .as_ref()
                .and_then(|seed| seed_host(builder, *child, seed));
            match (pending.take(), host) {
                (Some(seed), Some(host)) => {
                    fold_anonymous(builder, &seed, host);
                    out.push(*child);
                }
                (Some(seed), None) => {
                    publish(&mut out, Some(seed));
                    out.push(*child);
                }
                (None, _) => out.push(*child),
            }
            continue;
        };
        // One run at a time. Two arrays seeded side by side would have to be told
        // apart by more than the order their stores arrive in.
        let continued = pending.as_mut().is_some_and(|seed| {
            seed_shares(builder, seed, creation) && claim(seed, *child, index, value)
        });
        if continued {
            continue;
        }
        publish(&mut out, pending.take());
        pending = anon_seed(builder, creation)
            .and_then(|mut seed| claim(&mut seed, *child, index, value).then_some(seed));
        if pending.is_none() {
            out.push(*child);
        }
    }
    publish(&mut out, pending);
    out
}

/// The creation, index and value of one element write into an unnamed array.
fn anon_store(builder: &Builder, node: AstNodeId) -> Option<(AstNodeId, usize, AstNodeId)> {
    let AstNodeKind::ExpressionStatement(expression) = &node_slot(builder, node)?.kind else {
        return None;
    };
    let AstNodeKind::Assignment {
        target,
        operator,
        value,
    } = &node_slot(builder, *expression)?.kind
    else {
        return None;
    };
    if operator != "=" {
        return None;
    }
    let AstNodeKind::ArrayAccess { array, index } = &node_slot(builder, *target)?.kind else {
        return None;
    };
    // A store through a name is the declared seed's spelling, judged above.
    if !matches!(
        &node_slot(builder, *array)?.kind,
        AstNodeKind::NewArray { .. }
    ) {
        return None;
    }
    Some((*array, literal_index(builder, *index)?, *value))
}

/// Opens a run on one creation, if it is a sized array stating no elements yet.
fn anon_seed(builder: &Builder, creation: AstNodeId) -> Option<AnonSeed> {
    let AstNodeKind::NewArray {
        element,
        dimensions,
        empty_dimensions,
        initializer,
    } = &node_slot(builder, creation)?.kind
    else {
        return None;
    };
    if !initializer.is_empty() || *empty_dimensions != 0 || dimensions.len() != 1 {
        return None;
    }
    let size = literal_index(builder, *dimensions.first()?)?;
    if size == 0 {
        return None;
    }
    Some(AnonSeed {
        element: node_slot(builder, *element)?.kind.clone(),
        size,
        values: vec![None; size],
        sites: Vec::new(),
    })
}

/// Whether one creation is the array the open run is filling: the same element
/// type, the same constant length, still no elements of its own.
fn seed_shares(builder: &Builder, seed: &AnonSeed, creation: AstNodeId) -> bool {
    let Some(at) = node_slot(builder, creation) else {
        return false;
    };
    let AstNodeKind::NewArray {
        element,
        dimensions,
        empty_dimensions,
        initializer,
    } = &at.kind
    else {
        return false;
    };
    let Some(sized) = dimensions.first() else {
        return false;
    };
    *empty_dimensions == 0
        && dimensions.len() == 1
        && initializer.is_empty()
        && literal_index(builder, *sized) == Some(seed.size)
        && node_slot(builder, *element).is_some_and(|ty| ty.kind == seed.element)
}

/// Records one element write of a run already open, and the statement making it.
/// An index the creation does not state or one written twice closes the run. What
/// the value reads cannot be the array itself: an unnamed array is reachable from
/// no name, and the triple the store came from is what put it on the stack.
fn claim(seed: &mut AnonSeed, node: AstNodeId, index: usize, value: AstNodeId) -> bool {
    let Some(slot) = seed.values.get_mut(index) else {
        return false;
    };
    if slot.is_some() {
        return false;
    }
    *slot = Some(value);
    seed.sites.push(node);
    true
}

/// The creation in this statement the run filled, once every index has a value.
/// Two arrays of the same shape under one statement leave the choice to guesswork,
/// so the run is left alone.
fn seed_host(builder: &Builder, consumer: AstNodeId, seed: &AnonSeed) -> Option<AstNodeId> {
    if seed.values.iter().any(|slot| slot.is_none()) {
        return None;
    }
    let mut host: Option<AstNodeId> = None;
    let mut stack = vec![consumer];
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id.0) {
            continue;
        }
        let at = node_slot(builder, id)?;
        if seed_shares(builder, seed, id) {
            if host.is_some() {
                return None;
            }
            host = Some(id);
        }
        stack.extend(referenced_children(&at.kind));
    }
    host
}

/// Gives the creation the element list its stores wrote and drops the stores. The
/// rewrite happens where the array is read, so nothing else has to be retargeted.
fn fold_anonymous(builder: &mut Builder, seed: &AnonSeed, host: AstNodeId) {
    let Some(element) = node_slot(builder, host).and_then(|slot| match &slot.kind {
        AstNodeKind::NewArray { element, .. } => Some(*element),
        _ => None,
    }) else {
        return;
    };
    // `new T[] { a, b }` states its length through its elements, so the size the
    // creation carried goes and one trailing `[]` takes its place.
    replace_kind(
        builder,
        host,
        AstNodeKind::NewArray {
            element,
            dimensions: Vec::new(),
            empty_dimensions: 1,
            initializer: seed.values.iter().copied().flatten().collect(),
        },
    );
}

/// Hands back the stores a run that did not fold was holding.
fn publish(out: &mut Vec<AstNodeId>, seed: Option<AnonSeed>) {
    if let Some(seed) = seed {
        out.extend(seed.sites);
    }
}

/// Strips the receiver from a field access nothing in the method can obscure.
///
/// javac compiles a bare `tenant` to `aload_0` plus `getfield`, so the receiver
/// survives into the AST as an explicit [`AstNodeKind::This`] and the generator
/// prints what it is given: every field read becomes `this.tenant`. Java works
/// the other way round - a simple name is resolved against the variables in
/// scope, and only against the fields when none of them carries the name (JLS
/// 6.5.2, 6.5.6.1) - so the qualifier is required exactly where a formal, a
/// local, a catch or resource binding, a lambda formal or an `instanceof`
/// pattern shadows the field, and is noise the source never wrote everywhere
/// else.
///
/// The scope is approximated by the whole method. A local declared below the
/// read does not hide the field at the read, and counting it costs nothing but a
/// qualifier left in place; the opposite error would rebind the read to a
/// variable and change what the body computes.
fn drop_redundant_this(builder: &mut Builder, body: AstNodeId, parameters: &[AstNodeId]) {
    let mut obscured: BTreeSet<String> = BTreeSet::new();
    for parameter in parameters {
        if let Some(AstNodeKind::Parameter(payload)) =
            node_slot(builder, *parameter).map(|slot| &slot.kind)
        {
            obscured.extend(payload.name.iter().cloned());
        }
    }
    collect_obscuring_names(builder, body, &mut obscured);
    strip_this_qualifiers(builder, body, &obscured, false);
}

/// The names one body declares, however deeply they are nested in it.
fn collect_obscuring_names(builder: &Builder, node: AstNodeId, out: &mut BTreeSet<String>) {
    let Some(at) = node_slot(builder, node) else {
        return;
    };
    if matches!(at.kind, AstNodeKind::TypeDeclaration(_)) {
        // A class declared inside a method opens a scope of its own, whose members
        // are reached through that class's `this`; the enclosing method's locals
        // neither hide nor name them.
        return;
    }
    match &at.kind {
        AstNodeKind::LocalVariableDeclaration(local) => {
            out.extend(local.declarators.iter().map(|d| d.name.clone()));
        }
        AstNodeKind::Catch(payload) => out.extend(payload.parameter_name.iter().cloned()),
        AstNodeKind::ResourceDeclaration(resource) => {
            out.insert(resource.name.clone());
        }
        AstNodeKind::Lambda { parameters, .. } => out.extend(parameters.iter().cloned()),
        AstNodeKind::InstanceOf { pattern_name, .. } => out.extend(pattern_name.iter().cloned()),
        _ => {}
    }
    for child in referenced_children(&at.kind) {
        collect_obscuring_names(builder, child, out);
    }
}

/// Publishes an unobscured `this.field` read as the plain name the source spelled.
///
/// `written` marks the head of an assignment target. A write is the one place the
/// qualifier is not free: `count = 0;` reads as an assignment to a local to anyone
/// skimming the method, and the example JLS 8.5.1 itself uses for assigning an
/// instance variable is `this.x = x`.
fn strip_this_qualifiers(
    builder: &mut Builder,
    node: AstNodeId,
    obscured: &BTreeSet<String>,
    written: bool,
) {
    let Some(kind) = node_slot(builder, node).map(|slot| slot.kind.clone()) else {
        return;
    };
    if let AstNodeKind::Assignment { target, value, .. } = &kind {
        strip_this_qualifiers(builder, *target, obscured, true);
        strip_this_qualifiers(builder, *value, obscured, false);
        return;
    }
    if let AstNodeKind::FieldAccess {
        receiver: Some(receiver),
        name,
        is_super: false,
    } = &kind
        && !written
        && !obscured.contains(name)
        && matches!(
            node_slot(builder, *receiver).map(|slot| &slot.kind),
            Some(AstNodeKind::This { qualifier: None })
        )
    {
        replace_kind(
            builder,
            node,
            AstNodeKind::FieldAccess {
                receiver: None,
                name: name.clone(),
                is_super: false,
            },
        );
        return;
    }
    for child in referenced_children(&kind) {
        strip_this_qualifiers(builder, child, obscured, false);
    }
}

/// The number one integer literal states.
fn literal_index(builder: &Builder, node: AstNodeId) -> Option<usize> {
    let AstNodeKind::Literal(literal) = &node_slot(builder, node)?.kind else {
        return None;
    };
    literal.text.parse().ok()
}

/// Whether `name` is spelled anywhere under `root`.
fn mentions(builder: &Builder, root: AstNodeId, name: &str) -> bool {
    let mut stack = vec![root];
    let mut seen: BTreeSet<u64> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id.0) {
            continue;
        }
        let Some(at) = node_slot(builder, id) else {
            continue;
        };
        if let AstNodeKind::Name(payload) = &at.kind
            && payload.name == name
        {
            return true;
        }
        stack.extend(referenced_children(&at.kind));
    }
    false
}

/// The arena slot behind one id.
fn node_slot(builder: &Builder, node: AstNodeId) -> Option<&AstNode> {
    usize::try_from(node.0)
        .ok()
        .and_then(|at| builder.nodes.get(at))
}

/// Grafts a synthetic `lambda$*` method body as an [`AstNodeKind::Lambda`] node.
///
/// The invocation's arguments are the captured values; the synthetic method's
/// parameters beyond those captures are the lambda's own formals (§14.5).
fn graft_lambda(
    builder: &mut Builder,
    invocation: &JavaInvocationSemantic,
    synthetic: &JavaMethodSemantic,
    method_id: &JavaMethodId,
    index: &BodyIndex<'_>,
) -> AstNodeId {
    let num_captures = invocation.arguments.len();
    // The site's operands are the captured values, and they fill the synthetic
    // method's slots from 0 upward. An *instance* synthetic method - what javac
    // emits for a lambda that reads `this` from within an instance method -
    // already keeps the enclosing instance in slot 0, so its site passes that
    // first capture as the receiver and it consumes no declared parameter.
    // Counting it as a capture ate a real formal: `id -> new Foo(id, cfg)`
    // compiles to `lambda$getBreaker$0(String)` behind a site capturing `this`,
    // and the graft printed `() -> { ... id ... }` - a body reading a name its
    // own header never declared, which also stops the SAM signature matching
    // (§14.5, JVMS 4.7.3).
    let receiver_slots = usize::from(
        !synthetic
            .modifiers
            .contains(crate::recovery::model::JavaModifier::Static),
    );
    let captured_formals = num_captures.saturating_sub(receiver_slots);
    // Lambda formals = synthetic parameters beyond the captured ones.
    let parameters: Vec<String> = synthetic
        .parameters
        .iter()
        .skip(captured_formals)
        .map(|p| p.name.clone().unwrap_or_else(|| "_".to_string()))
        .collect();
    // Build the body from the synthetic method's entry block.
    let body_id = synthetic
        .body
        .as_ref()
        .and_then(|body| body.entry_block.as_ref())
        .map(|entry| build_statement(builder, entry, &synthetic.method_id, index))
        .unwrap_or_else(|| {
            builder.push(
                AstNodeKind::Block(Vec::new()),
                AstNodeStatus::Approximate,
                AstProvenance::synthetic(),
            )
        });
    builder.push(
        AstNodeKind::Lambda {
            parameters,
            body: body_id,
        },
        AstNodeStatus::Approximate,
        AstProvenance {
            bytecode_offsets: Vec::new(),
            method_id: Some(method_id.clone()),
            expression_ids: Vec::new(),
            statement_ids: Vec::new(),
            source_refs: vec![AstSourceReference::ClassMember],
        },
    )
}

/// A8b：表达式投影。把语义模型里已恢复的 [`JavaExpressionSemantic`] 投影成表达式
/// AST 节点，递归解析 `operands` 与各类自带的子表达式 id。无法表示的形式
/// （Lambda / 方法引用 / 未恢复）仍落 [`AstNodeKind::UnknownExpression`]，绝不
/// 静默丢弃、也绝不臆造语法（ADR-076，JRX-M4-008 §12.16）。
// `method_id` is threaded for signature symmetry with `build_statement` and for
// the expression provenance a later pass attaches; today it only reaches the
// recursive calls, which is exactly what the lint below would otherwise flag.
#[allow(clippy::only_used_in_recursion)]
fn build_expression(
    builder: &mut Builder,
    id: &JavaExpressionId,
    method_id: &JavaMethodId,
    index: &BodyIndex<'_>,
) -> AstNodeId {
    let Some(expression) = index.expressions.get(id) else {
        return builder.unknown_expr(format!("unresolved expression {id}"));
    };
    // A value the source stored into a named local is read by that name, and the
    // projection has to say so: SSA made the read and the stored expression the
    // same node, so without this every read re-rendered the expression - a second
    // `new StringBuilder(head)` where the method wrote `builder`, which allocates
    // again and throws the appends away (§9.3, JRX-M4-007 §7).
    if builder.declaring.as_ref() != Some(id)
        && let Some(name) = index.materialized.get(id)
    {
        return builder.push(
            AstNodeKind::Name(NamePayload {
                name: name.clone(),
                symbol: None,
            }),
            status_from_node(expression.status),
            AstProvenance::synthetic(),
        );
    }
    let status = status_from_node(expression.status);
    let operands = &expression.operands;

    // Lambda graft: a dynamic invocation whose method name is a synthetic
    // `lambda$*` is an invokedynamic site whose implementation body has been
    // recovered into the model. Graft it as a real lambda expression (§14.5).
    if let JavaExpressionKind::MethodInvocation(invocation) = &expression.expression_kind
        && invocation.surface == InvocationSurface::Dynamic
        && invocation.method.name.starts_with("lambda$")
        && let Some(synthetic) = index.lambdas.get(invocation.method.name.as_str())
    {
        return graft_lambda(builder, invocation, synthetic, method_id, index);
    }

    // Captured local: JLS 8.1.3 gives an inner, local or anonymous class a synthetic
    // `val$<name>` field per local variable its body reads. Neither the field nor the
    // link carrying it is printed (§5.4), and the source named the variable by its own
    // name, so the read leaves as that name. Only a receiver that is this class's own
    // enclosing chain qualifies: another object's capture field is not in scope here.
    let captured = match &expression.expression_kind {
        JavaExpressionKind::VariableReference {
            name: Some(read), ..
        } => captured_local(builder, index, read),
        JavaExpressionKind::FieldAccess {
            target,
            name,
            is_super: false,
            ..
        } => {
            let reached = match target {
                None => true,
                Some(id) => match index.expressions.get(id).map(|node| &node.expression_kind) {
                    Some(
                        JavaExpressionKind::ThisReference | JavaExpressionKind::SuperReference,
                    ) => true,
                    _ => matches!(link_of(builder, index, id, method_id), LinkTrace::This),
                },
            };
            reached
                .then_some(())
                .and(captured_local(builder, index, name))
        }
        _ => None,
    };
    if let Some(local) = captured {
        return builder.push(
            AstNodeKind::Name(NamePayload {
                name: local,
                symbol: None,
            }),
            status,
            AstProvenance::synthetic(),
        );
    }

    let kind = match &expression.expression_kind {
        JavaExpressionKind::Literal(constant) => match constant {
            // `X.class` is a type reference, not a value literal: it renders
            // through `ClassLiteral`, so it must not fall into `literal_text`
            // (which has no spelling for a class constant and would degrade it
            // to an unreadable constant).
            JavaConstantSemantic::Class(type_ref) => {
                AstNodeKind::ClassLiteral(build_type_ref(builder, type_ref))
            }
            other => match literal_text(other) {
                Some(text) => AstNodeKind::Literal(LiteralPayload { text }),
                None => AstNodeKind::UnknownExpression("unreadable constant".to_string()),
            },
        },
        JavaExpressionKind::VariableReference { name, .. } => AstNodeKind::Name(NamePayload {
            name: name.clone().unwrap_or_else(|| "?".to_string()),
            symbol: None,
        }),
        JavaExpressionKind::ThisReference => AstNodeKind::This { qualifier: None },
        JavaExpressionKind::SuperReference => AstNodeKind::Super,
        JavaExpressionKind::FieldAccess {
            target,
            name,
            is_super,
            owner,
            field: _,
        } => {
            // JLS 8.5.1, 8.1.3: a member reached through the enclosing instance's link is
            // one the source wrote without naming that instance. The link field is
            // `ACC_SYNTHETIC` and §5.4 never prints it, so the receiver leaves with it -
            // unless the name is obscured here, which leaves only the instance spelled out.
            let link = match target {
                Some(target) => link_of(builder, index, target, method_id),
                None => LinkTrace::NotALink,
            };
            let linked = match link {
                LinkTrace::NotALink => None,
                // A receiver the source named resolves by that instance's type, so a
                // member of the same name here cannot obscure it (JLS 6.5.2).
                LinkTrace::Through(receiver) => Some(Some(receiver)),
                LinkTrace::This if outer_field_visible(index, name) => Some(None),
                // The bare name answers to a member of this class, so the only reading
                // left is the enclosing instance spelled out; where even that cannot be
                // named the access stays exactly as the compiler wrote it.
                LinkTrace::This => builder.enclosing_this(owner.as_ref()).map(Some),
            };
            if let Some(receiver) = linked {
                return builder.push(
                    AstNodeKind::FieldAccess {
                        receiver,
                        name: name.clone(),
                        is_super: false,
                    },
                    status,
                    AstProvenance::synthetic(),
                );
            }
            // A read of another type's static field has to keep its owner: bare
            // `UTF_8` resolves to nothing, while the constant pool named
            // `java/nio/charset/StandardCharsets`. An inherited instance field is
            // already marked `is_super` (the owner is not this class), and a field
            // of this class needs no qualifier, so only the remaining unqualified
            // read is a static one (§8.5, §8.8).
            let receiver = match target {
                Some(target) => Some(build_expression(builder, target, method_id, index)),
                None if !*is_super => builder.foreign_owner(owner.as_ref()).map(|owner| {
                    builder.push(
                        AstNodeKind::Name(NamePayload {
                            name: owner,
                            symbol: None,
                        }),
                        AstNodeStatus::Complete,
                        AstProvenance::synthetic(),
                    )
                }),
                None => None,
            };
            AstNodeKind::FieldAccess {
                receiver,
                name: name.clone(),
                is_super: *is_super,
            }
        }
        JavaExpressionKind::ArrayAccess => match (operands.first(), operands.get(1)) {
            (Some(array), Some(position)) => AstNodeKind::ArrayAccess {
                array: build_expression(builder, array, method_id, index),
                index: build_expression(builder, position, method_id, index),
            },
            _ => AstNodeKind::UnknownExpression("malformed array access".to_string()),
        },
        JavaExpressionKind::MethodInvocation(invocation) => {
            // JLS 6.6.1: every use of a private member made from outside the class that
            // declares it goes through a static bridge the compiler wrote in the owner.
            // The bridge is `ACC_SYNTHETIC`, so §5.4 never prints it and the call names a
            // method this output does not declare; the hosting class came with the
            // request, so the author's own expression is what belongs here.
            if let Some(access) = builder.access_for(invocation).cloned()
                && let Some(inlined) = inline_access(
                    builder,
                    access,
                    invocation.method.owner.as_ref(),
                    &invocation.arguments,
                    method_id,
                    index,
                )
            {
                return builder.push(inlined, status, AstProvenance::synthetic());
            }
            // `super.m(...)` keeps no receiver expression of its own, so the
            // qualifier is rebuilt here; every other call renders its receiver.
            let receiver = match invocation.surface {
                InvocationSurface::SuperCall => Some(builder.push(
                    AstNodeKind::Super,
                    AstNodeStatus::Complete,
                    AstProvenance::synthetic(),
                )),
                _ => invocation
                    .receiver
                    .as_ref()
                    .map(|receiver| build_expression(builder, receiver, method_id, index)),
            };
            // A static call on a *different* class has to carry its owner:
            // dropping it leaves `currentTimeMillis()`, which resolves to
            // nothing. Same-class and inherited-instance calls stay bare, which
            // is the spelling Java used (§8.8).
            let qualifier = match invocation.invocation_kind {
                InvocationKind::Static if receiver.is_none() => {
                    builder.foreign_owner(invocation.method.owner.as_ref())
                }
                _ => None,
            };
            AstNodeKind::MethodInvocation(MethodInvocationPayload {
                receiver,
                qualifier,
                name: invocation.method.name.clone(),
                arguments: typed_arguments(builder, invocation, method_id, index),
            })
        }
        // `new T(...)` becomes a NewInstance; a chained `super(...)` / `this(...)`
        // renders as a nameless invocation on the `super` / `this` receiver.
        JavaExpressionKind::ConstructorInvocation(invocation) => {
            // JLS 8.5.1: an inner class's constructor takes its enclosing instance,
            // so javac hands one over at every site that creates one. The model that
            // removed those formals says which ones, and the site has to drop the
            // same arguments to keep matching.
            let dropped: Vec<usize> = match invocation.surface {
                InvocationSurface::NewInstance => {
                    builder.dropped_actuals(invocation.method.owner.as_ref())
                }
                // The links this constructor read at the front of the body belong to the
                // call below them for the same reason they left the declaration.
                InvocationSurface::SuperCall | InvocationSurface::ChainedInitializer => {
                    (0..builder.delegation_links).collect()
                }
                _ => Vec::new(),
            };
            let graft = match invocation.surface {
                InvocationSurface::NewInstance => {
                    builder.anonymous_graft(invocation.method.owner.as_ref())
                }
                _ => None,
            };
            let arguments: Vec<AstNodeId> = invocation
                .arguments
                .iter()
                .enumerate()
                .filter(|(position, _)| !dropped.contains(position))
                .map(|(_, argument)| build_expression(builder, argument, method_id, index))
                .collect();
            match invocation.surface {
                InvocationSurface::NewInstance => {
                    match (invocation.method.owner.as_ref(), graft) {
                        // An anonymous class is the body of this expression, not a type
                        // of its own: the `new` wrote the supertype the class implements
                        // or extends, and never named the `Outer$1` the file carries
                        // (§5.2, JLS 15.9.5).
                        (Some(_), Some(graft)) => AstNodeKind::NewInstance {
                            created: graft.created,
                            arguments,
                            body: Some(graft.declaration),
                        },
                        (Some(owner), None) => AstNodeKind::NewInstance {
                            created: build_type_ref(builder, owner),
                            arguments,
                            body: None,
                        },
                        // `new` always names a type; when the pool entry never
                        // resolved, the type is what is missing, so the marker says
                        // that rather than dropping the whole call (§8.8).
                        (None, _) => {
                            AstNodeKind::UnknownExpression("new <unresolved type>".to_string())
                        }
                    }
                }
                // A constructor reached through `super(...)` / `this(...)` is an
                // implicit-this delegation: `receiver` is provably slot zero, so
                // the call is spelled without a member selector. `owner_is_super`
                // decides `super` versus `this`; an unresolved owner stays
                // explicit rather than guessing which one the source wrote
                // (§8.7, JVMS 6.5 invokespecial).
                InvocationSurface::SuperCall | InvocationSurface::ChainedInitializer => {
                    let is_super = invocation.surface == InvocationSurface::SuperCall;
                    let receiver = builder.push(
                        if is_super {
                            AstNodeKind::Super
                        } else {
                            AstNodeKind::This { qualifier: None }
                        },
                        AstNodeStatus::Complete,
                        AstProvenance::synthetic(),
                    );
                    AstNodeKind::MethodInvocation(MethodInvocationPayload {
                        receiver: Some(receiver),
                        qualifier: None,
                        // An empty name is the generator's cue to spell
                        // `super(...)` / `this(...)` with no member selector.
                        name: String::new(),
                        arguments,
                    })
                }
                // A `Call`/`Dynamic`/`Unknown` surface has no provable Java
                // spelling: `<init>` is only ever written as `new T(...)`,
                // `super(...)` or `this(...)`, so the marker names the surface
                // that blocked it instead of claiming a generic "constructor
                // call" (§12.16).
                other => AstNodeKind::UnknownExpression(format!(
                    "`<init>` reached through a {other:?} surface"
                )),
            }
        }
        JavaExpressionKind::NewObject { created, arguments } => {
            let dropped = builder.dropped_actuals(Some(created));
            let graft = builder.anonymous_graft(Some(created));
            let header = match graft {
                Some(graft) => graft.created,
                None => build_type_ref(builder, created),
            };
            AstNodeKind::NewInstance {
                created: header,
                arguments: arguments
                    .iter()
                    .enumerate()
                    .filter(|(position, _)| !dropped.contains(position))
                    .map(|(_, argument)| build_expression(builder, argument, method_id, index))
                    .collect(),
                body: graft.map(|graft| graft.declaration),
            }
        }
        JavaExpressionKind::NewArray {
            created,
            dimensions,
            initializer,
        } => {
            // Java spells a creation with the base type first and every
            // bracket after it: `new byte[n][]` produces a `byte[][]` whose
            // elements are themselves arrays (JLS 15.10). So the brackets the
            // dimension expressions do not size stay as trailing empty ones
            // instead of being folded into the element type name.
            let array_name = created
                .display_name
                .clone()
                .unwrap_or_else(|| "?".to_string());
            // `new String[n]` imports the element type, not the array (JLS 7.5).
            builder.needs_type(created);
            let (base_name, total_dimensions) = split_array_type_name(&array_name);
            let element_kind = named_type_kind(builder, base_name);
            let element = builder.push(
                element_kind,
                status_from_confidence(created.confidence),
                AstProvenance::synthetic(),
            );
            let dimensions: Vec<AstNodeId> = dimensions
                .iter()
                .map(|dimension| build_expression(builder, dimension, method_id, index))
                .collect();
            AstNodeKind::NewArray {
                element,
                empty_dimensions: u16::try_from(total_dimensions.saturating_sub(dimensions.len()))
                    .unwrap_or(u16::MAX),
                dimensions,
                initializer: initializer
                    .iter()
                    .map(|item| build_expression(builder, item, method_id, index))
                    .collect(),
            }
        }
        JavaExpressionKind::Unary { operator } => match operands.first() {
            Some(operand) => AstNodeKind::Unary {
                operator: operator.symbol().to_string(),
                prefix: is_prefix_operator(*operator),
                operand: build_expression(builder, operand, method_id, index),
            },
            None => AstNodeKind::UnknownExpression("malformed unary".to_string()),
        },
        JavaExpressionKind::Binary { operator } => match (operands.first(), operands.get(1)) {
            (Some(left), Some(right)) => AstNodeKind::Binary {
                left: build_expression(builder, left, method_id, index),
                operator: operator.symbol().to_string(),
                right: build_expression(builder, right, method_id, index),
            },
            _ => AstNodeKind::UnknownExpression("malformed binary".to_string()),
        },
        JavaExpressionKind::Assignment | JavaExpressionKind::CompoundAssignment { .. } => {
            let operator = match &expression.expression_kind {
                JavaExpressionKind::CompoundAssignment { operator } => operator.symbol(),
                _ => "=",
            };
            match (operands.first(), operands.get(1)) {
                (Some(target), Some(value)) => AstNodeKind::Assignment {
                    target: build_expression(builder, target, method_id, index),
                    operator: operator.to_string(),
                    value: build_expression(builder, value, method_id, index),
                },
                _ => AstNodeKind::UnknownExpression("malformed assignment".to_string()),
            }
        }
        JavaExpressionKind::Cast { target, .. } => match operands.first() {
            Some(operand) => AstNodeKind::Cast {
                target: build_type_ref(builder, target),
                operand: build_expression(builder, operand, method_id, index),
            },
            None => AstNodeKind::UnknownExpression("malformed cast".to_string()),
        },
        JavaExpressionKind::Conditional => {
            match (operands.first(), operands.get(1), operands.get(2)) {
                (Some(condition), Some(then), Some(otherwise)) => AstNodeKind::Conditional {
                    condition: build_expression(builder, condition, method_id, index),
                    then: build_expression(builder, then, method_id, index),
                    else_branch: build_expression(builder, otherwise, method_id, index),
                },
                _ => AstNodeKind::UnknownExpression("malformed conditional".to_string()),
            }
        }
        JavaExpressionKind::InstanceOf { tested, .. } => match operands.first() {
            Some(operand) => AstNodeKind::InstanceOf {
                operand: build_expression(builder, operand, method_id, index),
                tested: build_type_ref(builder, tested),
                pattern_name: None,
            },
            None => AstNodeKind::UnknownExpression("malformed instanceof".to_string()),
        },
        JavaExpressionKind::ClassLiteral { literal_type } => {
            AstNodeKind::ClassLiteral(build_type_ref(builder, literal_type))
        }
        JavaExpressionKind::ArrayInitializer => AstNodeKind::ArrayInitializer(
            operands
                .iter()
                .map(|item| build_expression(builder, item, method_id, index))
                .collect(),
        ),
        JavaExpressionKind::Parenthesized => match operands.first() {
            Some(inner) => {
                AstNodeKind::Parenthesized(build_expression(builder, inner, method_id, index))
            }
            None => AstNodeKind::UnknownExpression("malformed parenthesized".to_string()),
        },
        // P2 surface forms stay honest placeholders until they are modelled.
        JavaExpressionKind::Lambda { .. } => AstNodeKind::UnknownExpression("lambda".to_string()),
        JavaExpressionKind::MethodReference { method } => {
            // A bound reference renders its captured receiver (`this::m`);
            // a static or unbound one qualifies by the owner type, which is
            // mandatory syntax here even for the current class (§14.4).
            let qualifier = match operands.first() {
                Some(receiver) => build_expression(builder, receiver, method_id, index),
                None => {
                    let name = builder
                        .foreign_owner(method.owner.as_ref())
                        .or_else(|| {
                            method
                                .owner
                                .as_ref()
                                .and_then(|owner| owner.display_name.clone())
                        })
                        .unwrap_or_else(|| "?".to_string());
                    builder.push(
                        AstNodeKind::Name(NamePayload { name, symbol: None }),
                        AstNodeStatus::Complete,
                        AstProvenance::synthetic(),
                    )
                }
            };
            AstNodeKind::MethodReference {
                qualifier,
                name: method.name.clone(),
            }
        }
        JavaExpressionKind::Unknown => AstNodeKind::UnknownExpression(
            // A residual node knows why nothing could be spelled: an SSA merge
            // deferred to control flow, a depth budget, a folding target with no
            // node. Rendering the constant "unrecovered expression" threw that
            // away and every placeholder looked like the same anonymous defect.
            expression
                .uncertainty
                .first()
                .map(|uncertainty| uncertainty.description.clone())
                .unwrap_or_else(|| "unrecovered expression".to_string()),
        ),
    };
    builder.push(kind, status, AstProvenance::synthetic())
}

/// Whether a unary operator is written before its operand. Only the two
/// post-fix forms are suffixes; every other unary operator is a prefix.
fn is_prefix_operator(operator: JavaOperator) -> bool {
    !matches!(
        operator,
        JavaOperator::PostIncrement | JavaOperator::PostDecrement
    )
}

/// Source text of a recovered constant, or `None` when it is not readable as a
/// value (the caller then degrades to an Unknown node instead of inventing one).
fn literal_text(constant: &JavaConstantSemantic) -> Option<String> {
    Some(match constant {
        JavaConstantSemantic::Int(value) => value.to_string(),
        JavaConstantSemantic::Char(value) => char_literal(*value),
        JavaConstantSemantic::Long(value) => format!("{value}L"),
        // `{:?}` keeps the decimal point Java requires (`1.0f`, not `1f`).
        JavaConstantSemantic::Float(value) => format!("{value:?}f"),
        JavaConstantSemantic::Double(value) => format!("{value:?}"),
        JavaConstantSemantic::String(text) => java_string_literal(text),
        JavaConstantSemantic::Bool(value) => value.to_string(),
        JavaConstantSemantic::Null => "null".to_string(),
        JavaConstantSemantic::Class(_) | JavaConstantSemantic::Unknown => return None,
    })
}

/// Projects the arguments of one call against the parameter types its
/// descriptor declares.
///
/// A `char` formal is the case that matters: javac loads a character constant as
/// an int (`bipush 39`) and the JVM keeps it that way, so the byte code records
/// the character type only in the invoked method's descriptor. Without that cue
/// `builder.append('\'')` came out as `append(39)`, which compiles against the
/// `append(int)` overload and changes the printed text (§8.9, JVMS 6.5).
fn typed_arguments(
    builder: &mut Builder,
    invocation: &super::model::JavaInvocationSemantic,
    method_id: &JavaMethodId,
    index: &BodyIndex<'_>,
) -> Vec<AstNodeId> {
    let parameters = parse_method_descriptor(&invocation.method.descriptor)
        .map(|parsed| parsed.parameters)
        .unwrap_or_default();
    invocation
        .arguments
        .iter()
        .enumerate()
        .map(|(position, argument)| {
            if matches!(
                parameters.get(position),
                Some(FieldType::Base(BaseType::Char))
            ) && let Some(expression) = index.expressions.get(argument)
                && let JavaExpressionKind::Literal(JavaConstantSemantic::Int(value)) =
                    &expression.expression_kind
                && let Some(character) = u32::try_from(*value).ok().and_then(char::from_u32)
            {
                return builder.push(
                    AstNodeKind::Literal(LiteralPayload {
                        text: char_literal(character),
                    }),
                    status_from_node(expression.status),
                    AstProvenance::synthetic(),
                );
            }
            build_expression(builder, argument, method_id, index)
        })
        .collect()
}

/// What one node of a returned expression can contribute to the §8.12 rewrite.
enum LiteralRewrite {
    /// A literal whose current text may be an int-shaped boolean.
    Literal(String),
    /// A conditional whose arms may collapse into their condition.
    Ternary {
        /// The tested expression.
        condition: AstNodeId,
        /// Arm taken when the condition holds.
        then: AstNodeId,
        /// Arm taken otherwise.
        otherwise: AstNodeId,
    },
    /// Sub-expressions a boolean context propagates into.
    Arms(Vec<AstNodeId>),
}

/// Current literal text of one node, if it is a literal.
fn literal_text_of(builder: &Builder, node: AstNodeId) -> Option<String> {
    builder
        .nodes
        .iter()
        .find(|candidate| candidate.header.node_id == node)
        .and_then(|candidate| match &candidate.kind {
            AstNodeKind::Literal(payload) => Some(payload.text.clone()),
            _ => None,
        })
}

/// Clone of one node's kind, so it can be moved into another node.
fn kind_at(builder: &Builder, node: AstNodeId) -> Option<AstNodeKind> {
    builder
        .nodes
        .iter()
        .find(|candidate| candidate.header.node_id == node)
        .map(|candidate| candidate.kind.clone())
}

/// The comparison that holds exactly when `operator` does not (JLS §15.20.1).
fn negate_compare(operator: &str) -> Option<&'static str> {
    Some(match operator {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        "<=" => ">",
        _ => return None,
    })
}

/// Rewrites int `0`/`1` literals as `false`/`true` inside a value the enclosing
/// method returns as `boolean`, and collapses a conditional whose arms are the
/// two boolean constants into its (possibly negated) condition.
///
/// A boolean expression survives in the bytecode only as an int, so once the
/// diamond is folded the source read `return text != null ? 0 : 1;` - a
/// compile-time type error. The declared return type is the evidence that these
/// constants were written as booleans (§8.12, JVMS 2.3.6). Spelling them
/// `false`/`true` makes the value compile; folding `cond ? false : true` into
/// `!cond` restores what the author actually wrote, so the output stops carrying
/// a ternary that never existed in the source.
///
/// Only nodes this projection just built are reachable: `Builder::push` allocates
/// a fresh id per occurrence, so no other statement shares them and the rewrite
/// cannot leak. Replacing a kind leaves its former child unreferenced, which the
/// §18 invariants allow - they forbid dangling child references, not unused ones.
fn booleanize(builder: &mut Builder, node: AstNodeId) {
    let plan = builder
        .nodes
        .iter()
        .find(|candidate| candidate.header.node_id == node)
        .and_then(|candidate| match &candidate.kind {
            AstNodeKind::Literal(payload) => Some(LiteralRewrite::Literal(payload.text.clone())),
            AstNodeKind::Conditional {
                condition,
                then,
                else_branch,
            } => Some(LiteralRewrite::Ternary {
                condition: *condition,
                then: *then,
                otherwise: *else_branch,
            }),
            AstNodeKind::Parenthesized(inner) => Some(LiteralRewrite::Arms(vec![*inner])),
            _ => None,
        });
    let Some(plan) = plan else { return };
    let replacement = match plan {
        LiteralRewrite::Literal(text) => match text.as_str() {
            "0" => Some(AstNodeKind::Literal(LiteralPayload {
                text: "false".to_string(),
            })),
            "1" => Some(AstNodeKind::Literal(LiteralPayload {
                text: "true".to_string(),
            })),
            _ => None,
        },
        LiteralRewrite::Ternary {
            condition,
            then,
            otherwise,
        } => {
            booleanize(builder, then);
            booleanize(builder, otherwise);
            let (Some(first), Some(second)) = (
                literal_text_of(builder, then),
                literal_text_of(builder, otherwise),
            ) else {
                return;
            };
            match (first.as_str(), second.as_str()) {
                // `cond ? true : false` is simply `cond`.
                ("true", "false") => kind_at(builder, condition),
                // `cond ? false : true` is `!cond`: the comparison is inverted
                // when it has an opposite, and parenthesized otherwise so a
                // compound condition cannot be re-associated by precedence.
                ("false", "true") => match kind_at(builder, condition) {
                    Some(AstNodeKind::Binary {
                        left,
                        operator,
                        right,
                    }) => negate_compare(&operator).map(|flipped| AstNodeKind::Binary {
                        left,
                        operator: flipped.to_string(),
                        right,
                    }),
                    // The condition is already a negation, so negating it again
                    // would print `!(!x)` for what the source wrote as `x`
                    // (JLS 15.15.6).
                    Some(AstNodeKind::Unary {
                        operator,
                        prefix: true,
                        operand,
                    }) if operator == "!" => kind_at(builder, operand),
                    Some(_) => {
                        let guarded = builder.push(
                            AstNodeKind::Parenthesized(condition),
                            AstNodeStatus::Complete,
                            AstProvenance::synthetic(),
                        );
                        Some(AstNodeKind::Unary {
                            operator: "!".to_string(),
                            prefix: true,
                            operand: guarded,
                        })
                    }
                    None => None,
                },
                _ => None,
            }
        }
        LiteralRewrite::Arms(arms) => {
            for arm in arms {
                booleanize(builder, arm);
            }
            None
        }
    };
    let Some(kind) = replacement else { return };
    if let Some(target) = builder
        .nodes
        .iter_mut()
        .find(|candidate| candidate.header.node_id == node)
    {
        target.kind = kind;
    }
}

/// Renders a `char` literal with the escapes JLS §3.10.5 requires.
fn char_literal(character: char) -> String {
    let body = match character {
        '\'' => "\\'".to_string(),
        '\\' => "\\\\".to_string(),
        '\n' => "\\n".to_string(),
        '\r' => "\\r".to_string(),
        '\t' => "\\t".to_string(),
        '\u{8}' => "\\b".to_string(),
        '\u{c}' => "\\f".to_string(),
        other if (other as u32) < 0x20 || (other as u32) > 0x7e => {
            format!("\\u{:04x}", other as u32)
        }
        other => other.to_string(),
    };
    format!("'{body}'")
}

/// Renders a Java string literal, escaping what JLS §3.10.6 requires so the
/// generated source re-parses to the same value.
fn java_string_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            control if (control as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// A5：类型引用投影。
fn build_type_ref(builder: &mut Builder, ty: &JavaTypeRef) -> AstNodeId {
    // Every type the unit writes by name has to be reachable there, so the
    // qualified name is collected on the way to the node (§8, JRX-M4-009 P2).
    builder.needs_type(ty);
    let (kind, status) = match ty.resolution {
        super::model::TypeResolutionStatus::Unknown => {
            (AstNodeKind::UnknownType, AstNodeStatus::Partial)
        }
        _ => {
            let name = ty.display_name.clone().unwrap_or_else(|| "?".to_string());
            (
                named_type_kind(builder, &name),
                status_from_confidence(ty.confidence),
            )
        }
    };
    builder.push(kind, status, AstProvenance::synthetic())
}

/// 由类型文本选择具名/原始类型节点。
///
/// The bracket count is read off the name, not assumed to be one: a
/// `byte[][]` field that lost its second dimension renders as a legal but
/// different type.
fn named_type_kind(builder: &mut Builder, name: &str) -> AstNodeKind {
    // Whatever this text spells is written in the unit, generics and qualifiers
    // included, so it is the evidence an imported name is checked against (§8.3).
    builder.spell(name);
    const PRIMITIVES: [&str; 8] = [
        "boolean", "byte", "char", "short", "int", "long", "float", "double",
    ];
    let (base, dimensions) = split_array_type_name(name);
    if PRIMITIVES.contains(&base) && dimensions == 0 {
        return AstNodeKind::PrimitiveType(base.to_string());
    }
    if dimensions > 0 {
        let element_kind = named_type_kind(builder, base);
        let element_id = builder.push(
            element_kind,
            AstNodeStatus::Complete,
            AstProvenance::synthetic(),
        );
        let dimensions = u32::try_from(dimensions).unwrap_or(u32::MAX);
        return AstNodeKind::ArrayType {
            element: element_id,
            dimensions,
        };
    }
    AstNodeKind::NamedType(name.to_string())
}

/// The formal type parameters a declaration writes, spelled for the import plan.
///
/// `<V extends Comparable<V>>` is the one place a bound can appear, and it comes
/// from the signature rather than from a type node, so the word and the qualified
/// name have to be recorded together (§5.5, §8.3).
fn spelled_formal_type_parameters(
    builder: &mut Builder,
    signature: Option<&super::model::SignatureFacts>,
) -> Vec<String> {
    let written = signature
        .and_then(|facts| super::model::formal_type_parameter_display(&facts.text))
        .unwrap_or_default();
    for text in &written {
        builder.spell(text);
    }
    written
}

/// Splits a source type spelling into its base name and bracket count.
fn split_array_type_name(name: &str) -> (&str, usize) {
    let mut dimensions = 0usize;
    let mut rest = name;
    while let Some(stripped) = rest.strip_suffix("[]") {
        rest = stripped;
        dimensions += 1;
    }
    (rest, dimensions)
}

/// 由语句状态映射节点状态。
fn status_from_node(status: SemanticNodeStatus) -> AstNodeStatus {
    match status {
        SemanticNodeStatus::Complete => AstNodeStatus::Complete,
        SemanticNodeStatus::Partial => AstNodeStatus::Partial,
        SemanticNodeStatus::Approximate => AstNodeStatus::Approximate,
        SemanticNodeStatus::Unsupported => AstNodeStatus::Unsupported,
        SemanticNodeStatus::Invalid => AstNodeStatus::Invalid,
    }
}

fn status_from_confidence(confidence: SemanticConfidence) -> AstNodeStatus {
    match confidence {
        SemanticConfidence::Certain | SemanticConfidence::High => AstNodeStatus::Complete,
        SemanticConfidence::Medium => AstNodeStatus::Approximate,
        SemanticConfidence::Low => AstNodeStatus::Partial,
        SemanticConfidence::Unknown => AstNodeStatus::Partial,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf_node(allocator: &mut NodeIdAllocator, kind: AstNodeKind) -> AstNode {
        AstNode {
            header: AstNodeHeader {
                node_id: allocator.allocate(),
                provenance: AstProvenance::synthetic(),
                confidence: SemanticConfidence::High,
                status: AstNodeStatus::Complete,
            },
            kind,
        }
    }

    fn ast_with(nodes: Vec<AstNode>, units: Vec<AstNodeId>) -> JavaAst {
        JavaAst {
            ast_id: JavaAstId("ast:Test".to_string()),
            language_version: super::super::exception::JavaLanguageVersion::Java8,
            nodes,
            compilation_units: units,
            symbol_table: JavaSymbolTable::default(),
            source_map: JavaAstSourceMap::default(),
            diagnostics: Vec::new(),
            status: JavaAstStatus::Complete,
        }
    }

    fn test_builder() -> Builder {
        Builder {
            allocator: NodeIdAllocator::default(),
            nodes: Vec::new(),
            symbols: Vec::new(),
            symbol_allocator: 0,
            status: JavaAstStatus::Complete,
            diagnostics: Vec::new(),
            method_id: None,
            class_name: None,
            class_tail: None,
            return_is_boolean: false,
            declaring: None,
            candidates: BTreeMap::new(),
            signature_names: BTreeMap::new(),
            spelled: BTreeMap::new(),
            retiring: BTreeSet::new(),
            delegation_links: 0,
            inner_links: BTreeMap::new(),
            anonymous_links: BTreeMap::new(),
            anonymous: BTreeMap::new(),
            anonymous_used: BTreeSet::new(),
            captures: BTreeSet::new(),
            links: BTreeSet::new(),
            accessors: BTreeMap::new(),
            unit: 0,
        }
    }

    fn put(builder: &mut Builder, kind: AstNodeKind) -> AstNodeId {
        builder.push(kind, AstNodeStatus::Complete, AstProvenance::synthetic())
    }

    /// The bare `this`, which is what the model carries for an implicit receiver.
    fn this_node() -> AstNodeKind {
        AstNodeKind::This { qualifier: None }
    }

    fn literal(builder: &mut Builder, text: &str) -> AstNodeId {
        put(
            builder,
            AstNodeKind::Literal(LiteralPayload {
                text: text.to_string(),
            }),
        )
    }

    fn read(builder: &mut Builder, text: &str) -> AstNodeId {
        put(
            builder,
            AstNodeKind::Name(NamePayload {
                name: text.to_string(),
                symbol: None,
            }),
        )
    }

    /// `new int[size]`. Every call mints its own element and creation node, which
    /// is what the projection does when one unnamed value is read twice (§9.3).
    fn sized(builder: &mut Builder, size: &str) -> AstNodeId {
        let element = named_type_kind(builder, "int");
        let element = put(builder, element);
        let len = literal(builder, size);
        put(
            builder,
            AstNodeKind::NewArray {
                element,
                dimensions: vec![len],
                empty_dimensions: 0,
                initializer: Vec::new(),
            },
        )
    }

    /// `new int[size][index] = value;`, the statement one `dup`/`iconst`/`xastore`
    /// triple turns into when nothing names the array it fills.
    fn store(builder: &mut Builder, size: &str, index: &str, value: AstNodeId) -> AstNodeId {
        let creation = sized(builder, size);
        let at = literal(builder, index);
        let target = put(
            builder,
            AstNodeKind::ArrayAccess {
                array: creation,
                index: at,
            },
        );
        let assign = put(
            builder,
            AstNodeKind::Assignment {
                target,
                operator: "=".to_string(),
                value,
            },
        );
        put(builder, AstNodeKind::ExpressionStatement(assign))
    }

    /// A call whose arguments are the given expressions.
    fn call(builder: &mut Builder, name: &str, arguments: Vec<AstNodeId>) -> AstNodeId {
        put(
            builder,
            AstNodeKind::MethodInvocation(MethodInvocationPayload {
                receiver: None,
                qualifier: Some("Target".to_string()),
                name: name.to_string(),
                arguments,
            }),
        )
    }

    /// The creation `node` states, whatever expression it sits in.
    fn creation_of(builder: &Builder, node: AstNodeId) -> Option<AstNodeKind> {
        let mut stack = vec![node];
        while let Some(id) = stack.pop() {
            let at = node_slot(builder, id)?;
            if let AstNodeKind::NewArray { .. } = &at.kind {
                return Some(at.kind.clone());
            }
            stack.extend(referenced_children(&at.kind));
        }
        None
    }

    /// `this.name`, the shape the projection gives every field of the running
    /// instance because `aload_0` states the receiver whether the source did or not.
    fn field(builder: &mut Builder, receiver: AstNodeId, name: &str) -> AstNodeId {
        put(
            builder,
            AstNodeKind::FieldAccess {
                receiver: Some(receiver),
                name: name.to_string(),
                is_super: false,
            },
        )
    }

    /// The receiver one field access still carries.
    fn receiver_of(builder: &Builder, node: AstNodeId) -> Option<AstNodeId> {
        match &node_slot(builder, node)?.kind {
            AstNodeKind::FieldAccess { receiver, .. } => *receiver,
            other => panic!("a field access was rewritten into {other:?}"),
        }
    }

    /// `String name = "x";` - a declaration the pass only has to take the name from.
    fn local(builder: &mut Builder, name: &str) -> AstNodeId {
        let declared_type = named_type_kind(builder, "String");
        let declared_type = put(builder, declared_type);
        let initializer = literal(builder, "\"x\"");
        put(
            builder,
            AstNodeKind::LocalVariableDeclaration(LocalVariablePayload {
                declared_type,
                declarators: vec![VariableDeclarator {
                    name: name.to_string(),
                    initializer: Some(initializer),
                }],
            }),
        )
    }

    /// `{ statements }`.
    fn guarded(builder: &mut Builder, statements: Vec<AstNodeId>) -> AstNodeId {
        put(builder, AstNodeKind::Block(statements))
    }

    /// `if (1) { …then } else { …arm }`.
    fn if_else(builder: &mut Builder, then: AstNodeId, arm: AstNodeId) -> AstNodeId {
        let condition = literal(builder, "1");
        put(
            builder,
            AstNodeKind::If {
                condition,
                then,
                else_branch: Some(arm),
            },
        )
    }

    /// The else one test still carries.
    fn else_of(builder: &Builder, node: AstNodeId) -> Option<AstNodeId> {
        match &node_slot(builder, node)?.kind {
            AstNodeKind::If { else_branch, .. } => *else_branch,
            other => panic!("a test was rewritten into {other:?}"),
        }
    }

    /// One statement that runs on into the next.
    fn run(builder: &mut Builder, text: &str) -> AstNodeId {
        let expression = literal(builder, text);
        put(builder, AstNodeKind::ExpressionStatement(expression))
    }

    #[test]
    fn node_id_allocator_is_unique_and_monotonic() {
        let mut allocator = NodeIdAllocator::default();
        assert_eq!(allocator.allocate(), AstNodeId(0));
        assert_eq!(allocator.allocate(), AstNodeId(1));
        assert_eq!(allocator.count(), 2);
    }

    #[test]
    fn builder_aggregates_status_to_the_worst_node() {
        let mut builder = test_builder();
        builder.push(
            AstNodeKind::EmptyStatement,
            AstNodeStatus::Complete,
            AstProvenance::synthetic(),
        );
        assert_eq!(builder.status, JavaAstStatus::Complete);
        builder.unknown_expr("missing");
        assert_eq!(
            builder.status,
            JavaAstStatus::Partial,
            "an Unknown child must not be masked by a Complete root"
        );
        assert_eq!(builder.nodes.len(), 2);
    }

    #[test]
    fn referenced_children_lists_direct_ids() {
        let block = AstNodeKind::Block(vec![AstNodeId(3), AstNodeId(4)]);
        assert_eq!(
            referenced_children(&block),
            vec![AstNodeId(3), AstNodeId(4)]
        );
        let leaf = AstNodeKind::EmptyStatement;
        assert!(referenced_children(&leaf).is_empty());
        let method = AstNodeKind::Method(MethodPayload {
            formal_type_parameters: Vec::new(),
            name: "m".to_string(),
            method_id: JavaMethodId::build("method", &["Test", "m", "()V"]),
            return_type: None,
            parameters: vec![AstNodeId(7)],
            thrown: Vec::new(),
            modifiers: JavaModifierSet::default(),
            body: Some(AstNodeId(9)),
            is_varargs: false,
            annotations: Vec::new(),
        });
        assert_eq!(
            referenced_children(&method),
            vec![AstNodeId(7), AstNodeId(9)]
        );
    }

    #[test]
    fn validator_reports_missing_compilation_unit() {
        let ast = ast_with(Vec::new(), Vec::new());
        let result = AstValidator::new(&ast).validate();
        assert_eq!(result.status, AstValidationStatus::Invalid);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.category == AstValidationCode::CompilationUnit)
        );
    }

    #[test]
    fn validator_detects_dangling_child_reference() {
        let mut allocator = NodeIdAllocator::default();
        // A block that references node id 99 which is not in the arena.
        let mut nodes = Vec::new();
        let bad = AstNode {
            header: AstNodeHeader {
                node_id: allocator.allocate(),
                provenance: AstProvenance::synthetic(),
                confidence: SemanticConfidence::High,
                status: AstNodeStatus::Complete,
            },
            kind: AstNodeKind::Block(vec![AstNodeId(99)]),
        };
        let root = AstNodeId(0);
        nodes.push(bad);
        let _ = leaf_node(&mut allocator, AstNodeKind::EmptyStatement);
        let ast = ast_with(nodes, vec![root]);
        let result = AstValidator::new(&ast).validate();
        assert_eq!(result.status, AstValidationStatus::Invalid);
        assert!(
            result
                .errors
                .iter()
                .any(|issue| issue.category == AstValidationCode::Symbol)
        );
    }

    #[test]
    fn validator_flags_unknown_nodes_as_warnings_not_errors() {
        let mut allocator = NodeIdAllocator::default();
        let unknown = AstNode {
            header: AstNodeHeader {
                node_id: allocator.allocate(),
                provenance: AstProvenance::synthetic(),
                confidence: SemanticConfidence::Unknown,
                status: AstNodeStatus::Partial,
            },
            kind: AstNodeKind::UnknownExpression("opaque invoke".to_string()),
        };
        let ast = ast_with(vec![unknown], vec![AstNodeId(0)]);
        let result = AstValidator::new(&ast).validate();
        assert!(
            result.errors.is_empty(),
            "Unknown is a legal node (ADR-076)"
        );
        assert!(
            result
                .warnings
                .iter()
                .any(|issue| issue.category == AstValidationCode::Provenance)
        );
    }

    #[test]
    fn status_mappings_are_consistent() {
        assert_eq!(
            status_from_node(SemanticNodeStatus::Approximate),
            AstNodeStatus::Approximate
        );
        assert_eq!(
            status_from_node(SemanticNodeStatus::Invalid),
            AstNodeStatus::Invalid
        );
        assert_eq!(
            status_from_confidence(SemanticConfidence::Certain),
            AstNodeStatus::Complete
        );
        assert_eq!(
            status_from_confidence(SemanticConfidence::Medium),
            AstNodeStatus::Approximate
        );
        assert_eq!(
            JavaAstStatus::worst(JavaAstStatus::Complete, JavaAstStatus::Unsupported),
            JavaAstStatus::Unsupported
        );
    }

    #[test]
    fn primitive_and_array_types_are_classified() {
        let mut builder = test_builder();
        assert!(matches!(
            named_type_kind(&mut builder, "int"),
            AstNodeKind::PrimitiveType(_)
        ));
        assert!(matches!(
            named_type_kind(&mut builder, "java/lang/String"),
            AstNodeKind::NamedType(_)
        ));
        assert!(matches!(
            named_type_kind(&mut builder, "int[]"),
            AstNodeKind::ArrayType { .. }
        ));
        // The count is not always one: a `byte[][]` that renders as `byte[]`
        // compiles and quietly changes the declared type.
        let AstNodeKind::ArrayType { dimensions, .. } = named_type_kind(&mut builder, "byte[][]")
        else {
            panic!("a bracketed name is an array type");
        };
        assert_eq!(dimensions, 2, "`byte[][]` must keep both dimensions");
    }

    /// The collected qualified names only become compilable Java once they are
    /// planned: an outer type reached through two of its members is still one
    /// line, `java.lang` and the unit's own package need none, a class of the
    /// default package cannot be imported at all, and two packages that compete
    /// for one simple name are dropped with a diagnostic instead of guessed
    /// at (§8, JRX-M4-009 P3-P4).
    #[test]
    fn import_plan_merges_nesting_and_drops_conflicts() {
        fn lines(builder: &Builder, ids: &[AstNodeId]) -> Vec<String> {
            ids.iter()
                .filter_map(|id| {
                    let at = usize::try_from(id.0).expect("node id fits usize");
                    match &builder.nodes[at].kind {
                        AstNodeKind::Import(name) => Some(name.clone()),
                        _ => None,
                    }
                })
                .collect()
        }

        let mut builder = test_builder();
        builder.needs_binary("java.util.Map");
        builder.needs_binary("java.util.Map$Entry");
        builder.needs_binary("java.util.List");
        builder.needs_binary("java.lang.String");
        builder.needs_binary("com.foo.Helper");
        builder.needs_binary("Loose");
        let ids = builder.take_imports(Some("com.foo"), 0);
        assert_eq!(
            lines(&builder, &ids),
            vec!["java.util.List", "java.util.Map"],
            "one sorted line per outer type, own package and java.lang excluded"
        );
        assert!(
            builder.diagnostics.is_empty(),
            "Map and Map.Entry name one type, not a conflict: {:?}",
            builder.diagnostics
        );
        assert!(
            builder.take_imports(Some("com.foo"), 0).is_empty(),
            "a unit's plan is consumed once, so a second file cannot inherit it"
        );

        // A `Signature` states more than the declaration spells: the return type
        // `CompletableFuture<List<AdminItem>>` renders as `CompletableFuture`, and
        // an import for a type argument the output never wrote is a line the
        // author did not have (§8.3).
        let signature = crate::recovery::model::SignatureFacts::parse(
            "()Ljava/util/concurrent/CompletableFuture<Ljava/util/List<Lio/x/AdminItem;>;>;",
        );
        builder.needs_signature(Some(&signature));
        builder.spell("CompletableFuture<List<String>>");
        let ids = builder.take_imports(None, 0);
        assert_eq!(
            lines(&builder, &ids),
            vec!["java.util.List", "java.util.concurrent.CompletableFuture"],
            "only the spelled type arguments of a signature may be imported"
        );

        builder.needs_binary("io.a.Logger");
        builder.needs_binary("io.b.Logger");
        assert!(
            builder.take_imports(None, 0).is_empty(),
            "importing either spelling makes the other an unknown symbol"
        );
        assert_eq!(builder.diagnostics.len(), 1);
        assert_eq!(builder.diagnostics[0].code, codes::RCV_GEN_003);
    }

    /// A lambda body is a statement's grandchild, not a member of the level that
    /// holds the call, and `nested_scopes` deliberately does not list it - the
    /// declaration hoist walks that same list, and a hoist may not move a
    /// declaration across a boundary the enclosing method's run order does not
    /// control. javac seeds an array literal inside a body the same way it seeds
    /// one anywhere else, so the fold has to reach the body on its own.
    #[test]
    fn a_seed_written_in_a_lambda_body_folds_inside_that_body() {
        let mut builder = test_builder();
        let a = read(&mut builder, "a");
        let b = read(&mut builder, "b");
        let stores = vec![
            store(&mut builder, "2", "0", a),
            store(&mut builder, "2", "1", b),
        ];
        let host = sized(&mut builder, "2");
        let invoked = call(&mut builder, "asList", vec![host]);
        let read_back = put(&mut builder, AstNodeKind::ExpressionStatement(invoked));
        let mut statements = stores;
        statements.push(read_back);
        let body = put(&mut builder, AstNodeKind::Block(statements));
        let lambda = put(
            &mut builder,
            AstNodeKind::Lambda {
                parameters: Vec::new(),
                body,
            },
        );
        let outer = call(&mut builder, "submit", vec![lambda]);
        let outer_stmt = put(&mut builder, AstNodeKind::ExpressionStatement(outer));
        let root = put(&mut builder, AstNodeKind::Block(vec![outer_stmt]));

        fold_array_seeds(&mut builder, root);

        let AstNodeKind::Block(children) = &node_slot(&builder, body).unwrap().kind else {
            panic!("a lambda body is a block")
        };
        assert_eq!(
            children.len(),
            1,
            "the two stores belong to the literal, not to the body"
        );
        // The element node is the host's own, so only the fields the fold rewrites
        // are compared: no dimension expression, one trailing `[]`, both values.
        match creation_of(&builder, body) {
            Some(AstNodeKind::NewArray {
                dimensions,
                empty_dimensions,
                initializer,
                ..
            }) => {
                assert!(
                    dimensions.is_empty(),
                    "`new int[] {{ a, b }}` states its length through its elements"
                );
                assert_eq!(empty_dimensions, 1, "the creation keeps one bracket");
                assert_eq!(
                    initializer,
                    vec![a, b],
                    "the stores land in the array the call reads"
                );
            }
            other => panic!("the reading statement should carry a creation, got {other:?}"),
        }
        assert_eq!(
            node_slot(&builder, root)
                .map(|slot| referenced_children(&slot.kind).len())
                .unwrap_or_default(),
            1,
            "the enclosing level is left as it was"
        );
    }

    /// Two creations of one shape in the reading statement make the run's target a
    /// coin toss, and a wrong guess silently moves the elements to the other array.
    /// The stores stay published, which is unfaithful but never wrong.
    #[test]
    fn a_run_with_two_possible_hosts_is_not_folded() {
        let mut builder = test_builder();
        let a = read(&mut builder, "a");
        let b = read(&mut builder, "b");
        let stores = vec![
            store(&mut builder, "2", "0", a),
            store(&mut builder, "2", "1", b),
        ];
        let first = sized(&mut builder, "2");
        let second = sized(&mut builder, "2");
        let invoked = call(&mut builder, "equals", vec![first, second]);
        let consumer = put(&mut builder, AstNodeKind::ExpressionStatement(invoked));
        let mut statements = stores;
        statements.push(consumer);
        let root = put(&mut builder, AstNodeKind::Block(statements));

        fold_array_seeds(&mut builder, root);

        let AstNodeKind::Block(children) = &node_slot(&builder, root).unwrap().kind else {
            panic!("the level is a block")
        };
        assert_eq!(
            children.len(),
            3,
            "an undecided run publishes its stores instead of guessing a home"
        );
        for creation in [first, second] {
            match creation_of(&builder, creation) {
                Some(AstNodeKind::NewArray {
                    dimensions,
                    empty_dimensions,
                    initializer,
                    ..
                }) => {
                    assert_eq!(dimensions.len(), 1, "the size stays stated");
                    assert_eq!(empty_dimensions, 0, "the bracket stays inside the size");
                    assert!(
                        initializer.is_empty(),
                        "neither creation may take the elements on a guess"
                    );
                }
                other => panic!("a creation was rewritten into {other:?}"),
            }
        }
    }

    /// A simple name resolves to a variable before it resolves to a field, and only
    /// where no variable carries the name is `this.` the noise the source never
    /// wrote (JLS 6.5.2, 6.5.6.1). The scope is the whole method rather than the
    /// point of the read, so a local declared below still keeps the qualifier.
    #[test]
    fn a_read_nothing_shadows_loses_the_receiver_a_write_keeps() {
        let mut builder = test_builder();
        let this_ = put(&mut builder, this_node());

        // `this.tenant = seed;` - no variable is named `tenant`, but a write is the
        // one place the qualifier is not free.
        let written = field(&mut builder, this_, "tenant");
        let seed = read(&mut builder, "seed");
        let assign = put(
            &mut builder,
            AstNodeKind::Assignment {
                target: written,
                operator: "=".to_string(),
                value: seed,
            },
        );
        let write_stmt = put(&mut builder, AstNodeKind::ExpressionStatement(assign));

        // `return this.limit;` - no formal, no local, no reason to say `this`.
        let read_back = field(&mut builder, this_, "limit");
        let returned = put(
            &mut builder,
            AstNodeKind::Return {
                value: Some(read_back),
            },
        );

        let declared = local(&mut builder, "other");

        // `return this.other;` - the local comes after the read in the run order and
        // is out of scope where the read sits, yet counting it is what keeps a wrong
        // answer impossible.
        let shadowed = field(&mut builder, this_, "other");
        let shadowed_stmt = put(
            &mut builder,
            AstNodeKind::Return {
                value: Some(shadowed),
            },
        );
        let named = field(&mut builder, this_, "name");
        let second = put(&mut builder, AstNodeKind::Return { value: Some(named) });

        let root = put(
            &mut builder,
            AstNodeKind::Block(vec![write_stmt, returned, declared, shadowed_stmt, second]),
        );
        let formal = put(
            &mut builder,
            AstNodeKind::Parameter(ParameterPayload {
                name: Some("name".to_string()),
                parameter_type: seed,
                modifiers: JavaModifierSet::default(),
                position: 0,
            }),
        );

        drop_redundant_this(&mut builder, root, &[formal]);

        assert!(
            receiver_of(&builder, written).is_some(),
            "a field write keeps the receiver that tells it from a local assignment"
        );
        assert_eq!(
            receiver_of(&builder, read_back),
            None,
            "`limit` is no variable of this method, so the read is the name Java resolves"
        );
        assert!(
            receiver_of(&builder, shadowed).is_some(),
            "a local declared below the read still hides the field in this analysis"
        );
        assert!(
            receiver_of(&builder, named).is_some(),
            "a formal of the same name obscures the field wherever it is read"
        );
    }

    /// A qualified `this` is the one receiver that carries meaning of its own: it names the
    /// instance the source had to spell out because a member here obscures the outer one
    /// (JLS 6.5.2, 15.8.4). Collapsing it to the bare name would read a different field.
    #[test]
    fn a_named_instance_is_never_read_as_the_implicit_one() {
        let mut builder = test_builder();
        let outer = put(
            &mut builder,
            AstNodeKind::This {
                qualifier: Some("Outer".to_string()),
            },
        );
        let read_back = field(&mut builder, outer, "limit");
        let returned = put(
            &mut builder,
            AstNodeKind::Return {
                value: Some(read_back),
            },
        );
        let root = put(&mut builder, AstNodeKind::Block(vec![returned]));

        drop_redundant_this(&mut builder, root, &[]);

        assert!(
            receiver_of(&builder, read_back).is_some(),
            "`Outer.this.limit` is not the bare `limit` a source would have written"
        );
    }

    /// A lambda formal is a variable of the code written in the lambda body, and the
    /// body is reached through an expression rather than through a scope the walk
    /// descends by default. Missing it would print `state` where the body means the
    /// field and reads the parameter.
    #[test]
    fn a_lambda_formal_obscures_the_field_it_is_named_after() {
        let mut builder = test_builder();
        let this_ = put(&mut builder, this_node());
        let hidden = field(&mut builder, this_, "state");
        let used = put(
            &mut builder,
            AstNodeKind::Return {
                value: Some(hidden),
            },
        );
        let body = put(&mut builder, AstNodeKind::Block(vec![used]));
        let lambda = put(
            &mut builder,
            AstNodeKind::Lambda {
                parameters: vec!["state".to_string()],
                body,
            },
        );
        let free = field(&mut builder, this_, "tenant");
        let second = put(&mut builder, AstNodeKind::Return { value: Some(free) });
        let invoked = call(&mut builder, "forEach", vec![lambda]);
        let call_stmt = put(&mut builder, AstNodeKind::ExpressionStatement(invoked));
        let root = put(&mut builder, AstNodeKind::Block(vec![call_stmt, second]));

        drop_redundant_this(&mut builder, root, &[]);

        assert!(
            receiver_of(&builder, hidden).is_some(),
            "inside the body `state` is the formal, and the field needs its receiver"
        );
        assert_eq!(
            receiver_of(&builder, free),
            None,
            "one shadowing name in a lambda does not qualify every field of the method"
        );
    }

    /// An arm that leaves ends the run, so the else it guards is the statement after
    /// the test - and splicing it moves no code around (JLS 14.21).
    #[test]
    fn an_arm_that_leaves_gives_up_its_else() {
        let mut builder = test_builder();
        let escaped = put(&mut builder, AstNodeKind::Return { value: None });
        let then = guarded(&mut builder, vec![escaped]);
        let first = run(&mut builder, "1");
        let second = run(&mut builder, "2");
        let arm = guarded(&mut builder, vec![first, second]);
        let test = if_else(&mut builder, then, arm);
        let trailing = run(&mut builder, "3");
        let root = guarded(&mut builder, vec![test, trailing]);

        fold_array_seeds(&mut builder, root);

        assert_eq!(
            else_of(&builder, test),
            None,
            "the fall-through is unreachable"
        );
        assert_eq!(
            level_members(&builder, root),
            Some(vec![test, first, second, trailing]),
            "the arm's statements follow the test in the order the run reaches them"
        );
    }

    /// The other half: a test that can fall through has an else that means
    /// something, and retiring it would run the arm on the path the test took.
    #[test]
    fn an_arm_that_falls_through_keeps_its_else() {
        let mut builder = test_builder();
        let counted = local(&mut builder, "counted");
        let then = guarded(&mut builder, vec![counted]);
        let arm_stmt = run(&mut builder, "2");
        let arm = guarded(&mut builder, vec![arm_stmt]);
        let test = if_else(&mut builder, then, arm);
        let root = guarded(&mut builder, vec![test]);

        fold_array_seeds(&mut builder, root);

        assert_eq!(
            else_of(&builder, test),
            Some(arm),
            "control reaches the else from the then arm, so it is a branch and not a sequel"
        );
        assert_eq!(
            level_members(&builder, root),
            Some(vec![test]),
            "nothing was spliced out of a live else"
        );
    }

    /// A splice moves the arm's declarations into the enclosing block, and a second
    /// `int x` in one block is a compile error however far apart the two sit
    /// (JLS 6.4). The else stays, which is unfaithful but never wrong.
    #[test]
    fn an_else_redeclaring_the_level_is_not_spliced() {
        let mut builder = test_builder();
        let escaped = put(&mut builder, AstNodeKind::Return { value: None });
        let then = guarded(&mut builder, vec![escaped]);
        let clash = local(&mut builder, "other");
        let arm = guarded(&mut builder, vec![clash]);
        let test = if_else(&mut builder, then, arm);
        let level_local = local(&mut builder, "other");
        let root = guarded(&mut builder, vec![level_local, test]);

        fold_array_seeds(&mut builder, root);

        assert_eq!(
            else_of(&builder, test),
            Some(arm),
            "`other` is already declared by this block, so the arm cannot join it"
        );
        assert_eq!(
            level_members(&builder, root),
            Some(vec![level_local, test]),
            "the level kept its two statements"
        );
    }

    /// `super(arguments...)` as a statement, the shape an inserted delegation takes.
    fn delegation(builder: &mut Builder, arguments: Vec<AstNodeId>) -> AstNodeId {
        let receiver = put(builder, AstNodeKind::Super);
        let call = put(
            builder,
            AstNodeKind::MethodInvocation(MethodInvocationPayload {
                receiver: Some(receiver),
                qualifier: None,
                name: String::new(),
                arguments,
            }),
        );
        put(builder, AstNodeKind::ExpressionStatement(call))
    }

    /// One statement holding a literal, to stand as whatever follows the call.
    fn statement(builder: &mut Builder, text: &str) -> AstNodeId {
        let value = literal(builder, text);
        put(builder, AstNodeKind::ExpressionStatement(value))
    }

    #[test]
    fn a_bare_delegation_the_compiler_inserted_leaves_the_body() {
        let mut builder = test_builder();
        let kept = statement(&mut builder, "1");
        let leading = delegation(&mut builder, Vec::new());
        let body = put(&mut builder, AstNodeKind::Block(vec![leading, kept]));
        strip_inserted_super_call(&mut builder, Some(body), false);
        assert_eq!(
            level_members(&builder, body),
            Some(vec![kept]),
            "JLS 8.8.7.1 puts a bare super() there whatever the source wrote"
        );
    }

    #[test]
    fn a_delegation_the_author_gave_arguments_keeps_its_place() {
        let mut builder = test_builder();
        let key = literal(&mut builder, "\"k\"");
        let leading = delegation(&mut builder, vec![key]);
        let kept = statement(&mut builder, "1");
        let body = put(&mut builder, AstNodeKind::Block(vec![leading, kept]));
        strip_inserted_super_call(&mut builder, Some(body), false);
        assert_eq!(
            level_members(&builder, body),
            Some(vec![leading, kept]),
            "super(key) names a constructor only the source could have chosen"
        );
    }

    #[test]
    fn an_enum_delegation_goes_even_with_the_pair_it_carries() {
        let mut builder = test_builder();
        let name = literal(&mut builder, "\"A\"");
        let ordinal = literal(&mut builder, "0");
        let leading = delegation(&mut builder, vec![name, ordinal]);
        let kept = statement(&mut builder, "1");
        let body = put(&mut builder, AstNodeKind::Block(vec![leading, kept]));
        strip_inserted_super_call(&mut builder, Some(body), true);
        assert_eq!(
            level_members(&builder, body),
            Some(vec![kept]),
            "JLS 8.9.3 forbids any superclass call in an enum constructor"
        );
    }
}
