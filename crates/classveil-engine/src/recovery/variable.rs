//! JRX-M4-007：Variable & Scope Recovery（M4-F）。
//!
//! 把 M3 的 SSA/def-use/类型传播结果、M1 的 `LocalVariableTable`/
//! `LocalVariableTypeTable` 调试元数据与 M4-004/005/006 已恢复的语句/结构
//! 联合，恢复 Java 的局部变量、参数与其作用域（[`JavaVariable`] +
//! [`super::model::JavaScopeSemantic`]）。遵循冻结决策 10 与 ADR-061..070：
//! 变量身份优先于命名；区分 Slot、SSA Value 与 Java 变量；同一 Slot 的
//! 不相交生命周期不得误合并；类型取 TypePropagation/调试签名为唯一依据、
//! Unknown 不猜测；命名优先级 调试元数据 > 合成 `local{slot}`；
//! 作用域由 Java 结构推导（LVT offset 区间不直接当 Scope）；声明放置遵守
//! definite assignment，不可证则保留 Partial。
//!
//! 身份经 [`SemanticIdBuilder::variable_id`] / [`SemanticIdBuilder::scope_id`]
//! 生成，确定性（冻结决策 2、5）。

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::classfile::descriptor::{BaseType, FieldType, parse_method_descriptor};

use super::adapter::{MethodIR, MethodSemanticInput};
use super::expression::ExpressionGraph;
use super::limits::CancellationToken;
use super::model::identity::{
    JavaExpressionId, JavaMethodId, JavaScopeId, JavaVariableId, SemanticIdBuilder,
};
use super::model::provenance::{
    SemanticConfidence, SemanticOrigin, SemanticUncertainty, SourceOrigin,
};
use super::model::semantics::{JavaScopeSemantic, ScopeKind};
use super::model::source_type_name;
use super::model::types::{JavaTypeRef, TypeOrigin, TypeResolutionStatus};
use super::statement::StatementRecoveryResult;
use super::{
    RecoveryBudget, RecoveryDiagnostic, RecoveryLimits, RecoveryOutcome, RecoveryStage,
    RecoveryStatistics, RecoveryStatus, codes,
};

/// 每个变量记账的近似字节成本，与其它阶段一致。
const VARIABLE_COST_BYTES: u64 = 128;

// ---------------------------------------------------------------------------
// 输入完整性与状态（§4.2、§15.3）
// ---------------------------------------------------------------------------

/// 适配输入对变量恢复的完整度（§4.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VariableRecoveryInputStatus {
    /// 输入齐备且自洽。
    Complete,
    /// 可运行，但至少一个输入不完整。
    Partial,
    /// 不允许恢复。
    Unsupported,
    /// 输入互相矛盾。
    Invalid,
}

impl VariableRecoveryInputStatus {
    /// 对一个适配方法分类。
    pub fn classify(input: &MethodSemanticInput, statements: &StatementRecoveryResult) -> Self {
        if !input.body_allowed() {
            return if input.consumption.accepts_body() {
                Self::Invalid
            } else {
                Self::Unsupported
            };
        }
        if input.ir.is_none() {
            return Self::Invalid;
        }
        if statements.status == super::statement::StatementRecoveryStatus::Failed {
            return Self::Invalid;
        }
        // 参数恢复只需要 descriptor；局部变量恢复需要调试元数据或 SSA。
        if parse_method_descriptor(&input.method_descriptor).is_err() {
            return Self::Invalid;
        }
        if input.ssa.is_none() || input.def_use.is_none() {
            return Self::Invalid;
        }
        if input.debug_variables.is_empty() {
            // 无 LVT：局部变量名/生命周期只能近似；仍可恢复参数。
            return Self::Partial;
        }
        Self::Complete
    }

    /// 阶段是否可运行。
    pub fn is_usable(self) -> bool {
        matches!(self, Self::Complete | Self::Partial)
    }
}

/// 变量恢复阶段状态（§15.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum VariableRecoveryStatus {
    /// 变量身份、类型、命名、作用域全部恢复。
    #[default]
    Complete,
    /// 部分变量不完整。
    Partial,
    /// 命名或部分类型依赖推断。
    Approximate,
    /// 命中不支持的变量形态。
    Unsupported,
    /// 恢复失败。
    Failed,
}

impl VariableRecoveryStatus {
    fn rank(self) -> u8 {
        match self {
            Self::Complete => 0,
            Self::Approximate => 1,
            Self::Partial => 2,
            Self::Unsupported => 3,
            Self::Failed => 4,
        }
    }

    /// 二者中更差者，与其它 M4 阶段一致。
    pub fn worst(self, other: Self) -> Self {
        if other.rank() >= self.rank() {
            other
        } else {
            self
        }
    }

    /// 映射到子系统聚合状态。
    pub fn to_recovery_status(self) -> RecoveryStatus {
        match self {
            Self::Complete => RecoveryStatus::Complete,
            Self::Approximate => RecoveryStatus::Approximate,
            Self::Partial => RecoveryStatus::Partial,
            Self::Unsupported => RecoveryStatus::Unsupported,
            Self::Failed => RecoveryStatus::Failed,
        }
    }

    /// 报告用稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::Approximate => "approximate",
            Self::Unsupported => "unsupported",
            Self::Failed => "failed",
        }
    }
}

// ---------------------------------------------------------------------------
// 变量身份模型（§6）
// ---------------------------------------------------------------------------

/// 变量角色（§6.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VariableRole {
    /// 实例方法参数（含 `this`）。
    InstanceParameter,
    /// 静态方法参数。
    StaticParameter,
    /// 普通局部变量。
    Local,
    /// 循环变量。
    LoopVariable,
    /// catch 参数。
    CatchParameter,
    /// 资源变量。
    ResourceVariable,
    /// 增强 for 变量。
    EnhancedForVariable,
    /// 模式变量。
    PatternVariable,
    /// 合成变量。
    Synthetic,
    /// 编译器临时变量。
    CompilerTemporary,
    /// 未能判定。
    Unknown,
}

impl VariableRole {
    /// 报告用稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::InstanceParameter => "instance-parameter",
            Self::StaticParameter => "static-parameter",
            Self::Local => "local",
            Self::LoopVariable => "loop-variable",
            Self::CatchParameter => "catch-parameter",
            Self::ResourceVariable => "resource-variable",
            Self::EnhancedForVariable => "enhanced-for-variable",
            Self::PatternVariable => "pattern-variable",
            Self::Synthetic => "synthetic",
            Self::CompilerTemporary => "compiler-temporary",
            Self::Unknown => "unknown",
        }
    }

    /// 是否为参数角色。
    pub fn is_parameter(self) -> bool {
        matches!(self, Self::InstanceParameter | Self::StaticParameter)
    }
}

