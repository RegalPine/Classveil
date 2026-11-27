//! JRX-M4-006：Exception Structure Recovery（M4-E）。
//!
//! 把 M1 的 `exception_table`、M3 的异常 CFG 边与 handler 帧、M4-004 的语句
//! 结构联合恢复为 Java 的 try/catch/finally 语义结构（[`JavaExceptionStructure`]）。
//! 遵循冻结决策 9：Exception Table 不等同于 Java `try`；handler 顺序不可改变；
//! catch-all 不直接等于 finally；finally 采用多路径语义匹配；try-with-resources
//! 仅在能证明抑制语义时恢复；synchronized 独立识别；恢复失败允许局部降级，
//! 绝不虚构结构（§3、ADR-051..ADR-060）。
//!
//! 结构 id 复用 [`SemanticIdBuilder::control_id`]（kind 标签区分
//! `exc-region` / `exc-handler` / `exc-structure`），与 M4-005 的 `ctrl` id
//! 处于同一命名空间但按标签隔离，保证确定性（冻结决策 2、5）。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Serialize;

use super::adapter::{BasicBlockId, IrTerminator, MethodIR, MethodSemanticInput, ValueId};
use super::expression::ExpressionGraph;
use super::limits::CancellationToken;
use super::model::identity::{JavaControlId, JavaMethodId, JavaStatementId, SemanticIdBuilder};
use super::model::provenance::{
    SemanticNodeStatus, SemanticOrigin, SemanticUncertainty, SourceOrigin, UncertaintyReason,
};
use super::model::types::{JavaTypeRef, TypeOrigin, TypeResolutionStatus};
use super::statement::StatementRecoveryResult;
use super::{
    RecoveryBudget, RecoveryDiagnostic, RecoveryLimits, RecoveryOutcome, RecoveryStage,
    RecoveryStatistics, RecoveryStatus, codes,
};

/// Exception region identity（复用控制结构 id 命名空间，kind 标签隔离）。
pub type ExceptionRegionId = JavaControlId;
/// Handler identity。
pub type ExceptionHandlerId = JavaControlId;
/// Java 异常结构 identity。
pub type JavaExceptionStructureId = JavaControlId;
/// Exception table entry 在原表中的序号（保留原始顺序，§7.2 规则 7）。
pub type ExceptionTableEntryId = u32;

/// 每个区域记账的近似字节成本，与其它阶段一致。
const REGION_COST_BYTES: u64 = 256;

// ---------------------------------------------------------------------------
// 输入完整性与状态（§4.2、§16.3）
// ---------------------------------------------------------------------------

/// 适配输入对异常恢复的完整度（§4.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExceptionRecoveryInputStatus {
    /// 输入齐备且自洽。
    Complete,
    /// 可运行，但至少一个输入不完整（§4.2）。
    Partial,
    /// 该方法不允许恢复任何结构。
    Unsupported,
    /// 输入互相矛盾，禁止消费（§4.3）。
    Invalid,
}

impl ExceptionRecoveryInputStatus {
    /// 对一个适配方法分类。
    pub fn classify(input: &MethodSemanticInput, statements: &StatementRecoveryResult) -> Self {
        if !input.body_allowed() {
            return if input.consumption.accepts_body() {
                Self::Invalid
            } else {
                Self::Unsupported
            };
        }
        let Some(ir) = input.ir.as_ref() else {
            return Self::Invalid;
        };
        if statements.status == super::statement::StatementRecoveryStatus::Failed {
            return Self::Invalid;
        }
        // §4.2 规则 2：保护区间必须落在代码偏移范围内，handler 入口合法。
        let code_len = ir.cfg.code_length();
        for fact in &input.protected_regions {
            if fact.start_offset > fact.end_offset || fact.end_offset > code_len {
                return Self::Invalid;
            }
            if ir.cfg.block_at_offset(fact.handler_offset).is_none() {
                return Self::Invalid;
            }
        }
        // 有 exception table 时，SSA 与 dominance 是 handler/传播判断的前提。
        if !input.protected_regions.is_empty() && (input.ssa.is_none() || input.dominance.is_none())
        {
            return Self::Invalid;
        }
        if !ir.fully_lifted()
            || statements.status != super::statement::StatementRecoveryStatus::Complete
        {
            return Self::Partial;
        }
        Self::Complete
    }

    /// 阶段是否可运行。
    pub fn is_usable(self) -> bool {
        matches!(self, Self::Complete | Self::Partial)
    }
}

/// 异常恢复阶段状态（§16.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum ExceptionRecoveryStatus {
    /// 全部结构在支持范围内恢复。
    #[default]
    Complete,
    /// 部分结构未能恢复。
    Partial,
    /// 结果一部分依赖推断（如 finally 多路径匹配）。
    Approximate,
    /// 命中不支持的异常形态。
    Unsupported,
    /// 恢复自身失败。
    Failed,
}

impl ExceptionRecoveryStatus {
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

/// 区域状态（§6.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExceptionRegionStatus {
    /// 互不重叠的独立保护区。
    Valid,
    /// 被另一区域完全嵌套。
    Nested,
    /// 与其它区域部分交叠（不得解释为嵌套 try，§6.4）。
    Overlapping,
    /// 区域部分恢复。
    Partial,
    /// 不支持的异常形态。
    Unsupported,
    /// 已发布结构与输入矛盾。
    Invalid,
}

impl ExceptionRegionStatus {
    /// 报告用稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Nested => "nested",
            Self::Overlapping => "overlapping",
            Self::Partial => "partial",
            Self::Unsupported => "unsupported",
            Self::Invalid => "invalid",
        }
    }

    /// 父区域是否可将该子区域视为已定。
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Valid | Self::Nested | Self::Partial)
    }
}

/// Handler 分类（§8.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExceptionHandlerKind {
    /// 具类型 catch。
    TypedCatch,
    /// catch-all（不必然等于 finally，§8.4）。
    CatchAll,
    /// finally 候选（catch-all 且末尾重抛原异常）。
    FinallyCandidate,
    /// 资源清理候选（catch-all 且关闭/抑制模式，§12）。
    ResourceCleanupCandidate,
    /// 未能判定。
    Unknown,
}

impl ExceptionHandlerKind {
    /// 报告用稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::TypedCatch => "typed-catch",
            Self::CatchAll => "catch-all",
            Self::FinallyCandidate => "finally-candidate",
            Self::ResourceCleanupCandidate => "resource-cleanup-candidate",
            Self::Unknown => "unknown",
        }
    }

    /// 是否为具类型 catch（进入 Java `catch`）。
    pub fn is_catch(self) -> bool {
        matches!(self, Self::TypedCatch)
    }
}

/// Handler 恢复状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExceptionHandlerStatus {
    /// 完整恢复。
    Recovered,
    /// 依赖推断。
    Approximate,
    /// 未能解析边界，保留低层结构。
    Unresolved,
}

/// finally 的重抛行为（§10.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RethrowBehavior {
    /// 保存并原样重抛被捕获异常。
    RethrowOriginal,
    /// 包装后抛出（cause 关系，§13.2）。
    Wrap,
    /// 无重抛（纯正常清理）。
    None,
    /// 无法确定。
    Unknown,
}

impl RethrowBehavior {
    /// 报告用稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::RethrowOriginal => "rethrow-original",
            Self::Wrap => "wrap",
            Self::None => "none",
            Self::Unknown => "unknown",
        }
    }
}

/// 语言版本（用于 multi-catch / try-with-resources 的门禁，§9.4/§12.7）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum JavaLanguageVersion {
    /// Java 6 及更早。
    Java6,
    /// Java 7（multi-catch、try-with-resources）。
    Java7,
    /// Java 8。
    Java8,
    /// Java 9 及以上。
    Java9Plus,
}

impl JavaLanguageVersion {
    /// multi-catch 是否可用（§9.4 规则 4）。
    pub fn supports_multi_catch(self) -> bool {
        matches!(self, Self::Java7 | Self::Java8 | Self::Java9Plus)
    }

    /// try-with-resources 是否可用（§12.7）。
    pub fn supports_try_with_resources(self) -> bool {
        self.supports_multi_catch()
    }

    /// 由 class major 版本推断。
    pub fn from_major(major: u16) -> Self {
        match major {
            0..=50 => Self::Java6,
            51..=52 => Self::Java8,
            _ => Self::Java9Plus,
        }
    }
}

// ---------------------------------------------------------------------------
// 结构模型（§6、§9、§10、§12、§16）
// ---------------------------------------------------------------------------

/// 一个异常 handler（§6.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExceptionHandler {
    /// handler 身份。
    pub handler_id: ExceptionHandlerId,
    /// handler 入口块。
    pub handler_block: BasicBlockId,
    /// handler 入口偏移。
    pub handler_offset: u32,
    /// catch 类型；`None` 为 catch-all。
    pub catch_type: Option<JavaTypeRef>,
    /// 原始 exception table 顺序（§9.3、ADR-052）。
    pub exception_table_order: u32,
    /// 关联的保护区（多对多，§8.1）。
    pub protected_regions: Vec<ExceptionRegionId>,
    /// 被捕获的异常值（handler 帧栈顶，§8.5）。
    pub exception_value: Option<ValueId>,
    /// 分类（§8.2）。
    pub kind: ExceptionHandlerKind,
    /// 恢复状态。
    pub status: ExceptionHandlerStatus,
}

/// catch 候选（§9.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CatchCandidate {
    /// 来源 handler。
    pub handler_id: ExceptionHandlerId,
    /// 一个 handler 块上并列的多个异常类型（multi-catch，§9.4）。
    pub catch_types: Vec<JavaTypeRef>,
    /// 绑定的异常变量（延迟到 M4-007 命名，此处仅关联 SSA 值，§15）。
    pub exception_variable: Option<ValueId>,
    /// catch body 语句（§9.6 边界）。
    pub body: Vec<JavaStatementId>,
    /// 原始表顺序。
    pub table_order: u32,
    /// 节点状态。
    pub status: SemanticNodeStatus,
}

/// 清理路径（§10.4）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CleanupPath {
    /// 路径入口块。
    pub entry: BasicBlockId,
    /// 路径经过的块。
    pub blocks: Vec<BasicBlockId>,
    /// 出口块（若有）。
    pub exit: Option<BasicBlockId>,
    /// 出口种类。
    pub exit_kind: super::control_flow::RegionExitKind,
    /// 来源。
    pub provenance: SemanticOrigin,
}

/// finally 候选（§10.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FinallyCandidate {
    /// 所属保护区。
    pub protected_region: ExceptionRegionId,
    /// 正常退出清理路径。
    pub normal_cleanup_paths: Vec<CleanupPath>,
    /// 异常退出清理路径。
    pub exceptional_cleanup_paths: Vec<CleanupPath>,
    /// 合并后的清理体语句。
    pub cleanup_body: Vec<JavaStatementId>,
    /// 重抛行为。
    pub rethrow_behavior: RethrowBehavior,
    /// 匹配置信度。
    pub status: SemanticNodeStatus,
    /// 不确定性（多路径未完全证明时）。
    pub uncertainty: Vec<SemanticUncertainty>,
}

/// 资源候选（§12.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResourceCandidate {
    /// 资源关联 handler。
    pub handler_id: ExceptionHandlerId,
    /// 关闭路径块。
    pub close_blocks: Vec<BasicBlockId>,
    /// 是否证明 addSuppressed 抑制语义（§12.4）。
    pub suppression_proven: bool,
    /// 恢复状态。
    pub status: SemanticNodeStatus,
}

/// 保护区（§6.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProtectedRegion {
    /// 区域身份。
    pub region_id: ExceptionRegionId,
    /// 保护范围起点。
    pub start_offset: u32,
    /// 保护范围终点（不含）。
    pub end_offset: u32,
    /// 覆盖的块（§7.2 规则 3）。
    pub source_blocks: Vec<BasicBlockId>,
    /// 关联的 exception table 条目序号（保留顺序）。
    pub table_entries: Vec<ExceptionTableEntryId>,
    /// 关联 handler（表顺序）。
    pub handlers: Vec<ExceptionHandlerId>,
    /// 父区域（嵌套，§11）。
    pub parent: Option<ExceptionRegionId>,
    /// 子区域。
    pub children: Vec<ExceptionRegionId>,
    /// 区域状态。
    pub status: ExceptionRegionStatus,
}

/// Java 异常结构类型（§16.2，八 kind）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JavaExceptionStructureKind {
    /// `try { } catch { }`。
    TryCatch,
    /// `try { } finally { }`。
    TryFinally,
    /// `try { } catch { } finally { }`。
    TryCatchFinally,
    /// try-with-resources。
    TryWithResources,
    /// 嵌套 try。
    NestedTry,
    /// synchronized 退出清理。
    SynchronizedCleanup,
    /// 未能结构化的异常区域。
    UnstructuredException,
    /// 输入不足以判断。
    Unknown,
}

impl JavaExceptionStructureKind {
    /// 报告用稳定标签，同时充当 region id 的 kind 标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::TryCatch => "try-catch",
            Self::TryFinally => "try-finally",
            Self::TryCatchFinally => "try-catch-finally",
            Self::TryWithResources => "try-with-resources",
            Self::NestedTry => "nested-try",
            Self::SynchronizedCleanup => "synchronized-cleanup",
            Self::UnstructuredException => "unstructured-exception",
            Self::Unknown => "unknown",
        }
    }
}

/// 一个 Java 异常结构（§16.1）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaExceptionStructure {
    /// 结构身份。
    pub structure_id: JavaExceptionStructureId,
    /// 结构类型。
    pub kind: JavaExceptionStructureKind,
    /// 所属保护区。
    pub protected_region: ExceptionRegionId,
    /// try 体语句。
    pub try_body: Vec<JavaStatementId>,
    /// catch 候选（表顺序）。
    pub catches: Vec<CatchCandidate>,
    /// finally 体语句（若有）。
    pub finally_body: Option<Vec<JavaStatementId>>,
    /// 资源候选（若有）。
    pub resources: Vec<ResourceCandidate>,
    /// 父结构（嵌套）。
    pub parent: Option<JavaExceptionStructureId>,
    /// 子结构。
    pub children: Vec<JavaExceptionStructureId>,
    /// 恢复状态。
    pub status: SemanticNodeStatus,
    /// 来源。
    pub provenance: SemanticOrigin,
    /// 局部不确定性。
    pub uncertainty: Vec<SemanticUncertainty>,
}

// ---------------------------------------------------------------------------
// 阶段契约（§18）
// ---------------------------------------------------------------------------

/// 调优开关（§18.2）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExceptionRecoveryOptions {
    /// 是否尝试 finally 恢复。
    pub enable_finally_recovery: bool,
    /// 是否尝试 multi-catch 合并。
    pub enable_multi_catch_recovery: bool,
    /// 是否尝试 try-with-resources。
    pub enable_try_with_resources: bool,
    /// 是否尝试 synchronized。
    pub enable_synchronized_recovery: bool,
    /// 是否保留未知 handler（否则降级为 Unstructured）。
    pub preserve_unknown_handlers: bool,
    /// 目标语言版本门禁。
    pub target_java_version: JavaLanguageVersion,
    /// 最大嵌套深度。
    pub max_region_depth: usize,
    /// 最大 handler 数。
    pub max_handler_count: usize,
}

impl Default for ExceptionRecoveryOptions {
    fn default() -> Self {
        Self {
            enable_finally_recovery: true,
            enable_multi_catch_recovery: true,
            // P1/P2：识别需要完整资源语义证据（ADR-055），V1 默认保留显式结构。
            enable_try_with_resources: false,
            enable_synchronized_recovery: false,
            preserve_unknown_handlers: true,
            target_java_version: JavaLanguageVersion::Java8,
            max_region_depth: 32,
            max_handler_count: 256,
        }
    }
}

impl ExceptionRecoveryOptions {
    /// 生效的深度上限。
    pub fn effective_region_depth(&self, limits: &RecoveryLimits) -> usize {
        usize::try_from(limits.max_region_depth)
            .unwrap_or(usize::MAX)
            .min(self.max_region_depth)
    }
}