/// Slot 生命周期片段（§6.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LocalSlotBinding {
    /// Local slot 索引。
    pub slot_index: u16,
    /// 生命周期起点（含）。
    pub start_offset: u32,
    /// 生命周期终点（不含）。
    pub end_offset: u32,
    /// Slot 宽度类别（category-2 占两槽）。
    pub wide: bool,
    /// 来源置信度。
    pub confidence: SemanticConfidence,
}

/// 变量命名来源（§11.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum NameOrigin {
    /// `LocalVariableTable` / `LocalVariableTypeTable`。
    DebugMetadata,
    /// 合成名 `local{slot}`（读侧只能看到 slot，见
    /// `expression::synthetic_local_name`）。
    Synthetic,
    /// 尚无名称。
    Unknown,
}

impl NameOrigin {
    /// 报告用稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::DebugMetadata => "debug-metadata",
            Self::Synthetic => "synthetic",
            Self::Unknown => "unknown",
        }
    }
}

/// 变量定义（§6.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaVariableDefinition {
    /// 定义所在语句。
    pub statement_id: Option<JavaStatementLocal>,
    /// 定义 bytecode 偏移。
    pub bytecode_offset: Option<u32>,
    /// 绑定的 slot 生命周期。
    pub slot_binding: Option<LocalSlotBinding>,
    /// 定义种类。
    pub definition_kind: VariableDefinitionKind,
}

/// 定义种类（§6.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VariableDefinitionKind {
    /// 参数。
    Parameter,
    /// 初始化。
    Initialization,
    /// 赋值。
    Assignment,
    /// Phi 汇合。
    PhiMerge,
    /// catch 绑定。
    CatchBinding,
    /// 资源初始化。
    ResourceInitialization,
    /// 合成。
    Synthetic,
    /// 未知。
    Unknown,
}

/// 语句 id 的本地别名（避免与 model 的语句 id 类型混淆）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaStatementLocal(pub String);

/// 变量元数据（§4.3、§11.2）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VariableMetadata {
    /// 名称来源。
    pub name_origin: NameOrigin,
    /// 是否带泛型 `Signature`。
    pub has_generic_signature: bool,
    /// 定型所用的 `LocalVariableTypeTable` 签名文本（§4.6）。
    pub generic_signature: Option<String>,
}

/// 一个 Java 变量（§6.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaVariable {
    /// 稳定身份。
    pub variable_id: JavaVariableId,
    /// 恢复的名称；未解析时为 `None`。
    pub name: Option<String>,
    /// 变量类型（绝不猜测）。
    pub variable_type: JavaTypeRef,
    /// 角色。
    pub role: VariableRole,
    /// 作用域。
    pub scope: Option<JavaScopeId>,
    /// Slot 生命周期片段。
    pub slot_bindings: Vec<LocalSlotBinding>,
    /// 变量定义。
    pub definitions: Vec<JavaVariableDefinition>,
    /// 元数据。
    pub metadata: VariableMetadata,
    /// 置信度。
    pub confidence: SemanticConfidence,
    /// 恢复状态。
    pub status: VariableRecoveryStatus,
    /// 来源。
    pub provenance: SemanticOrigin,
    /// 局部不确定性。
    pub uncertainty: Vec<SemanticUncertainty>,
}

/// 读写绑定（§15.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VariableBinding {
    /// 被绑定的表达式。
    pub expression_id: JavaExpressionId,
    /// 绑定的变量。
    pub variable_id: JavaVariableId,
    /// 绑定种类。
    pub binding_kind: VariableBindingKind,
    /// 置信度。
    pub confidence: SemanticConfidence,
}

/// 绑定种类（§15.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VariableBindingKind {
    /// 读。
    Read,
    /// 写。
    Write,
    /// 读写。
    ReadWrite,
    /// Lambda 捕获。
    Capture,
    /// 参数。
    Parameter,
    /// catch 绑定。
    CatchBinding,
    /// 资源绑定。
    ResourceBinding,
    /// 模式绑定。
    PatternBinding,
}

// ---------------------------------------------------------------------------
// 阶段契约（§17）
// ---------------------------------------------------------------------------

/// 调优开关（§17.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VariableRecoveryOptions {
    /// 是否使用调试名。
    pub use_debug_names: bool,
    /// 是否启用语义命名。
    pub enable_semantic_naming: bool,
    /// 是否启用作用域推断。
    pub enable_scope_inference: bool,
    /// 是否启用声明放置。
    pub enable_declaration_placement: bool,
    /// 是否启用 Lambda 捕获恢复。
    pub enable_lambda_capture_recovery: bool,
    /// 是否启用模式变量恢复。
    pub enable_pattern_variable_recovery: bool,
    /// 目标语言版本。
    pub target_java_version: super::exception::JavaLanguageVersion,
    /// 最大变量数。
    pub max_variable_count: usize,
    /// 最大作用域深度。
    pub max_scope_depth: usize,
}

impl Default for VariableRecoveryOptions {
    fn default() -> Self {
        Self {
            use_debug_names: true,
            enable_semantic_naming: true,
            enable_scope_inference: true,
            enable_declaration_placement: true,
            // P2：lambda/pattern 需要专用结构协同（ADR-069），V1 保留框架。
            enable_lambda_capture_recovery: false,
            enable_pattern_variable_recovery: false,
            target_java_version: super::exception::JavaLanguageVersion::Java8,
            max_variable_count: 4096,
            max_scope_depth: 32,
        }
    }
}

/// 一次阶段请求（§17.1）。
///
/// §17.1 以分离引用列出各输入；引擎冻结输入记录（frozen plan decision 1）
/// 已通过 [`MethodSemanticInput`] 携带 descriptor/调试元数据/SSA/def-use/
/// 类型结果，因此这里沿用与其它 M4 阶段一致的形态。
#[derive(Debug)]
pub struct VariableRecoveryRequest<'a> {
    /// 适配的 M3 产物（§4.1）。
    pub input: &'a MethodSemanticInput,
    /// M4-004 的语句结构。
    pub statements: &'a StatementRecoveryResult,
    /// 表达式图（绑定读写表达式）。
    pub graph: &'a ExpressionGraph,
    /// 调优开关。
    pub options: VariableRecoveryOptions,
    /// 资源上限。
    pub limits: RecoveryLimits,
    /// 计费。
    pub budget: &'a mut RecoveryBudget,
    /// 协作式取消。
    pub cancellation: CancellationToken,
}

/// 阶段结果（§15.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VariableRecoveryResult {
    /// 方法身份。
    pub method_id: JavaMethodId,
    /// 恢复的变量。
    pub variables: Vec<JavaVariable>,
    /// 作用域树。
    pub scopes: Vec<JavaScopeSemantic>,
    /// 读写绑定。
    pub bindings: Vec<VariableBinding>,
    /// 阶段状态（§15.3）。
    pub status: VariableRecoveryStatus,
    /// 验证结果（§16.3）。
    pub validation: VariableValidationResult,
    /// 发现（§16）。
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// 阶段入口 trait（§17.3）。
pub trait VariableScopeRecoveryEngine {
    /// 恢复一个方法的变量与作用域。
    fn recover(
        &self,
        request: VariableRecoveryRequest<'_>,
    ) -> RecoveryOutcome<VariableRecoveryResult>;
}

/// V1 引擎。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultVariableRecovery;

impl VariableScopeRecoveryEngine for DefaultVariableRecovery {
    fn recover(
        &self,
        request: VariableRecoveryRequest<'_>,
    ) -> RecoveryOutcome<VariableRecoveryResult> {
        recover_variables(request)
    }
}

/// builder 记账，发布前。
#[derive(Default)]
pub(crate) struct Built {
    variables: Vec<JavaVariable>,
    scopes: Vec<JavaScopeSemantic>,
    bindings: Vec<VariableBinding>,
    status: VariableRecoveryStatus,
    stop: Option<String>,
    cancelled: bool,
    diagnostics: Vec<RecoveryDiagnostic>,
}

impl Built {
    fn degrade(&mut self, status: VariableRecoveryStatus) {
        self.status = VariableRecoveryStatus::worst(self.status, status);
    }

    fn finding(&mut self, severity: FindingSeverity, code: &'static str, message: String) {
        let diagnostic = match severity {
            FindingSeverity::Warning => {
                RecoveryDiagnostic::warning(RecoveryStage::Variable, code, message)
            }
            FindingSeverity::Info => {
                RecoveryDiagnostic::info(RecoveryStage::Variable, code, message)
            }
        };
        self.diagnostics.push(diagnostic);
    }
}

/// builder 严重程度；完整性错误归 validator。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindingSeverity {
    Warning,
    Info,
}

// ---------------------------------------------------------------------------
// Validator（§16）
// ---------------------------------------------------------------------------

/// 验证发现类别（§16.1 十三类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum VariableValidationCode {
    /// 参数与 descriptor。
    Parameter,
    /// Slot 生命周期。
    SlotBinding,
    /// 变量身份。
    Identity,
    /// SSA Value 归组。
    SsaGrouping,
    /// 变量类型。
    Type,
    /// 变量名称。
    Name,
    /// 作用域。
    Scope,
    /// 声明位置。
    Declaration,
    /// 确定赋值。
    DefiniteAssignment,
    /// Lambda 捕获。
    Capture,
    /// 特殊变量。
    SpecialVariable,
    /// 读写绑定。
    Binding,
    /// 来源。
    Provenance,
}

impl VariableValidationCode {
    /// 稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::Parameter => "parameter",
            Self::SlotBinding => "slot-binding",
            Self::Identity => "identity",
            Self::SsaGrouping => "ssa-grouping",
            Self::Type => "type",
            Self::Name => "name",
            Self::Scope => "scope",
            Self::Declaration => "declaration",
            Self::DefiniteAssignment => "definite-assignment",
            Self::Capture => "capture",
            Self::SpecialVariable => "special-variable",
            Self::Binding => "binding",
            Self::Provenance => "provenance",
        }
    }

    /// 该发现暴露的诊断码。
    pub fn diagnostic_code(self) -> &'static str {
        match self {
            Self::Parameter => codes::RCV_VAR_001,
            Self::SlotBinding => codes::RCV_VAR_002,
            Self::Identity => codes::RCV_VAR_003,
            Self::SsaGrouping => codes::RCV_VAR_004,
            Self::Type => codes::RCV_VAR_005,
            Self::Name => codes::RCV_VAR_006,
            Self::Scope => codes::RCV_VAR_007,
            Self::Declaration => codes::RCV_VAR_008,
            Self::DefiniteAssignment => codes::RCV_VAR_009,
            Self::Capture => codes::RCV_VAR_010,
            Self::SpecialVariable | Self::Binding | Self::Provenance => codes::RCV_VAR_011,
        }
    }
}

/// 一条验证发现（§16.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VariableValidationIssue {
    /// 类别。
    pub category: VariableValidationCode,
    /// 细节。
    pub message: String,
}

/// 验证结果状态（§16.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum VariableValidationStatus {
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

/// 验证聚合结果（§16.3）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VariableValidationResult {
    /// 状态。
    pub status: VariableValidationStatus,
    /// 错误。
    pub errors: Vec<VariableValidationIssue>,
    /// 告警。
    pub warnings: Vec<VariableValidationIssue>,
}

/// 变量模型验证器（§16）。
pub(crate) struct VariableValidator<'a> {
    built: &'a Built,
    input: &'a MethodSemanticInput,
}

impl<'a> VariableValidator<'a> {
    /// 构造。
    pub(crate) fn new(built: &'a Built, input: &'a MethodSemanticInput) -> Self {
        Self { built, input }
    }

    /// 逐维度验证（§16.1、§16.2）。
    pub(crate) fn validate(&self) -> VariableValidationResult {
        let mut result = VariableValidationResult::default();
        let ids: BTreeSet<String> = self
            .built
            .variables
            .iter()
            .map(|v| v.variable_id.as_str().to_string())
            .collect();
        if ids.len() != self.built.variables.len() {
            result.errors.push(vissue(
                VariableValidationCode::Identity,
                "two variables share one identity (invariant 1, ADR-062)",
            ));
        }
        let scope_ids: BTreeSet<&JavaScopeId> =
            self.built.scopes.iter().map(|s| &s.scope_id).collect();

        // 不变量 1/2：参数数量与 descriptor 一致。
        let descriptor = parse_method_descriptor(&self.input.method_descriptor);
        if let Ok(descriptor) = descriptor {
            let expected = descriptor.parameters.len() + usize::from(!self.input.method_is_static);
            let parameters = self
                .built
                .variables
                .iter()
                .filter(|v| v.role.is_parameter())
                .count();
            if parameters != expected {
                result.errors.push(vissue(
                    VariableValidationCode::Parameter,
                    format!("recovered {parameters} parameters but the descriptor declares {expected} (AC-001)"),
                ));
            }
        }

        for variable in &self.built.variables {
            if !variable.variable_id.is_well_formed() {
                result.errors.push(vissue(
                    VariableValidationCode::Identity,
                    format!("variable identity {} is malformed", variable.variable_id),
                ));
            }
            // 不变量 7：变量归属的 scope 必须存在。
            if let Some(scope) = variable
                .scope
                .as_ref()
                .filter(|scope| !scope_ids.contains(*scope))
            {
                result.errors.push(vissue(
                    VariableValidationCode::Scope,
                    format!(
                        "variable {} references an unpublished scope {scope}",
                        variable.variable_id
                    ),
                ));
            }
            // 不变量 4：同一 slot 的重叠生命周期不得属于同一变量误合并。
            let mut bindings: Vec<&LocalSlotBinding> = variable.slot_bindings.iter().collect();
            bindings.sort_by_key(|b| b.start_offset);
            for pair in bindings.windows(2) {
                if pair[1].start_offset < pair[0].end_offset {
                    result.warnings.push(vissue(
                        VariableValidationCode::SlotBinding,
                        format!(
                            "variable {} has overlapping slot ranges [{},{})/[{},{})",
                            variable.variable_id,
                            pair[0].start_offset,
                            pair[0].end_offset,
                            pair[1].start_offset,
                            pair[1].end_offset
                        ),
                    ));
                }
            }
            // 不变量 6：类型不得在无证据时猜测（Unknown 不能是 Complete/Proven）。
            if matches!(
                variable.variable_type.resolution,
                TypeResolutionStatus::Unknown
            ) && variable.confidence == SemanticConfidence::Certain
            {
                result.errors.push(vissue(
                    VariableValidationCode::Type,
                    format!(
                        "variable {} has an unknown type but Proven confidence (§15.4)",
                        variable.variable_id
                    ),
                ));
            }
            if !variable.provenance.has_sources() {
                result.errors.push(vissue(
                    VariableValidationCode::Provenance,
                    format!(
                        "variable {} has no provenance (invariant 14)",
                        variable.variable_id
                    ),
                ));
            }
            if self.options_require_name_absence(variable) {
                result.warnings.push(vissue(
                    VariableValidationCode::Name,
                    format!(
                        "variable {} has no recovered name (§11.3)",
                        variable.variable_id
                    ),
                ));
            }
        }

        result.status = if !result.errors.is_empty() {
            VariableValidationStatus::Invalid
        } else if !result.warnings.is_empty() {
            VariableValidationStatus::ValidWithWarnings
        } else {
            VariableValidationStatus::Valid
        };
        result
    }