/// 一次阶段请求（§18.1）。
///
/// §18.1 以分离引用列出各输入；引擎的冻结输入记录（frozen plan decision 1）
/// 已经通过 [`MethodSemanticInput`] 携带 CFG/IR/SSA/handler 帧，语句体经
/// [`StatementRecoveryResult`] 传入，因此这里沿用与其它 M4 阶段一致的形态。
#[derive(Debug)]
pub struct ExceptionRecoveryRequest<'a> {
    /// 适配的 M3 产物（§4.1）。
    pub input: &'a MethodSemanticInput,
    /// M4-004 的语句结构。
    pub statements: &'a StatementRecoveryResult,
    /// 表达式图（资源/清理表达式的引用来源）。
    pub graph: &'a ExpressionGraph,
    /// 调优开关。
    pub options: ExceptionRecoveryOptions,
    /// 资源上限（frozen plan decision 5）。
    pub limits: RecoveryLimits,
    /// 计费。
    pub budget: &'a mut RecoveryBudget,
    /// 协作式取消（§18.5）。
    pub cancellation: CancellationToken,
}

/// 阶段结果（§18.3）。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExceptionRecoveryResult {
    /// 方法身份。
    pub method_id: JavaMethodId,
    /// 恢复出的异常结构（按发现顺序）。
    pub structures: Vec<JavaExceptionStructure>,
    /// 保护区（按发现顺序）。
    pub regions: Vec<ProtectedRegion>,
    /// handler（表顺序）。
    pub handlers: Vec<ExceptionHandler>,
    /// 阶段状态（§16.3）。
    pub status: ExceptionRecoveryStatus,
    /// 验证结果（§17.3）。
    pub validation: ExceptionValidationResult,
    /// 发现（§17）。
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// 阶段入口 trait（§18.4）。
///
/// §18.4 草图为 `Result<_, ExceptionRecoveryError>`；子系统冻结的
/// [`RecoveryOutcome`] 携带同样的 status + artifact + findings 三元，并允许
/// 在局部失败时仍发布降级结构（决策 2），因此这里返回 [`RecoveryOutcome`]。
pub trait ExceptionStructureRecoveryEngine {
    /// 恢复一个方法的异常结构。
    fn recover(
        &self,
        request: ExceptionRecoveryRequest<'_>,
    ) -> RecoveryOutcome<ExceptionRecoveryResult>;
}

/// V1 引擎。
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultExceptionRecovery;

impl ExceptionStructureRecoveryEngine for DefaultExceptionRecovery {
    fn recover(
        &self,
        request: ExceptionRecoveryRequest<'_>,
    ) -> RecoveryOutcome<ExceptionRecoveryResult> {
        recover_exceptions(request)
    }
}

/// builder 记账，发布前（§16.1）。
#[derive(Default)]
pub(crate) struct Built {
    regions: Vec<ProtectedRegion>,
    handlers: Vec<ExceptionHandler>,
    structures: Vec<JavaExceptionStructure>,
    status: ExceptionRecoveryStatus,
    stop: Option<String>,
    cancelled: bool,
    diagnostics: Vec<RecoveryDiagnostic>,
}

impl Built {
    fn degrade(&mut self, status: ExceptionRecoveryStatus) {
        self.status = ExceptionRecoveryStatus::worst(self.status, status);
    }

    fn finding(&mut self, severity: FindingSeverity, code: &'static str, message: String) {
        let diagnostic = match severity {
            FindingSeverity::Warning => {
                RecoveryDiagnostic::warning(RecoveryStage::Exception, code, message)
            }
            FindingSeverity::Info => {
                RecoveryDiagnostic::info(RecoveryStage::Exception, code, message)
            }
        };
        self.diagnostics.push(diagnostic);
    }
}

/// builder 使用的严重程度；完整性错误归 validator，故无 error 级。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindingSeverity {
    Warning,
    Info,
}

/// 一组同 (start,end) 的表条目。
#[derive(Debug, Clone)]
struct EntryGroup {
    start_offset: u32,
    end_offset: u32,
    entries: Vec<ExceptionTableEntryId>,
}

// ---------------------------------------------------------------------------
// Validator（§17）
// ---------------------------------------------------------------------------

/// 验证发现类别（§17.1 十三类）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExceptionValidationCode {
    /// 保护区间。
    ProtectedRegion,
    /// Handler 关联。
    HandlerAssociation,
    /// Handler 顺序。
    HandlerOrder,
    /// Catch 类型。
    CatchType,
    /// Catch body 边界。
    CatchBody,
    /// Finally 语义。
    Finally,
    /// 清理路径。
    CleanupPath,
    /// 资源管理。
    Resource,
    /// Suppressed。
    Suppression,
    /// 重抛。
    Rethrow,
    /// 嵌套区域。
    NestedRegion,
    /// 异常变量。
    ExceptionVariable,
    /// 来源。
    Provenance,
}

impl ExceptionValidationCode {
    /// 稳定标签。
    pub fn tag(self) -> &'static str {
        match self {
            Self::ProtectedRegion => "protected-region",
            Self::HandlerAssociation => "handler-association",
            Self::HandlerOrder => "handler-order",
            Self::CatchType => "catch-type",
            Self::CatchBody => "catch-body",
            Self::Finally => "finally",
            Self::CleanupPath => "cleanup-path",
            Self::Resource => "resource",
            Self::Suppression => "suppression",
            Self::Rethrow => "rethrow",
            Self::NestedRegion => "nested-region",
            Self::ExceptionVariable => "exception-variable",
            Self::Provenance => "provenance",
        }
    }

    /// 该发现暴露的诊断码。
    pub fn diagnostic_code(self) -> &'static str {
        match self {
            Self::ProtectedRegion => codes::RCV_EXC_001,
            Self::HandlerAssociation => codes::RCV_EXC_002,
            Self::HandlerOrder => codes::RCV_EXC_012,
            Self::CatchType => codes::RCV_EXC_003,
            Self::CatchBody => codes::RCV_EXC_004,
            Self::Finally | Self::CleanupPath => codes::RCV_EXC_005,
            Self::Resource => codes::RCV_EXC_006,
            Self::Suppression => codes::RCV_EXC_007,
            Self::Rethrow => codes::RCV_EXC_008,
            Self::NestedRegion => codes::RCV_EXC_009,
            Self::ExceptionVariable => codes::RCV_EXC_010,
            Self::Provenance => codes::RCV_EXC_011,
        }
    }
}

/// 一条验证发现（§17.3）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExceptionValidationIssue {
    /// 类别。
    pub category: ExceptionValidationCode,
    /// 人类可读细节。
    pub message: String,
}

/// 验证结果状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum ExceptionValidationStatus {
    /// 全部通过。
    #[default]
    Valid,
    /// 有告警。
    ValidWithWarnings,
    /// 部分区域不完整。
    Partial,
    /// 内部矛盾。
    Invalid,
}

/// 验证聚合结果（§17.3）。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExceptionValidationResult {
    /// 状态。
    pub status: ExceptionValidationStatus,
    /// 错误。
    pub errors: Vec<ExceptionValidationIssue>,
    /// 告警。
    pub warnings: Vec<ExceptionValidationIssue>,
    /// 不完整区域。
    pub incomplete_regions: Vec<ExceptionRegionId>,
}

/// 结构验证器（§17）。
pub(crate) struct ExceptionStructureValidator<'a> {
    built: &'a Built,
    statements: &'a StatementRecoveryResult,
}

impl<'a> ExceptionStructureValidator<'a> {
    /// 构造。
    pub(crate) fn new(built: &'a Built, statements: &'a StatementRecoveryResult) -> Self {
        Self { built, statements }
    }