    fn options_require_name_absence(&self, variable: &JavaVariable) -> bool {
        variable.name.is_none() && matches!(variable.role, VariableRole::Local)
    }
}

fn vissue(category: VariableValidationCode, message: impl Into<String>) -> VariableValidationIssue {
    VariableValidationIssue {
        category,
        message: message.into(),
    }
}

// ---------------------------------------------------------------------------
// 恢复运行（§5.3 V0-V9）
// ---------------------------------------------------------------------------

/// 一个方法的变量恢复运行。
struct VariableRun<'a> {
    input: &'a MethodSemanticInput,
    ir: &'a MethodIR,
    options: &'a VariableRecoveryOptions,
    cancellation: CancellationToken,
}

impl<'a> VariableRun<'a> {
    fn new(
        input: &'a MethodSemanticInput,
        ir: &'a MethodIR,
        options: &'a VariableRecoveryOptions,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            input,
            ir,
            options,
            cancellation,
        }
    }

    /// 恢复参数与局部变量，构建作用域树。
    fn build(&self, budget: &mut RecoveryBudget) -> Built {
        let mut built = Built::default();
        let ctx = context_of(self.input);
        // V-scope：方法作用域为根。
        let method_scope = SemanticIdBuilder::scope_id(ctx, "method", "body");
        built.scopes.push(JavaScopeSemantic {
            scope_id: method_scope.clone(),
            parent_scope: None,
            declarations: Vec::new(),
            children: Vec::new(),
            scope_kind: ScopeKind::Method,
        });

        // V1/V2：参数（descriptor 驱动，与调试元数据无关，AC-001）。
        self.recover_parameters(&mut built, budget, ctx, &method_scope);

        // V3-V8：局部变量（LVT 驱动）；无 LVT 时降级 Partial。
        if self.input.debug_variables.is_empty() {
            built.degrade(VariableRecoveryStatus::Partial);
            built.finding(
                FindingSeverity::Warning,
                codes::RCV_VAR_006,
                format!(
                    "{} has no LocalVariableTable; local variables are left unrecovered (§11.1, AC-021)",
                    self.input.method_label
                ),
            );
        } else {
            self.recover_locals(&mut built, budget, ctx, &method_scope);
        }
        built
    }

    /// 参数恢复：`this`（实例）+ descriptor 参数，含 category-2 双槽（§7）。
    fn recover_parameters(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        ctx: &str,
        method_scope: &JavaScopeId,
    ) {
        let Ok(descriptor) = parse_method_descriptor(&self.input.method_descriptor) else {
            return;
        };
        let mut slot: u16 = if self.input.method_is_static { 0 } else { 1 };
        if !self.input.method_is_static {
            // `this` 占 slot 0。
            if self.can_add(built, budget) {
                let binding = LocalSlotBinding {
                    slot_index: 0,
                    start_offset: 0,
                    end_offset: self.ir.cfg.code_length(),
                    wide: false,
                    confidence: SemanticConfidence::High,
                };
                built.variables.push(JavaVariable {
                    variable_id: SemanticIdBuilder::variable_id(ctx, 0, 0),
                    name: Some("this".to_string()),
                    variable_type: JavaTypeRef::unknown(),
                    role: VariableRole::InstanceParameter,
                    scope: Some(method_scope.clone()),
                    slot_bindings: vec![binding],
                    definitions: vec![JavaVariableDefinition {
                        statement_id: None,
                        bytecode_offset: Some(0),
                        slot_binding: Some(binding),
                        definition_kind: VariableDefinitionKind::Parameter,
                    }],
                    metadata: VariableMetadata {
                        name_origin: NameOrigin::Synthetic,
                        has_generic_signature: false,
                        generic_signature: None,
                    },
                    confidence: SemanticConfidence::High,
                    status: VariableRecoveryStatus::Complete,
                    provenance: SemanticOrigin::from_analysis(vec![SourceOrigin::bytecode(0)]),
                    uncertainty: Vec::new(),
                });
            }
        }
        for parameter in &descriptor.parameters {
            if self.cancellation.is_cancelled() {
                built.cancelled = true;
                break;
            }
            if !self.can_add(built, budget) {
                break;
            }
            let wide = slot_width(parameter) == 2;
            let start = 0u32;
            let binding = LocalSlotBinding {
                slot_index: slot,
                start_offset: start,
                end_offset: self.ir.cfg.code_length(),
                wide,
                confidence: SemanticConfidence::Certain,
            };
            let name = self
                .input
                .debug_variables
                .iter()
                .find(|dv| dv.slot == slot && dv.start_offset == 0)
                .map(|dv| dv.name.clone())
                .unwrap_or_else(|| format!("arg{slot}"));
            let had_debug_name = self
                .input
                .debug_variables
                .iter()
                .any(|dv| dv.slot == slot && dv.start_offset == 0);
            let role = if self.input.method_is_static {
                VariableRole::StaticParameter
            } else {
                VariableRole::InstanceParameter
            };
            if !had_debug_name {
                built.degrade(VariableRecoveryStatus::Approximate);
                built.finding(
                    FindingSeverity::Info,
                    codes::RCV_VAR_006,
                    format!(
                        "the parameter at slot {slot} has no LocalVariableTable entry; a synthetic name was used (§11.3, AC-010)"
                    ),
                );
            }
            built.variables.push(JavaVariable {
                variable_id: SemanticIdBuilder::variable_id(ctx, slot, start),
                name: Some(name),
                variable_type: type_ref(parameter),
                role,
                scope: Some(method_scope.clone()),
                slot_bindings: vec![binding],
                definitions: vec![JavaVariableDefinition {
                    statement_id: None,
                    bytecode_offset: Some(0),
                    slot_binding: Some(binding),
                    definition_kind: VariableDefinitionKind::Parameter,
                }],
                metadata: VariableMetadata {
                    name_origin: if had_debug_name {
                        NameOrigin::DebugMetadata
                    } else {
                        NameOrigin::Synthetic
                    },
                    has_generic_signature: false,
                    generic_signature: None,
                },
                confidence: SemanticConfidence::Certain,
                status: VariableRecoveryStatus::Complete,
                provenance: SemanticOrigin::from_analysis(vec![SourceOrigin::bytecode(0)]),
                uncertainty: Vec::new(),
            });
            slot += if wide { 2 } else { 1 };
        }
    }

    /// 局部变量恢复：按 (slot, name) 聚合 LVT 生命周期片段（§6.5、§8）。
    fn recover_locals(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        ctx: &str,
        method_scope: &JavaScopeId,
    ) {
        // 分组：key = (slot, name)。不相交同名同 slot 片段合并为一个变量。
        let mut order: Vec<(u16, String)> = Vec::new();
        let mut groups: BTreeMap<(u16, String), Vec<&super::adapter::DebugVariableFact>> =
            BTreeMap::new();
        for fact in &self.input.debug_variables {
            let key = (fact.slot, fact.name.clone());
            if !groups.contains_key(&key) {
                order.push(key.clone());
            }
            groups.entry(key).or_default().push(fact);
        }
        for key in order {
            if self.cancellation.is_cancelled() {
                built.cancelled = true;
                break;
            }
            let Some(facts) = groups.get(&key) else {
                continue;
            };
            if !self.can_add(built, budget) {
                break;
            }
            let (slot, name) = key;
            let first_start = facts.iter().map(|f| f.start_offset).min().unwrap_or(0);
            let bindings: Vec<LocalSlotBinding> = facts
                .iter()
                .map(|f| LocalSlotBinding {
                    slot_index: f.slot,
                    start_offset: f.start_offset,
                    end_offset: f.start_offset.saturating_add(f.length),
                    wide: descriptor_is_wide(&f.descriptor),
                    confidence: SemanticConfidence::High,
                })
                .collect();
            // 与参数同 slot 且覆盖方法起始的 LVT 条目已在参数里给出，跳过重复。
            if built.variables.iter().any(|v| {
                v.slot_bindings
                    .first()
                    .is_some_and(|b| b.slot_index == slot)
                    && v.role.is_parameter()
                    && bindings.first().is_some_and(|b| b.start_offset == 0)
            }) {
                continue;
            }
            let descriptor = facts.first().map(|f| f.descriptor.as_str()).unwrap_or("");
            // The `LocalVariableTypeTable` row states the type the source
            // declared; the `LocalVariableTable` descriptor erases its arguments
            // (`List<String>` is `Ljava/util/List;`, JVMS 4.7.13/4.7.14). A
            // signature that parses completely is the declared type, spelled in
            // the scope of the declaring class; otherwise the erased one is kept,
            // never a guessed generic (§4.6).
            let own_tail = self
                .input
                .owner_class
                .rsplit('/')
                .next()
                .unwrap_or_default();
            let generic_fact = facts.iter().find(|fact| fact.from_type_table);
            let generic = generic_fact
                .and_then(|fact| super::model::signature_display_in(&fact.descriptor, own_tail));
            let variable_type = match &generic {
                Some(display) => JavaTypeRef::raw_fallback(display.clone()),
                None => type_ref_from_field_descriptor(descriptor),
            };
            let has_generic = generic_fact.is_some();
            let provenance = SemanticOrigin::from_analysis(vec![SourceOrigin::metadata(format!(
                "lvt:{slot}:{name}"
            ))]);
            built.variables.push(JavaVariable {
                variable_id: SemanticIdBuilder::variable_id(ctx, slot, first_start),
                name: Some(name),
                variable_type,
                role: VariableRole::Local,
                scope: Some(method_scope.clone()),
                slot_bindings: bindings.clone(),
                definitions: vec![JavaVariableDefinition {
                    statement_id: None,
                    bytecode_offset: Some(first_start),
                    slot_binding: bindings.first().copied(),
                    definition_kind: VariableDefinitionKind::Initialization,
                }],
                metadata: VariableMetadata {
                    name_origin: NameOrigin::DebugMetadata,
                    has_generic_signature: has_generic,
                    generic_signature: generic
                        .as_ref()
                        .and_then(|_| generic_fact.map(|fact| fact.descriptor.clone())),
                },
                confidence: if has_generic {
                    SemanticConfidence::High
                } else {
                    SemanticConfidence::Medium
                },
                status: VariableRecoveryStatus::Complete,
                provenance,
                uncertainty: Vec::new(),
            });
        }
    }

    /// 预算与计数门禁（§18）。
    fn can_add(&self, built: &mut Built, budget: &mut RecoveryBudget) -> bool {
        if built.variables.len() >= self.options.max_variable_count {
            if built.stop.is_none() {
                built.stop = Some("variable count budget exhausted".to_string());
                built.degrade(VariableRecoveryStatus::Partial);
                built.finding(
                    FindingSeverity::Warning,
                    codes::RCV_VAR_011,
                    "the variable-count budget was reached; remaining variables are left unpublished"
                        .to_string(),
                );
            }
            return false;
        }
        if budget.charge(VARIABLE_COST_BYTES).is_err() {
            if built.stop.is_none() {
                built.stop = Some("variable memory budget exhausted".to_string());
                built.degrade(VariableRecoveryStatus::Partial);
            }
            return false;
        }
        true
    }
}