    /// 逐维度验证（§17.1、§17.2）。
    pub(crate) fn validate(&self) -> ExceptionValidationResult {
        let mut result = ExceptionValidationResult::default();
        let region_ids: BTreeSet<&ExceptionRegionId> =
            self.built.regions.iter().map(|r| &r.region_id).collect();
        let allowed_statements: BTreeSet<String> = self
            .statements
            .statements
            .iter()
            .map(|s| s.statement_id.as_str().to_string())
            .collect();

        // ProtectedRegionValidator / HandlerAssociationValidator / NestedRegionValidator。
        for region in &self.built.regions {
            if !region.region_id.is_well_formed() {
                result.errors.push(issue(
                    ExceptionValidationCode::ProtectedRegion,
                    format!("region identity {} is malformed", region.region_id),
                ));
            }
            if let Some(parent) = &region.parent {
                if !region_ids.contains(parent) {
                    result.errors.push(issue(
                        ExceptionValidationCode::NestedRegion,
                        format!("region {} names an unpublished parent", region.region_id),
                    ));
                }
                // 不变量 3：父区间必须真正包含子区间。
                if let Some(parent_region) = self
                    .built
                    .regions
                    .iter()
                    .find(|r| &r.region_id == parent)
                    .filter(|pr| {
                        !(pr.start_offset <= region.start_offset
                            && region.end_offset <= pr.end_offset)
                    })
                {
                    result.errors.push(issue(
                        ExceptionValidationCode::NestedRegion,
                        format!(
                            "region {} is claimed nested in {} but ranges overlap only (§6.4)",
                            region.region_id, parent_region.region_id
                        ),
                    ));
                }
            }
            if region.handlers.is_empty() && region.children.is_empty() {
                result.warnings.push(issue(
                    ExceptionValidationCode::HandlerAssociation,
                    format!(
                        "region {} has no handlers and no children",
                        region.region_id
                    ),
                ));
            }
        }

        // HandlerOrderValidator / CatchTypeValidator / CatchBodyValidator /
        // ExceptionVariableValidator / ResourceValidator / ProvenanceValidator。
        for structure in &self.built.structures {
            let mut last = None;
            for catch in &structure.catches {
                if last.is_some_and(|prev| catch.table_order <= prev) {
                    result.errors.push(issue(
                        ExceptionValidationCode::HandlerOrder,
                        format!(
                            "catch table order regressed in structure {} (§9.3, ADR-052)",
                            structure.structure_id
                        ),
                    ));
                }
                last = Some(catch.table_order);
            }
            for catch in &structure.catches {
                if catch.catch_types.is_empty() {
                    result.errors.push(issue(
                        ExceptionValidationCode::CatchType,
                        "a typed catch has no catch type source (invariant 1)",
                    ));
                }
                for statement in &catch.body {
                    if !allowed_statements.contains(statement.as_str()) {
                        result.errors.push(issue(
                            ExceptionValidationCode::CatchBody,
                            format!("catch body references an unknown statement {statement}"),
                        ));
                    }
                }
                if catch.exception_variable.is_none() {
                    result.warnings.push(issue(
                        ExceptionValidationCode::ExceptionVariable,
                        format!(
                            "catch at handler {} has no bound exception value (§15.1)",
                            catch.handler_id
                        ),
                    ));
                }
            }
            for statement in &structure.try_body {
                if !allowed_statements.contains(statement.as_str()) {
                    result.warnings.push(issue(
                        ExceptionValidationCode::Provenance,
                        format!("try body references an unknown statement {statement}"),
                    ));
                }
            }
            for resource in &structure.resources {
                if !resource.suppression_proven && resource.status == SemanticNodeStatus::Complete {
                    result.errors.push(issue(
                        ExceptionValidationCode::Suppression,
                        "a resource candidate without proven suppression marked complete (§12.4)",
                    ));
                }
            }
            if !structure.provenance.has_sources() {
                result.errors.push(issue(
                    ExceptionValidationCode::Provenance,
                    format!("structure {} has no provenance", structure.structure_id),
                ));
            }
        }

        result.status = if !result.errors.is_empty() {
            ExceptionValidationStatus::Invalid
        } else if !result.incomplete_regions.is_empty() {
            ExceptionValidationStatus::Partial
        } else if !result.warnings.is_empty() {
            ExceptionValidationStatus::ValidWithWarnings
        } else {
            ExceptionValidationStatus::Valid
        };
        result
    }
}

fn issue(
    category: ExceptionValidationCode,
    message: impl Into<String>,
) -> ExceptionValidationIssue {
    ExceptionValidationIssue {
        category,
        message: message.into(),
    }
}

// ---------------------------------------------------------------------------
// 恢复运行（§5.3 E1-E8）
// ---------------------------------------------------------------------------

/// 为请求准备的一个方法的异常恢复运行。
struct ExceptionRun<'a> {
    input: &'a MethodSemanticInput,
    ir: &'a MethodIR,
    options: &'a ExceptionRecoveryOptions,
    cancellation: CancellationToken,
    /// 每块的语句（块内 ordinal 序），复用 M4-004 的发布顺序。
    block_statements: BTreeMap<BasicBlockId, Vec<JavaStatementId>>,
    /// 语句的全局序与操作数闭包起点，用于把跨块边界的 try 体语句排回执行序。
    statement_placement: BTreeMap<JavaStatementId, (u32, Option<u32>)>,
    /// handler 块集合（BlockKind::Handler）。
    handler_blocks: BTreeSet<BasicBlockId>,
}

impl<'a> ExceptionRun<'a> {
    /// 预处理：派生视图各计算一次（§19 memoization）。
    fn new(
        input: &'a MethodSemanticInput,
        statements: &'a StatementRecoveryResult,
        ir: &'a MethodIR,
        options: &'a ExceptionRecoveryOptions,
        cancellation: CancellationToken,
    ) -> Self {
        // 块语句：按 M4-004 发布的 block anchor（块 leader 偏移，方法内唯一）。
        let mut by_offset: BTreeMap<String, BasicBlockId> = BTreeMap::new();
        for block in ir.cfg.blocks() {
            by_offset.insert(format!("@{}", block.start_offset), block.id);
        }
        let mut scoped: BTreeMap<BasicBlockId, Vec<(u32, JavaStatementId)>> = BTreeMap::new();
        for (id, order) in &statements.order {
            let Some(anchor) = order.source_block_id.as_ref() else {
                continue;
            };
            let Some(block) = by_offset.get(anchor) else {
                continue;
            };
            scoped
                .entry(*block)
                .or_default()
                .push((order.block_ordinal, id.clone()));
        }
        let mut block_statements: BTreeMap<BasicBlockId, Vec<JavaStatementId>> = BTreeMap::new();
        for (block, mut entries) in scoped {
            entries.sort_by_key(|(ordinal, _)| *ordinal);
            block_statements.insert(block, entries.into_iter().map(|(_, id)| id).collect());
        }
        let statement_placement = statements
            .order
            .iter()
            .map(|(id, order)| (id.clone(), (order.sequence_index, order.bytecode_start)))
            .collect();
        let handler_blocks = ir.cfg.handler_blocks().into_iter().collect();
        Self {
            input,
            ir,
            options,
            cancellation,
            block_statements,
            statement_placement,
            handler_blocks,
        }
    }

    /// 运行 E1-E8：发现保护区、关联 handler、构建结构树。
    fn build(&self, budget: &mut RecoveryBudget) -> Built {
        let mut built = Built::default();
        if self.input.protected_regions.is_empty() {
            // 无 exception table：无异常结构可恢复，视为 Complete（空集）。
            return built;
        }
        let groups = self.group_entries();
        let handlers = self.associate_handlers();
        built.handlers = handlers.clone();

        for group in &groups {
            if self.cancellation.is_cancelled() {
                built.cancelled = true;
                break;
            }
            if built.regions.len()
                >= self
                    .options
                    .effective_region_depth(&RecoveryLimits::default())
                    * 8
            {
                if built.stop.is_none() {
                    built.stop = Some("region budget exhausted".to_string());
                    built.degrade(ExceptionRecoveryStatus::Partial);
                    built.finding(
                        FindingSeverity::Warning,
                        codes::RCV_EXC_011,
                        "exception region budget exhausted; remaining regions are left unpublished"
                            .to_string(),
                    );
                }
                break;
            }
            self.build_region(budget, &mut built, group, &handlers);
        }
        // 嵌套关系：完全包含判定（§11.2），交叠不解释为嵌套（§6.4）。
        self.link_nesting(&mut built);
        // E4-E8：为每个区域构建 JavaExceptionStructure。
        for region in built.regions.clone() {
            if built
                .structures
                .iter()
                .any(|s| s.protected_region == region.region_id)
            {
                continue;
            }
            self.build_structure(&mut built, &region, &handlers);
        }
        built
    }

    /// §7.4：按保护区起点聚合同一 try 的多个表条目（multi-catch 共享区间）。
    fn group_entries(&self) -> Vec<EntryGroup> {
        let mut order: Vec<u32> = Vec::new();
        let mut map: BTreeMap<u32, EntryGroup> = BTreeMap::new();
        for (index, fact) in self.input.protected_regions.iter().enumerate() {
            let group = map.entry(fact.start_offset).or_insert_with(|| {
                order.push(fact.start_offset);
                EntryGroup {
                    start_offset: fact.start_offset,
                    end_offset: fact.end_offset,
                    entries: Vec::new(),
                }
            });
            group.end_offset = group.end_offset.max(fact.end_offset);
            group.entries.push(index as ExceptionTableEntryId);
        }
        order
            .into_iter()
            .filter_map(|key| map.remove(&key))
            .collect()
    }

    /// E3：把每个不同 handler 偏移建为 [`ExceptionHandler`]，按表首次出现排序。
    fn associate_handlers(&self) -> Vec<ExceptionHandler> {
        let ctx = context_of(self.input);
        let mut order: Vec<u32> = Vec::new();
        let mut by_offset: BTreeMap<u32, Vec<(ExceptionTableEntryId, Option<String>)>> =
            BTreeMap::new();
        for (index, fact) in self.input.protected_regions.iter().enumerate() {
            let entry = by_offset.entry(fact.handler_offset).or_insert_with(|| {
                order.push(fact.handler_offset);
                Vec::new()
            });
            entry.push((index as ExceptionTableEntryId, fact.catch_type.clone()));
        }
        let mut handlers = Vec::new();
        let mut table_order = 0u32;
        for offset in order {
            let Some(entries) = by_offset.get(&offset) else {
                continue;
            };
            let Some(block) = self.ir.cfg.block_at_offset(offset) else {
                continue;
            };
            let first_type = entries.iter().find_map(|(_, t)| t.clone());
            let kind = self.classify_handler(block, &first_type);
            let exception_value = self.exception_value_of(block);
            let handler_id = SemanticIdBuilder::control_id(ctx, "exc-handler", offset);
            handlers.push(ExceptionHandler {
                handler_id,
                handler_block: block,
                handler_offset: offset,
                catch_type: first_type.as_deref().map(catch_type_ref),
                exception_table_order: table_order,
                protected_regions: {
                    // 该 handler 服务的保护区：其各表条目的保护起点集合去重。
                    let starts: BTreeSet<u32> = entries
                        .iter()
                        .map(|(idx, _)| self.start_of_entry(*idx))
                        .collect();
                    starts
                        .into_iter()
                        .map(|start| region_id_for(ctx, start))
                        .collect()
                },
                exception_value,
                kind,
                status: match kind {
                    ExceptionHandlerKind::Unknown => ExceptionHandlerStatus::Unresolved,
                    ExceptionHandlerKind::FinallyCandidate => ExceptionHandlerStatus::Approximate,
                    _ => ExceptionHandlerStatus::Recovered,
                },
            });
            table_order += 1;
        }
        handlers
    }

    /// 某表条目的保护起点（用于关联区域 id）。
    fn start_of_entry(&self, entry: ExceptionTableEntryId) -> u32 {
        self.input
            .protected_regions
            .get(entry as usize)
            .map(|fact| fact.start_offset)
            .unwrap_or(0)
    }

    /// 依据 catch 类型与 handler 体判定分类（§8.2、§8.4、ADR-053）。
    fn classify_handler(
        &self,
        block: BasicBlockId,
        catch_type: &Option<String>,
    ) -> ExceptionHandlerKind {
        let rethrows = matches!(
            self.ir.block(block).map(|b| b.terminator.clone()),
            Some(IrTerminator::Throw { .. })
        );
        match catch_type {
            Some(_) => ExceptionHandlerKind::TypedCatch,
            None => {
                // catch-all：末尾重抛 → finally 候选；否则保守留 catch-all。
                if rethrows && self.options.enable_finally_recovery {
                    ExceptionHandlerKind::FinallyCandidate
                } else {
                    ExceptionHandlerKind::CatchAll
                }
            }
        }
    }

    /// handler 帧栈顶异常对象（§8.5：复用 IR/handler 帧，不重新推导）。
    fn exception_value_of(&self, block: BasicBlockId) -> Option<ValueId> {
        self.ir
            .block(block)
            .and_then(|b| b.stack_in.first().copied())
    }

    /// 构建一个 [`ProtectedRegion`]，登记其 source blocks / 表条目 / handler。
    fn build_region(
        &self,
        budget: &mut RecoveryBudget,
        built: &mut Built,
        group: &EntryGroup,
        handlers: &[ExceptionHandler],
    ) {
        if let Err(error) = budget.charge(REGION_COST_BYTES) {
            if built.stop.is_none() {
                built.stop = Some(error.to_string());
                built.degrade(ExceptionRecoveryStatus::Partial);
            }
            return;
        }
        let ctx = context_of(self.input);
        let region_id = region_id_for(ctx, group.start_offset);
        let source_blocks = self.blocks_in_range(group.start_offset, group.end_offset);
        let region_handlers: Vec<ExceptionHandlerId> = handlers
            .iter()
            .filter(|handler| {
                self.input
                    .protected_regions
                    .iter()
                    .enumerate()
                    .any(|(idx, fact)| {
                        group.entries.contains(&(idx as ExceptionTableEntryId))
                            && fact.handler_offset == handler.handler_offset
                    })
            })
            .map(|handler| handler.handler_id.clone())
            .collect();
        built.regions.push(ProtectedRegion {
            region_id,
            start_offset: group.start_offset,
            end_offset: group.end_offset,
            source_blocks,
            table_entries: group.entries.clone(),
            handlers: region_handlers,
            parent: None,
            children: Vec::new(),
            status: ExceptionRegionStatus::Valid,
        });
    }

    /// 落在 `[start, end)` 内的非 handler、非 exit 块（§7.3 保守）。
    fn blocks_in_range(&self, start: u32, end: u32) -> Vec<BasicBlockId> {
        self.ir
            .cfg
            .blocks()
            .iter()
            .filter(|block| {
                !matches!(block.kind, crate::analysis::cfg::BlockKind::Handler)
                    && !matches!(block.kind, crate::analysis::cfg::BlockKind::Exit)
                    && block.start_offset >= start
                    && block.start_offset < end
            })
            .map(|block| block.id)
            .collect()
    }

    /// 区域嵌套：A 严格包含 B → B.parent = A（§11.2、ADR-057）。
    fn link_nesting(&self, built: &mut Built) {
        let regions = built.regions.clone();
        let mut chosen_parent: BTreeMap<ExceptionRegionId, ExceptionRegionId> = BTreeMap::new();
        for child in &regions {
            let mut best: Option<&ProtectedRegion> = None;
            for candidate in &regions {
                if candidate.region_id == child.region_id {
                    continue;
                }
                let strictly_inside = candidate.start_offset <= child.start_offset
                    && child.end_offset < candidate.end_offset
                    && !(candidate.start_offset == child.start_offset
                        && candidate.end_offset == child.end_offset);
                if !strictly_inside {
                    continue;
                }
                match best {
                    None => best = Some(candidate),
                    Some(cur) if candidate.start_offset > cur.start_offset => {
                        best = Some(candidate)
                    }
                    Some(_) => {}
                }
            }
            if let Some(parent) = best {
                chosen_parent.insert(child.region_id.clone(), parent.region_id.clone());
            }
        }
        for region in &mut built.regions {
            if let Some(parent) = chosen_parent.get(&region.region_id) {
                region.parent = Some(parent.clone());
                region.status = ExceptionRegionStatus::Nested;
            }
        }
        let pairs: Vec<(ExceptionRegionId, ExceptionRegionId)> = built
            .regions
            .iter()
            .filter_map(|r| r.parent.clone().map(|p| (p, r.region_id.clone())))
            .collect();
        for (parent, child) in pairs {
            if let Some(region) = built.regions.iter_mut().find(|r| r.region_id == parent) {
                region.children.push(child);
            }
        }
    }