// ---------------------------------------------------------------------------
// 入口（§17）
// ---------------------------------------------------------------------------

/// Gives a declaration the statement stage minted for an unnamed slot its
/// variable record.
///
/// javac's own temporaries - the array, length and counter of
/// `for (T x : arr)`, the `Iterator` of an enhanced for - live in slots no
/// `LocalVariableTable` row mentions. §9.3 still lets their first write stand
/// as a declaration, and the expression stage reads the slot under the name
/// `local{slot}`; without a variable record here the projector printed
/// `/*?*/ ? = coll.iterator();`, a line that declares nothing while the loop
/// head calls `coll.iterator()` again. The type comes from the stored value's
/// own conclusion; when that is Unknown the variable is left unrecorded rather
/// than given a guessed one (§11.1 "Unknown 不猜测").
fn mint_anonymous_slots(
    built: &mut Built,
    input: &MethodSemanticInput,
    ir: &MethodIR,
    statements: &StatementRecoveryResult,
    graph: &ExpressionGraph,
) {
    for candidate in &statements.declarations {
        let variable_id = candidate.variable_id.clone();
        if built
            .variables
            .iter()
            .any(|found| found.variable_id == variable_id)
        {
            continue;
        }
        let [slot] = candidate.local_slots.as_slice() else {
            continue;
        };
        // The store offset decides which name the slot carries here, so the
        // lifetime start has to be known before the slot is called anonymous.
        let start = candidate
            .statement
            .as_ref()
            .and_then(|statement_id| {
                statements
                    .statements
                    .iter()
                    .find(|statement| statement.statement_id == *statement_id)
            })
            .and_then(|statement| {
                statement
                    .origin
                    .sources
                    .iter()
                    .find_map(|source| match source {
                        SourceOrigin::BytecodeOffset { offset } => Some(*offset),
                        _ => None,
                    })
            })
            .unwrap_or(0);
        let Some(name) = super::expression::synthetic_local_name(input, *slot, start) else {
            continue;
        };
        // The candidate's own conclusion first, the stored value's type second;
        // both are evidence and neither is a guess (§11.1).
        let stored_node = candidate
            .initializer
            .as_ref()
            .and_then(|value| graph.node(value));
        let mut variable_type =
            if candidate.variable_type.resolution == TypeResolutionStatus::Unknown {
                stored_node
                    .map(|node| node.expression_type.clone())
                    .unwrap_or_else(JavaTypeRef::unknown)
            } else {
                candidate.variable_type.clone()
            };
        if variable_type.resolution == TypeResolutionStatus::Unknown {
            continue;
        }
        // A collection view's synthesized signature is the only statement of
        // the synthetic iterator's type - the source never named the slot, so
        // no debug row exists. The expression layer already spelled the type
        // from it; the signature text rides along for the import plan, which
        // cannot read qualified names off the rendered display (§4.6, §8.3).
        //
        // The expression layer only spells a view signature when every store
        // into the slot agrees on it (JLS 6.4), so a disagreed slot arrives
        // here with the erased type and nothing to ride along.
        let view_signature = stored_node.and_then(|node| node.generic_signature.clone());
        if let Some(signature) = &view_signature {
            let own_tail = input.owner_class.rsplit('/').next().unwrap_or_default();
            if let Some(display) = super::model::signature_display_in(signature, own_tail) {
                variable_type = JavaTypeRef::raw_fallback(display);
            }
        }
        let wide = variable_type
            .display_name
            .as_deref()
            .is_some_and(|text| text == "long" || text == "double");
        let binding = LocalSlotBinding {
            slot_index: *slot,
            start_offset: start,
            end_offset: ir.cfg.code_length(),
            wide,
            confidence: SemanticConfidence::Low,
        };
        built.variables.push(JavaVariable {
            variable_id,
            name: Some(name),
            variable_type,
            role: VariableRole::Local,
            scope: None,
            slot_bindings: vec![binding],
            definitions: vec![JavaVariableDefinition {
                statement_id: None,
                bytecode_offset: Some(start),
                slot_binding: Some(binding),
                definition_kind: VariableDefinitionKind::Initialization,
            }],
            metadata: VariableMetadata {
                name_origin: NameOrigin::Synthetic,
                has_generic_signature: view_signature.is_some(),
                generic_signature: view_signature,
            },
            confidence: SemanticConfidence::Low,
            status: VariableRecoveryStatus::Partial,
            provenance: SemanticOrigin::from_analysis(vec![SourceOrigin::bytecode(start)]),
            uncertainty: Vec::new(),
        });
    }
}