    /// E4-E8：把一个区域的 handler 归类为 catches/finally/resources，产出结构。
    fn build_structure(
        &self,
        built: &mut Built,
        region: &ProtectedRegion,
        handlers: &[ExceptionHandler],
    ) {
        let ctx = context_of(self.input);
        let region_handlers: Vec<&ExceptionHandler> = handlers
            .iter()
            .filter(|h| region.handlers.contains(&h.handler_id))
            .collect();
        let mut catches: Vec<CatchCandidate> = Vec::new();
        let mut finally: Option<Vec<JavaStatementId>> = None;
        let mut resources: Vec<ResourceCandidate> = Vec::new();

        let mut by_block: BTreeMap<BasicBlockId, Vec<&ExceptionHandler>> = BTreeMap::new();
        for handler in &region_handlers {
            by_block
                .entry(handler.handler_block)
                .or_default()
                .push(handler);
        }
        let mut ordered: Vec<BasicBlockId> = by_block.keys().copied().collect();
        ordered.sort_by_key(|block| {
            by_block[block]
                .iter()
                .map(|h| h.exception_table_order)
                .min()
                .unwrap_or(u32::MAX)
        });

        for block in ordered {
            let group = &by_block[&block];
            let primary = *group
                .iter()
                .min_by_key(|h| h.exception_table_order)
                .expect("group is non-empty");
            match primary.kind {
                ExceptionHandlerKind::TypedCatch => {
                    let catch_types: Vec<JavaTypeRef> =
                        group.iter().filter_map(|h| h.catch_type.clone()).collect();
                    let multi = group.len() > 1 || catch_types.len() > 1;
                    if multi
                        && !(self.options.enable_multi_catch_recovery
                            && self.options.target_java_version.supports_multi_catch())
                    {
                        built.degrade(ExceptionRecoveryStatus::Partial);
                        built.finding(
                            FindingSeverity::Info,
                            codes::RCV_EXC_004,
                            format!(
                                "multi-catch at @{} kept as separate handlers (version/policy gate, §9.4)",
                                primary.handler_offset
                            ),
                        );
                    }
                    let body = self.handler_body(block, region);
                    catches.push(CatchCandidate {
                        handler_id: primary.handler_id.clone(),
                        catch_types,
                        exception_variable: primary.exception_value,
                        body,
                        table_order: primary.exception_table_order,
                        status: SemanticNodeStatus::Complete,
                    });
                }
                ExceptionHandlerKind::FinallyCandidate => {
                    let rethrow = matches!(
                        self.ir.block(block).map(|b| b.terminator.clone()),
                        Some(IrTerminator::Throw { .. })
                    );
                    finally = Some(self.handler_body(block, region));
                    if !rethrow {
                        built.degrade(ExceptionRecoveryStatus::Approximate);
                    }
                }
                ExceptionHandlerKind::ResourceCleanupCandidate => {
                    if self.options.enable_try_with_resources
                        && self
                            .options
                            .target_java_version
                            .supports_try_with_resources()
                    {
                        resources.push(ResourceCandidate {
                            handler_id: primary.handler_id.clone(),
                            close_blocks: vec![block],
                            suppression_proven: false,
                            status: SemanticNodeStatus::Partial,
                        });
                    }
                    built.degrade(ExceptionRecoveryStatus::Partial);
                    built.finding(
                        FindingSeverity::Info,
                        codes::RCV_EXC_006,
                        format!(
                            "resource cleanup at @{} preserved as explicit structure; suppression semantics not proven (§12.4, ADR-055)",
                            primary.handler_offset
                        ),
                    );
                }
                ExceptionHandlerKind::CatchAll | ExceptionHandlerKind::Unknown => {
                    if self.options.preserve_unknown_handlers {
                        built.degrade(ExceptionRecoveryStatus::Partial);
                        built.finding(
                            FindingSeverity::Info,
                            codes::RCV_EXC_003,
                            format!(
                                "catch-all handler at @{} preserved; not inferred as finally (§8.4, ADR-053)",
                                primary.handler_offset
                            ),
                        );
                    }
                }
            }
        }

        let kind = if !resources.is_empty() {
            JavaExceptionStructureKind::TryWithResources
        } else if !catches.is_empty() && finally.is_some() {
            JavaExceptionStructureKind::TryCatchFinally
        } else if finally.is_some() {
            JavaExceptionStructureKind::TryFinally
        } else if !catches.is_empty() {
            JavaExceptionStructureKind::TryCatch
        } else if !region.children.is_empty() {
            JavaExceptionStructureKind::NestedTry
        } else {
            JavaExceptionStructureKind::UnstructuredException
        };

        let provenance =
            SemanticOrigin::from_analysis(vec![SourceOrigin::block(ctx, region.start_offset)]);
        let status = match kind {
            JavaExceptionStructureKind::UnstructuredException
            | JavaExceptionStructureKind::TryWithResources => SemanticNodeStatus::Partial,
            _ if region_handlers.is_empty() => SemanticNodeStatus::Partial,
            _ => SemanticNodeStatus::Complete,
        };
        let mut uncertainty = Vec::new();
        if matches!(
            kind,
            JavaExceptionStructureKind::UnstructuredException
                | JavaExceptionStructureKind::TryWithResources
        ) {
            uncertainty.push(SemanticUncertainty::new(
                UncertaintyReason::AmbiguousControlFlow,
                "handler association or cleanup semantics not fully reconstructable (§16.4)",
                vec![SourceOrigin::block(ctx, region.start_offset)],
            ));
        }
        let parent_structure = region
            .parent
            .as_ref()
            .and_then(|p| self.structure_id_for(built, p));
        let structure_id = SemanticIdBuilder::control_id(ctx, kind.tag(), region.start_offset);
        built.structures.push(JavaExceptionStructure {
            structure_id: structure_id.clone(),
            kind,
            protected_region: region.region_id.clone(),
            try_body: self.try_body(region),
            catches,
            finally_body: finally,
            resources,
            parent: parent_structure.clone(),
            children: Vec::new(),
            status,
            provenance,
            uncertainty,
        });
        if let Some(target) = parent_structure.and_then(|parent| {
            built
                .structures
                .iter_mut()
                .find(|s| s.structure_id == parent)
        }) {
            target.children.push(structure_id);
            if target.kind != JavaExceptionStructureKind::NestedTry {
                target.kind = JavaExceptionStructureKind::NestedTry;
            }
        }
    }

    /// try 体：区域内非 handler 块的语句，按块序（§16.1）。
    fn try_body(&self, region: &ProtectedRegion) -> Vec<JavaStatementId> {
        let mut out = Vec::new();
        for block in &region.source_blocks {
            if let Some(list) = self.block_statements.get(block) {
                out.extend(list.iter().cloned());
            }
        }
        // 表的 `to` 是保护区不再覆盖的第一条指令，而 javac 恰好把「消费区域内
        // 在途值的那条语句」放在那里：`0 7 8` 守护两个 invoke 却不守护 @7 的
        // `areturn`，`x = foo()` 守护 invoke 却不守护其后的 `putfield`。于是该语句
        // 的 anchor 块起点正是 `end_offset`，只按 source_blocks 取语句会让每个
        // try 体都空一个。只补这一块，且只补操作数闭包起于保护区内的语句，
        // 以免把 try 之后的续块语句一并吞进来（§16.1）。
        let tail = self
            .ir
            .cfg
            .blocks()
            .iter()
            .find(|block| block.start_offset == region.end_offset)
            .map(|block| block.id);
        if let Some(tail) = tail
            && !self.handler_blocks.contains(&tail)
            && !region.source_blocks.contains(&tail)
            && let Some(list) = self.block_statements.get(&tail)
        {
            out.extend(
                list.iter()
                    .filter(|id| {
                        self.statement_placement
                            .get(*id)
                            .and_then(|(_, start)| *start)
                            .is_some_and(|start| start < region.end_offset)
                    })
                    .cloned(),
            );
        }
        out.sort_by_key(|id| {
            self.statement_placement
                .get(id)
                .map_or(u32::MAX, |(sequence, _)| *sequence)
        });
        out.dedup();
        out
    }

    /// handler body：从 handler 块出发、仅 handler 可达的正常块（§9.6）。
    fn handler_body(
        &self,
        handler: BasicBlockId,
        region: &ProtectedRegion,
    ) -> Vec<JavaStatementId> {
        let protected: BTreeSet<BasicBlockId> = region.source_blocks.iter().copied().collect();
        let from_entry = self.reachable_normal(self.ir.cfg.entry());
        let mut seen = BTreeSet::new();
        let mut stack = vec![handler];
        let mut blocks = Vec::new();
        while let Some(block) = stack.pop() {
            if !seen.insert(block) {
                continue;
            }
            if block != handler && (protected.contains(&block) || from_entry.contains(&block)) {
                continue;
            }
            blocks.push(block);
            for succ in self.ir.cfg.normal_successors(block) {
                if !self.handler_blocks.contains(&succ) || succ == handler {
                    stack.push(succ);
                }
            }
        }
        blocks.sort_by_key(|block| {
            self.ir
                .cfg
                .block(*block)
                .map(|b| b.start_offset)
                .unwrap_or(0)
        });
        let mut out = Vec::new();
        for block in blocks {
            if let Some(list) = self.block_statements.get(&block) {
                out.extend(list.iter().cloned());
            }
        }
        out
    }

    /// 正常可达集（沿正常边，不入 handler）。
    fn reachable_normal(&self, start: BasicBlockId) -> BTreeSet<BasicBlockId> {
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::new();
        queue.push_back(start);
        while let Some(block) = queue.pop_front() {
            if !seen.insert(block) {
                continue;
            }
            for succ in self.ir.cfg.normal_successors(block) {
                if !self.handler_blocks.contains(&succ) {
                    queue.push_back(succ);
                }
            }
        }
        seen
    }

    /// 某区域已发布的结构 id。
    fn structure_id_for(
        &self,
        built: &Built,
        region: &ExceptionRegionId,
    ) -> Option<JavaExceptionStructureId> {
        built
            .structures
            .iter()
            .find(|s| &s.protected_region == region)
            .map(|s| s.structure_id.clone())
    }
}

// ---------------------------------------------------------------------------
// 入口（§18）
// ---------------------------------------------------------------------------

/// 恢复一个方法的异常结构（§5.3 E0-E10）。
pub fn recover_exceptions(
    request: ExceptionRecoveryRequest<'_>,
) -> RecoveryOutcome<ExceptionRecoveryResult> {
    let input = request.input;
    let statements = request.statements;
    let empty = RecoveryStatistics::default();
    let input_status = ExceptionRecoveryInputStatus::classify(input, statements);
    if input_status == ExceptionRecoveryInputStatus::Unsupported {
        return RecoveryOutcome::unsupported(
            RecoveryDiagnostic::new(
                RecoveryStage::Exception,
                codes::RCV_EXC_001,
                format!(
                    "exception recovery needs a lifted method body; {} does not provide one",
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
                RecoveryStage::Exception,
                codes::RCV_EXC_001,
                format!(
                    "{} lacks IR for exception recovery (§4.2)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    };
    if input_status == ExceptionRecoveryInputStatus::Invalid || !input_status.is_usable() {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Exception,
                codes::RCV_EXC_001,
                format!(
                    "the input of {} is inconsistent for exception recovery (§4.2, §4.3)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }

    let charged_before = request.budget.used();
    let run = ExceptionRun::new(
        input,
        statements,
        ir,
        &request.options,
        request.cancellation.clone(),
    );
    let mut built = run.build(request.budget);
    if input_status == ExceptionRecoveryInputStatus::Partial {
        built.degrade(ExceptionRecoveryStatus::Partial);
    }
    if built.cancelled || built.stop.is_some() {
        built.degrade(ExceptionRecoveryStatus::Partial);
    }
    let charged_bytes = request.budget.used().saturating_sub(charged_before);
    let cancelled = built.cancelled;
    let stage_status = built.status;
    let method_id = SemanticIdBuilder::method_id(
        &input.owner_class,
        &input.method_name,
        &input.method_descriptor,
    );

    let validation = ExceptionStructureValidator::new(&built, statements).validate();
    let label = input.method_label.clone();
    let mut diagnostics: Vec<RecoveryDiagnostic> = built
        .diagnostics
        .into_iter()
        .map(|item| item.with_method(label.clone()))
        .collect();
    for issue in &validation.errors {
        diagnostics.push(exception_issue(input, issue));
    }
    for issue in &validation.warnings {
        diagnostics.push(
            RecoveryDiagnostic::info(
                RecoveryStage::Exception,
                issue.category.diagnostic_code(),
                format!("[{}] {}", issue.category.tag(), issue.message),
            )
            .with_method(input.method_label.clone()),
        );
    }

    let statistics = RecoveryStatistics {
        statements: u32::try_from(
            built
                .structures
                .iter()
                .map(|s| s.catches.len())
                .sum::<usize>(),
        )
        .unwrap_or(u32::MAX),
        regions: u32::try_from(built.regions.len()).unwrap_or(u32::MAX),
        charged_bytes,
        ..RecoveryStatistics::default()
    };

    let result = ExceptionRecoveryResult {
        method_id,
        structures: built.structures,
        regions: built.regions,
        handlers: built.handlers,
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
                "exception recovery stopped at a cancellation boundary; partial structure preserved",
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
    if matches!(result.validation.status, ExceptionValidationStatus::Invalid) {
        // 完整性矛盾：阶段失败，不发布结构。
        return RecoveryOutcome::with_status(RecoveryStatus::Failed, None, diagnostics, statistics);
    }
    let run_status = stage_status.to_recovery_status();
    RecoveryOutcome::with_status(run_status, Some(result), diagnostics, statistics)
}

/// 一条验证错误为定位诊断。
fn exception_issue(
    input: &MethodSemanticInput,
    issue: &ExceptionValidationIssue,
) -> RecoveryDiagnostic {
    RecoveryDiagnostic::new(
        RecoveryStage::Exception,
        issue.category.diagnostic_code(),
        format!("[{}] {}", issue.category.tag(), issue.message),
    )
    .with_method(input.method_label.clone())
}

/// 区域 id：按保护区起点（与 handler 关联一致）。
fn region_id_for(method_context: &str, start_offset: u32) -> ExceptionRegionId {
    SemanticIdBuilder::control_id(method_context, "exc-region", start_offset)
}

/// 由内部名构造 catch 类型引用（erased class，无泛型信息）。
fn catch_type_ref(binary_name: &str) -> JavaTypeRef {
    JavaTypeRef::resolved(
        None,
        binary_name.to_string(),
        TypeOrigin::ClassDescriptor,
        TypeResolutionStatus::PartiallyResolved,
    )
    // The exception table names the caught type by internal name, which is the
    // qualified evidence a projected `catch (IOException e)` needs (§4.4).
    .with_binary(crate::recovery::model::binary_name_of(binary_name))
}

/// 方法身份上下文。
fn context_of(input: &MethodSemanticInput) -> &str {
    &input.method_context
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

    /// A `same_locals_1_stack_item_frame` (object) used at handler entries.
    #[derive(Clone, Copy)]
    struct Frame {
        /// Frame target offset.
        target: u16,
        /// Class cp index of the single object stack item.
        cp: u16,
    }

    /// Encodes a `StackMapTable` (JVMS 4.7.1) in M1's frame model: for a
    /// `same_locals_1_stack_item_frame` the tag is `64 + offset_delta`, then
    /// a separate verification type (Object tag 7 + cp index).
    fn stack_map(frames: &[Frame]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(frames.len() as u16).to_be_bytes());
        let mut previous = -1i64;
        for frame in frames {
            let delta =
                u16::try_from(i64::from(frame.target) - previous - 1).expect("frames must ascend");
            previous = i64::from(frame.target);
            // tag 64..=127 => same_locals_1_stack_item, offset_delta = tag-64.
            out.push(u8::try_from(64 + delta).expect("short delta covers these fixtures"));
            // verification_type_info: Object (tag 7) + cp index.
            out.push(7);
            out.extend_from_slice(&frame.cp.to_be_bytes());
        }
        out
    }

    /// Runs M1 -> M2 -> M3 -> expression -> statement over a fixture whose
    /// body/table/frames are produced by `build`.
    fn prepared(
        build: impl FnOnce(&mut ClassBuilder) -> (Vec<u8>, Vec<(u16, u16, u16, u16)>, Vec<Frame>),
        descriptor: &str,
    ) -> (
        MethodSemanticInput,
        ExpressionGraph,
        StatementRecoveryResult,
    ) {
        let mut builder = ClassBuilder::minimal();
        builder.major = 51;
        let (body, table, frames) = build(&mut builder);
        let name = builder.utf8("StackMapTable");
        let payload = stack_map(&frames);
        let attributes = vec![(
            "Code".to_string(),
            code_payload(4, 4, &body, &table, &[(name, payload)]),
        )];
        builder.method(0x0009, "m", descriptor, attributes);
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
        let statements = outcome.result.unwrap_or_else(|| {
            panic!(
                "statement stage {:?} {:?}",
                outcome.status, outcome.diagnostics
            )
        });
        (input, graph, statements)
    }

    /// Runs exception recovery over a prepared chain.
    fn recovered(
        input: &MethodSemanticInput,
        graph: &ExpressionGraph,
        statements: &StatementRecoveryResult,
    ) -> ExceptionRecoveryResult {
        let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
        let outcome = recover_exceptions(ExceptionRecoveryRequest {
            input,
            statements,
            graph,
            options: ExceptionRecoveryOptions::default(),
            limits: RecoveryLimits::default(),
            budget: &mut budget,
            cancellation: CancellationToken::default(),
        });
        outcome.result.unwrap_or_else(|| {
            panic!(
                "exception stage must produce a result: {:?} {:?}",
                outcome.status, outcome.diagnostics
            )
        })
    }

    #[test]
    fn single_protected_region_yields_try_catch() {
        // `try { throw(null) } catch (RuntimeException e) { return 2; }`
        let (input, graph, statements) = prepared(
            |builder| {
                let rt = builder.class("java/lang/RuntimeException");
                // 0 aload_0, 1 athrow | handler 2 pop, 3 return
                let body = vec![0x2A, 0xBF, 0x57, 0xB1];
                let table = vec![(0u16, 2u16, 2u16, rt)];
                let frames = vec![Frame { target: 2, cp: rt }];
                (body, table, frames)
            },
            "(Ljava/lang/Throwable;)V",
        );
        assert!(
            !input.protected_regions.is_empty(),
            "adapter must carry the exception table"
        );
        let result = recovered(&input, &graph, &statements);
        assert_eq!(
            result.regions.len(),
            1,
            "one region for one protected range: diag={:?}",
            result.diagnostics
        );
        let structure = result
            .structures
            .iter()
            .find(|s| s.kind == JavaExceptionStructureKind::TryCatch)
            .expect("a try-catch structure");
        assert_eq!(structure.catches.len(), 1, "AC-004 single catch");
        assert_eq!(
            structure.catches[0].catch_types.len(),
            1,
            "AC-004 catch type"
        );
        assert_ne!(
            result.validation.status,
            ExceptionValidationStatus::Invalid,
            "validation errors={:?}",
            result.validation.errors
        );
    }

    #[test]
    fn handler_order_is_preserved_by_table() {
        // `try { throw } catch (IOException) { return 1; } catch (RuntimeException) { return 2; }`
        let (input, graph, statements) = prepared(
            |builder| {
                let io = builder.class("java/io/IOException");
                let rt = builder.class("java/lang/RuntimeException");
                // 0 athrow | handler io@2 (pop,return), rt@4 (pop,return)
                let body = vec![0x2A, 0xBF, 0x57, 0xB1, 0x57, 0xB1];
                let table = vec![(0u16, 2u16, 2u16, io), (0u16, 2u16, 4u16, rt)];
                let frames = vec![Frame { target: 2, cp: io }, Frame { target: 4, cp: rt }];
                (body, table, frames)
            },
            "(Ljava/lang/Throwable;)V",
        );
        let result = recovered(&input, &graph, &statements);
        let structure = result
            .structures
            .iter()
            .find(|s| s.kind == JavaExceptionStructureKind::TryCatch)
            .expect("a try-catch structure");
        assert_eq!(structure.catches.len(), 2, "two catches");
        assert!(
            structure.catches[0].table_order < structure.catches[1].table_order,
            "catch table order must follow the exception table (§9.3)"
        );
        assert_eq!(
            structure.catches[0].catch_types[0].display_name.as_deref(),
            Some("java/io/IOException")
        );
    }

    #[test]
    fn catch_all_is_not_inferred_as_finally() {
        // A catch-all handler that does NOT rethrow stays preserved, not
        // promoted to finally (AC-007, ADR-053).
        let (input, graph, statements) = prepared(
            |builder| {
                let obj = builder.class("java/lang/Object");
                // catch-all handler discards (no rethrow)
                let body = vec![0x2A, 0xBF, 0x57, 0xB1];
                let table = vec![(0u16, 2u16, 2u16, 0u16)];
                let frames = vec![Frame { target: 2, cp: obj }];
                (body, table, frames)
            },
            "(Ljava/lang/Throwable;)V",
        );
        let result = recovered(&input, &graph, &statements);
        assert!(
            !result
                .structures
                .iter()
                .any(|s| s.kind == JavaExceptionStructureKind::TryFinally),
            "a non-rethrowing catch-all must not become finally: kinds={:?}",
            result.structures.iter().map(|s| s.kind).collect::<Vec<_>>()
        );
    }

    #[test]
    fn catch_all_rethrow_yields_try_finally() {
        // `try { throw } finally { <cleanup>; rethrow }` — a catch-all whose
        // body ends in athrow is the finally candidate (§10.7).
        let (input, graph, statements) = prepared(
            |builder| {
                let t = builder.class("java/lang/Throwable");
                // catch-all handler: nop cleanup, rethrow (finally candidate)
                let body = vec![0x2A, 0xBF, 0x00, 0xBF];
                let table = vec![(0u16, 2u16, 2u16, 0u16)];
                let frames = vec![Frame { target: 2, cp: t }];
                (body, table, frames)
            },
            "(Ljava/lang/Throwable;)V",
        );
        let result = recovered(&input, &graph, &statements);
        assert!(
            result
                .structures
                .iter()
                .any(|s| s.kind == JavaExceptionStructureKind::TryFinally),
            "a rethrowing catch-all should recover as try-finally: kinds={:?} diag={:?}",
            result.structures.iter().map(|s| s.kind).collect::<Vec<_>>(),
            result.diagnostics
        );
    }

    #[test]
    fn nested_try_recognised_by_containment() {
        // outer protected [0,6) handler @7; inner [1,3) handler @4.
        let (input, graph, statements) = prepared(
            |builder| {
                let rt = builder.class("java/lang/RuntimeException");
                // outer [0,6) handler@6, inner [1,3) handler@4 (table-driven nesting)
                let body = vec![0x2A, 0xBF, 0x2A, 0xBF, 0x57, 0xB1, 0x57, 0xB1];
                let table = vec![(1u16, 3u16, 4u16, rt), (0u16, 6u16, 6u16, rt)];
                let frames = vec![Frame { target: 4, cp: rt }, Frame { target: 6, cp: rt }];
                (body, table, frames)
            },
            "(Ljava/lang/Throwable;)V",
        );
        let result = recovered(&input, &graph, &statements);
        let inner = result
            .regions
            .iter()
            .find(|r| r.start_offset == 1 && r.end_offset == 3)
            .expect("inner region");
        assert!(
            inner.parent.is_some(),
            "inner region [1,3) must nest within outer [0,6): regions={:?}",
            result
                .regions
                .iter()
                .map(|r| (r.start_offset, r.end_offset, r.status))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn method_without_exception_table_is_complete() {
        let (input, graph, statements) = prepared(
            |builder| {
                let _ = builder;
                (vec![0x04, 0xAC], Vec::new(), Vec::new())
            },
            "()I",
        );
        let result = recovered(&input, &graph, &statements);
        assert!(result.structures.is_empty(), "no regions without a table");
        assert_eq!(
            result.status,
            ExceptionRecoveryStatus::Complete,
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn version_and_status_gates_are_deterministic() {
        assert!(JavaLanguageVersion::Java7.supports_multi_catch());
        assert!(!JavaLanguageVersion::Java6.supports_multi_catch());
        assert!(JavaLanguageVersion::Java7.supports_try_with_resources());
        assert_eq!(
            JavaLanguageVersion::from_major(52),
            JavaLanguageVersion::Java8
        );
        assert_eq!(
            JavaLanguageVersion::from_major(50),
            JavaLanguageVersion::Java6
        );
        assert_eq!(
            ExceptionRecoveryStatus::worst(
                ExceptionRecoveryStatus::Approximate,
                ExceptionRecoveryStatus::Partial
            ),
            ExceptionRecoveryStatus::Partial
        );
        assert_eq!(JavaExceptionStructureKind::TryCatch.tag(), "try-catch");
        assert_eq!(
            ExceptionHandlerKind::FinallyCandidate.tag(),
            "finally-candidate"
        );
        assert_eq!(RethrowBehavior::RethrowOriginal.tag(), "rethrow-original");
        assert!(!ExceptionHandlerKind::CatchAll.is_catch());
        assert!(ExceptionHandlerKind::TypedCatch.is_catch());
    }
}