/// 恢复一个方法的变量与作用域（§5.3 V0-V9）。
pub fn recover_variables(
    request: VariableRecoveryRequest<'_>,
) -> RecoveryOutcome<VariableRecoveryResult> {
    let input = request.input;
    let statements = request.statements;
    let empty = RecoveryStatistics::default();
    let input_status = VariableRecoveryInputStatus::classify(input, statements);
    if input_status == VariableRecoveryInputStatus::Unsupported {
        return RecoveryOutcome::unsupported(
            RecoveryDiagnostic::new(
                RecoveryStage::Variable,
                codes::RCV_VAR_001,
                format!(
                    "variable recovery needs a lifted method body; {} does not provide one",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }
    let Some(ir) = input.ir.as_ref() else {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Variable,
                codes::RCV_VAR_001,
                format!(
                    "{} lacks IR for variable recovery (§4.2)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    };
    if input_status == VariableRecoveryInputStatus::Invalid || !input_status.is_usable() {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Variable,
                codes::RCV_VAR_001,
                format!(
                    "the input of {} is inconsistent for variable recovery (§4.2)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }

    let charged_before = request.budget.used();
    let run = VariableRun::new(input, ir, &request.options, request.cancellation.clone());
    let mut built = run.build(request.budget);
    mint_anonymous_slots(&mut built, input, ir, statements, request.graph);
    if input_status == VariableRecoveryInputStatus::Partial {
        built.degrade(VariableRecoveryStatus::Partial);
    }
    if built.cancelled || built.stop.is_some() {
        built.degrade(VariableRecoveryStatus::Partial);
    }
    let charged_bytes = request.budget.used().saturating_sub(charged_before);
    let cancelled = built.cancelled;
    let stage_status = built.status;
    let method_id = SemanticIdBuilder::method_id(
        &input.owner_class,
        &input.method_name,
        &input.method_descriptor,
    );

    let validation = VariableValidator::new(&built, input).validate();
    let label = input.method_label.clone();
    let mut diagnostics: Vec<RecoveryDiagnostic> = built
        .diagnostics
        .into_iter()
        .map(|item| item.with_method(label.clone()))
        .collect();
    for issue in &validation.errors {
        diagnostics.push(
            RecoveryDiagnostic::new(
                RecoveryStage::Variable,
                issue.category.diagnostic_code(),
                format!("[{}] {}", issue.category.tag(), issue.message),
            )
            .with_method(input.method_label.clone()),
        );
    }
    for issue in &validation.warnings {
        diagnostics.push(
            RecoveryDiagnostic::info(
                RecoveryStage::Variable,
                issue.category.diagnostic_code(),
                format!("[{}] {}", issue.category.tag(), issue.message),
            )
            .with_method(input.method_label.clone()),
        );
    }

    let statistics = RecoveryStatistics {
        statements: u32::try_from(built.variables.len()).unwrap_or(u32::MAX),
        charged_bytes,
        ..RecoveryStatistics::default()
    };

    let result = VariableRecoveryResult {
        method_id,
        variables: built.variables,
        scopes: built.scopes,
        bindings: built.bindings,
        status: stage_status,
        validation,
        diagnostics: diagnostics.clone(),
    };

    if cancelled {
        diagnostics.push(
            RecoveryDiagnostic::informational(
                RecoveryStatus::Cancelled,
                RecoveryStage::Cancellation,
                codes::RCV_CAN_001,
                "variable recovery stopped at a cancellation boundary; partial results preserved",
            )
            .with_method(input.method_label.clone()),
        );
        return RecoveryOutcome::with_status(
            RecoveryStatus::Cancelled,
            Some(result),
            diagnostics,
            statistics,
        );
    }
    if matches!(result.validation.status, VariableValidationStatus::Invalid) {
        return RecoveryOutcome::with_status(RecoveryStatus::Failed, None, diagnostics, statistics);
    }
    let run_status = stage_status.to_recovery_status();
    RecoveryOutcome::with_status(run_status, Some(result), diagnostics, statistics)
}

/// 方法身份上下文。
fn context_of(input: &MethodSemanticInput) -> &str {
    &input.method_context
}

/// Slot 宽度（category-2 long/double 占两槽，§7.4）。
fn slot_width(field: &FieldType) -> u16 {
    match field {
        FieldType::Base(BaseType::Long | BaseType::Double) => 2,
        _ => 1,
    }
}

/// 由 descriptor 文本判断 slot 是否双宽。
fn descriptor_is_wide(descriptor: &str) -> bool {
    matches!(crate::classfile::descriptor::parse_field_descriptor(descriptor), Ok(field)
        if slot_width(&field) == 2)
}

/// 由 `FieldType` 构造类型引用（erased，无泛型信息）。
fn type_ref(field: &FieldType) -> JavaTypeRef {
    let reference = JavaTypeRef::resolved(
        None,
        field_display(field),
        TypeOrigin::ClassDescriptor,
        TypeResolutionStatus::PartiallyResolved,
    );
    // The display name is the simple name the source wrote; the descriptor also
    // knows where the type lives, which is the only evidence import
    // reconstruction can use (JRX-M4-002 §4.4).
    match field_binary_name(field) {
        Some(binary) => reference.with_binary(binary),
        None => reference,
    }
}

/// 描述符中的对象类型限定名（基本类型与 `void` 无此信息）。
fn field_binary_name(field: &FieldType) -> Option<String> {
    match field {
        FieldType::Base(_) => None,
        FieldType::Object(name) => Some(crate::recovery::model::binary_name_of(name)),
        FieldType::Array(element) => field_binary_name(element),
    }
}

/// 由字段 descriptor 文本构造类型引用；解析失败记 Unknown（不猜测）。
fn type_ref_from_field_descriptor(descriptor: &str) -> JavaTypeRef {
    match parse_method_or_field(descriptor) {
        Some(field) => type_ref(&field),
        None => JavaTypeRef::unknown(),
    }
}

fn parse_method_or_field(descriptor: &str) -> Option<FieldType> {
    crate::classfile::descriptor::parse_field_descriptor(descriptor).ok()
}

/// 字段的源码级显示名。
fn field_display(field: &FieldType) -> String {
    match field {
        FieldType::Base(base) => base_name(*base).to_string(),
        FieldType::Object(name) => simple_name(name),
        FieldType::Array(element) => format!("{}[]", field_display(element)),
    }
}

fn base_name(base: BaseType) -> &'static str {
    match base {
        BaseType::Byte => "byte",
        BaseType::Char => "char",
        BaseType::Double => "double",
        BaseType::Float => "float",
        BaseType::Int => "int",
        BaseType::Long => "long",
        BaseType::Short => "short",
        BaseType::Boolean => "boolean",
    }
}

fn simple_name(binary: &str) -> String {
    // A descriptor gives the JVM binary name; the last slash-delimited segment
    // of a member type still carries its `$`. Source writes `Outer.Inner`, so the
    // identifier-form `$` is converted back, while javac's local/anonymous
    // encodings (`Outer$1`) are left untouched rather than invented (§4.4).
    let tail = binary.rsplit('/').next().unwrap_or(binary);
    source_type_name(tail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AnalysisStatus;
    use crate::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::recovery::adapter::adapt_method_analysis;
    use crate::recovery::expression::{ExpressionRecoveryRequest, recover_expressions};
    use crate::recovery::model::JavaTypeTable;
    use crate::recovery::statement::{StatementRecoveryRequest, recover_statements};

    /// One `LocalVariableTable` row to encode.
    struct LvtRow {
        name: &'static str,
        descriptor: &'static str,
        slot: u16,
        start: u16,
        length: u16,
    }

    /// Builds and analyzes a method, runs expression + statement stages.
    fn prepared(
        access: u16,
        descriptor: &str,
        body: &[u8],
        lvt: &[LvtRow],
    ) -> (
        MethodSemanticInput,
        ExpressionGraph,
        StatementRecoveryResult,
    ) {
        let mut builder = ClassBuilder::minimal();
        let lvt_name = builder.utf8("LocalVariableTable");
        let mut lvt_payload: Vec<u8> = Vec::new();
        if !lvt.is_empty() {
            lvt_payload.extend_from_slice(&(lvt.len() as u16).to_be_bytes());
            for row in lvt {
                let name_index = builder.utf8(row.name);
                let desc_index = builder.utf8(row.descriptor);
                lvt_payload.extend_from_slice(&row.start.to_be_bytes());
                lvt_payload.extend_from_slice(&row.length.to_be_bytes());
                lvt_payload.extend_from_slice(&name_index.to_be_bytes());
                lvt_payload.extend_from_slice(&desc_index.to_be_bytes());
                lvt_payload.extend_from_slice(&row.slot.to_be_bytes());
            }
        }
        let code_attributes: Vec<(u16, Vec<u8>)> = if lvt.is_empty() {
            Vec::new()
        } else {
            vec![(lvt_name, lvt_payload)]
        };
        builder.method(
            access,
            "m",
            descriptor,
            vec![(
                "Code".to_string(),
                code_payload(4, 8, body, &[], &code_attributes),
            )],
        );
        let bytes = builder.build();
        let class = ClassParser::parse(&bytes, &ParseOptions::default())
            .expect("fixture must parse")
            .class_file;
        let analysis =
            MethodAnalyzer::analyze_method(&class, &class.methods[0], &AnalysisOptions::default());
        assert!(
            matches!(
                analysis.status,
                AnalysisStatus::Complete | AnalysisStatus::Partial
            ),
            "fixture must analyze: {:?}",
            analysis.diagnostics
        );
        let input = adapt_method_analysis(&class, &class.methods[0], &analysis);
        let mut types = JavaTypeTable::default();
        let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
        let graph = recover_expressions(ExpressionRecoveryRequest {
            input: &input,
            types: &mut types,
            options: Default::default(),
            limits: RecoveryLimits::default(),
            budget: &mut budget,
            cancellation: CancellationToken::default(),
        })
        .result
        .expect("expression stage")
        .graph
        .expect("expression graph");
        let mut sb = RecoveryBudget::new(u64::from(u32::MAX));
        let outcome = recover_statements(StatementRecoveryRequest {
            input: &input,
            graph: &graph,
            options: Default::default(),
            limits: RecoveryLimits::default(),
            budget: &mut sb,
            cancellation: CancellationToken::default(),
        });
        let statements = outcome
            .result
            .unwrap_or_else(|| panic!("statement stage {:?}", outcome.diagnostics));
        (input, graph, statements)
    }

    fn recovered(
        input: &MethodSemanticInput,
        graph: &ExpressionGraph,
        statements: &StatementRecoveryResult,
    ) -> VariableRecoveryResult {
        let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
        let outcome = recover_variables(VariableRecoveryRequest {
            input,
            statements,
            graph,
            options: VariableRecoveryOptions::default(),
            limits: RecoveryLimits::default(),
            budget: &mut budget,
            cancellation: CancellationToken::default(),
        });
        outcome.result.unwrap_or_else(|| {
            panic!(
                "variable stage must produce a result: {:?} {:?}",
                outcome.status, outcome.diagnostics
            )
        })
    }

    fn parameters(result: &VariableRecoveryResult) -> Vec<(&JavaVariable, u16)> {
        result
            .variables
            .iter()
            .filter(|v| v.role.is_parameter())
            .map(|v| (v, v.slot_bindings[0].slot_index))
            .collect()
    }

    #[test]
    fn static_parameters_come_from_the_descriptor() {
        let (input, graph, statements) = prepared(0x0009, "(I)V", &[0xB1], &[]);
        let result = recovered(&input, &graph, &statements);
        let params = parameters(&result);
        assert_eq!(params.len(), 1, "one parameter (AC-001)");
        assert_eq!(params[0].1, 0, "static parameter starts at slot 0");
        assert_eq!(params[0].0.role, VariableRole::StaticParameter);
        assert_eq!(params[0].0.name.as_deref(), Some("arg0"));
        assert_eq!(
            result.status,
            VariableRecoveryStatus::Partial,
            "{:?}",
            result.diagnostics
        );
        assert_ne!(
            result.validation.status,
            VariableValidationStatus::Invalid,
            "errors={:?}",
            result.validation.errors
        );
    }

    #[test]
    fn instance_method_adds_this_at_slot_zero() {
        let (input, graph, statements) = prepared(0x0001, "(I)V", &[0xB1], &[]);
        let result = recovered(&input, &graph, &statements);
        let params = parameters(&result);
        assert_eq!(params.len(), 2, "this + one parameter");
        let this = result
            .variables
            .iter()
            .find(|v| v.name.as_deref() == Some("this"))
            .expect("this parameter");
        assert_eq!(this.slot_bindings[0].slot_index, 0);
        assert_eq!(this.role, VariableRole::InstanceParameter);
    }

    #[test]
    fn category_two_parameter_occupies_two_slots() {
        let (input, graph, statements) = prepared(0x0009, "(JI)V", &[0xB1], &[]);
        let result = recovered(&input, &graph, &statements);
        let params = parameters(&result);
        assert_eq!(params.len(), 2);
        let long = params
            .iter()
            .find(|(v, _)| v.slot_bindings[0].wide)
            .expect("a wide (category-2) parameter");
        assert_eq!(long.1, 0, "long at slot 0");
        let int = params
            .iter()
            .find(|(v, _)| !v.slot_bindings[0].wide)
            .expect("narrow parameter");
        assert_eq!(int.1, 2, "int lands at slot 2 after the long");
    }

    #[test]
    fn local_variable_from_debug_metadata() {
        let body = [0x10, 0x01, 0x3B, 0x1A, 0xAC];
        let lvt = [LvtRow {
            name: "x",
            descriptor: "I",
            slot: 0,
            start: 0,
            length: 5,
        }];
        let (input, graph, statements) = prepared(0x0009, "()I", &body, &lvt);
        assert!(
            !input.debug_variables.is_empty(),
            "adapter must surface the LocalVariableTable"
        );
        let result = recovered(&input, &graph, &statements);
        let local = result
            .variables
            .iter()
            .find(|v| v.role == VariableRole::Local && v.name.as_deref() == Some("x"))
            .expect("a local variable named x");
        assert_eq!(local.slot_bindings[0].slot_index, 0);
        assert_eq!(local.metadata.name_origin, NameOrigin::DebugMetadata);
        assert_eq!(local.variable_type.display_name.as_deref(), Some("int"));
    }

    #[test]
    fn slot_reuse_does_not_merge_distinct_ranges() {
        let body = [0x10, 0x01, 0x3C, 0x10, 0x02, 0x3C, 0x1B, 0xAC];
        let lvt = [
            LvtRow {
                name: "a",
                descriptor: "I",
                slot: 1,
                start: 0,
                length: 2,
            },
            LvtRow {
                name: "b",
                descriptor: "I",
                slot: 1,
                start: 4,
                length: 2,
            },
        ];
        let (input, graph, statements) = prepared(0x0009, "()I", &body, &lvt);
        let result = recovered(&input, &graph, &statements);
        let on_slot1: Vec<_> = result
            .variables
            .iter()
            .filter(|v| v.slot_bindings.iter().any(|b| b.slot_index == 1))
            .collect();
        assert_eq!(
            on_slot1.len(),
            2,
            "distinct names on the same slot stay separate variables (AC-005)"
        );
    }

    #[test]
    fn pure_helpers_are_deterministic() {
        assert_eq!(slot_width(&FieldType::Base(BaseType::Long)), 2);
        assert_eq!(slot_width(&FieldType::Base(BaseType::Int)), 1);
        assert_eq!(slot_width(&FieldType::Object("java/lang/String".into())), 1);
        assert!(descriptor_is_wide("J"));
        assert!(!descriptor_is_wide("I"));
        assert_eq!(base_name(BaseType::Boolean), "boolean");
        assert_eq!(simple_name("java/util/Map"), "Map");
        assert_eq!(field_display(&FieldType::Base(BaseType::Int)), "int");
        assert_eq!(VariableRole::LoopVariable.tag(), "loop-variable");
        assert!(VariableRole::StaticParameter.is_parameter());
        assert!(!VariableRole::Local.is_parameter());
        assert_eq!(
            VariableRecoveryStatus::worst(
                VariableRecoveryStatus::Approximate,
                VariableRecoveryStatus::Partial
            ),
            VariableRecoveryStatus::Partial
        );
    }
}
