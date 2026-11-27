//! Statement recovery: IR to Java statement structure (JRX-M4-004).
//!
//! This stage consumes the artifacts M3 and M4-B already published —
//! stackless IR, SSA, def-use, the CFG and the [`ExpressionGraph`] — and
//! produces the ordered Java statement structure. It re-reads no
//! bytecode, rebuilds no CFG, re-derives no expression (§2.2), and it
//! never spells Java text (§5.3: "不得在第一阶段直接生成最终 Java 文本").
//!
//! ## Two-phase model (§5.3)
//!
//! Phase one produces [`StatementCandidate`] records: one per IR operation
//! that can open a Java statement, with its anchor expression, its local
//! slot and its evidence. Phase two orders those candidates by CFG block
//! and program position, decides which of them actually become
//! [`JavaStatementSemantic`] nodes, attaches the declaration candidates
//! and the non-statement claims, and publishes [`StatementOrder`] for
//! every survivor.
//!
//! ## What this stage deliberately does *not* do
//!
//! * **Treat a local write as a declaration** (ADR-030). A store only
//!   becomes a `VariableDeclaration` when the slot's identity can be
//!   established at that point; otherwise the write stays an assignment
//!   and the declaration is published as a *candidate* whose placement
//!   belongs to JRX-M4-007 (ADR-037).
//! * **Emit a `break`/`continue` from a `goto`** (ADR-034). Every
//!   unconditional jump becomes a [`ControlTransferCandidate`]; the
//!   statement form needs the control structure JRX-M4-005 has not built
//!   yet, so no `Break`/`Continue` node is published here.
//! * **Emit `synchronized` from a `monitorenter`** (ADR-035, §15.3). A
//!   lone enter/exit is recorded as a [`SynchronizedCandidate`] and the
//!   effect is claimed so nothing is silently dropped.
//! * **Turn a shared value into duplicated text** (§7.5, ADR-033). A
//!   value whose duplication is `Prohibited` or `NotEstablished` and that
//!   has more than one use becomes a temporary binding statement instead
//!   (or a deferred candidate when even that cannot be placed safely).
//! * **Reorder statements** (§8.3). The published sequence is the IR
//!   program order within each block, and reverse-post-order across
//!   blocks; §6.3 makes the cross-block part provisional *by
//!   construction* — the final order is the control-flow stage's
//!   conclusion, which is why it is recorded as data (§[`StatementOrder`])
//!   rather than baked into the tree.
//! * **Repair a validation failure** (§19.3). [`StatementValidator`]
//!   checks the eleven categories of §19.1 and reports; it never rewrites.
//!
//! Determinism, bounded work and checked arithmetic are mandatory here as
//! everywhere in this subsystem (frozen plan decision 5): the walk is
//! iterative, every operand closure is a worklist over an arena whose size
//! is capped by the statement budget, and the same class file always
//! yields the same statement order and the same identifiers.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Serialize;

use crate::analysis::dominance::{DominatorTree, PostDominatorTree, compute_post_dominance};
use crate::classfile::descriptor::{BaseType, FieldType, ReturnType, parse_method_descriptor};

use super::adapter::{
    ArrayOpKind, BasicBlockId, BlockParamSource, DefUseInfo, FieldAccessKind, IrOperation,
    IrTerminator, Lifted, MethodIR, MethodSemanticInput, SsaBlock, SsaFunction, ValueId,
};
use super::expression::{
    ExpressionGraph, ExpressionNode, ExpressionRecoveryStatus, InliningDecision,
};
use super::limits::CancellationToken;
use super::model::identity::{
    JavaDeclarationId, JavaExpressionId, JavaMethodId, JavaStatementId, JavaVariableId,
    SemanticIdBuilder,
};
use super::model::provenance::{
    InferenceKind, SemanticConfidence, SemanticNodeStatus, SemanticOrigin, SemanticUncertainty,
    SourceOrigin, UncertaintyReason,
};
use super::model::semantics::{
    JavaBlockSemantic, JavaConstantSemantic, JavaExpressionKind, JavaOperator, JavaStatementKind,
    JavaStatementSemantic, JavaVariableKind,
};
use super::model::types::JavaTypeRef;
use super::{
    RecoveryBudget, RecoveryDiagnostic, RecoveryLimits, RecoveryOutcome, RecoveryStage,
    RecoveryStatistics, RecoveryStatus, codes,
};

/// Approximate cost charged per published statement, so the allocation
/// budget tracks what the artifact really holds (mirrors the expression
/// stage's per-node charge).
const STATEMENT_COST_BYTES: u64 = 192;

/// Slot number used for a synthetic temporary binding. No JVM local slot
/// can hold this value (`max_locals` is a `u16` count, and the sentinel is
/// never a legal index into it), which keeps the identity of a temporary
/// distinct from the identity of any real local.
const SYNTHETIC_SLOT: u16 = u16::MAX;

/// `java.lang.AssertionError`, the exception type javac builds for an
/// `assert` statement (§16.2).
const ASSERTION_ERROR: &str = "java/lang/AssertionError";
/// javac's synthetic assertion-enable switch (§16.2).
const ASSERTIONS_DISABLED: &str = "$assertionsDisabled";
/// `monitorenter`, the operation that opens a monitor (§15.1).
const MONITOR_ENTER: u8 = 0xC2;
/// `monitorexit`, the operation that releases a monitor (§15.1).
const MONITOR_EXIT: u8 = 0xC3;

// ---------------------------------------------------------------------------
// Input completeness and stage status (§4.2, §16)
// ---------------------------------------------------------------------------

/// How complete the adapted input is for statement recovery (§4.2).
///
/// The checks §4.2 lists are all answered here, including the one that
/// belongs to no single input record: "Expression Graph 是否通过验证" is
/// read from the graph's own stage status, because a graph the
/// expression stage failed to validate must not be consumed (§4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StatementInputStatus {
    /// IR, SSA, def-use and a validated expression graph are all present.
    Complete,
    /// Recovery can run, but at least one input is partial (§4.3 rule 2).
    Partial,
    /// No statement structure may be produced for this method.
    Unsupported,
    /// The input contradicts itself and must not be consumed (§4.3).
    Invalid,
}

impl StatementInputStatus {
    /// Classifies one adapted method input together with the graph the
    /// expression stage published for it.
    pub fn classify(input: &MethodSemanticInput, graph: &ExpressionGraph) -> Self {
        if !input.body_allowed() {
            return if input.consumption.accepts_body() {
                Self::Invalid
            } else {
                Self::Unsupported
            };
        }
        if graph.status == ExpressionRecoveryStatus::Failed {
            return Self::Invalid;
        }
        if graph.status == ExpressionRecoveryStatus::Unsupported {
            return Self::Unsupported;
        }
        if input.ir.is_none() || input.ssa.is_none() || input.def_use.is_none() {
            return Self::Invalid;
        }
        let (Some(ir), Some(ssa)) = (input.ir.as_ref(), input.ssa.as_ref()) else {
            return Self::Invalid;
        };
        // §4.2 bullet 2: "CFG 与 IR 是否一致". Statement recovery reads the
        // IR blocks and the SSA blocks side by side, so a mismatch here
        // is not a degradation but a contradiction, and §4.3 forbids
        // consuming one.
        if ir.blocks.len() != ssa.blocks.len()
            || ir
                .blocks
                .iter()
                .zip(ssa.blocks.iter())
                .any(|(left, right)| left.id != right.id)
        {
            return Self::Invalid;
        }
        if !ir.fully_lifted()
            || input.types.is_none()
            || graph.status != ExpressionRecoveryStatus::Complete
        {
            return Self::Partial;
        }
        Self::Complete
    }

    /// Whether the stage may run at all.
    pub fn is_usable(self) -> bool {
        matches!(self, Self::Complete | Self::Partial)
    }
}

/// Status of the statement stage (§16).
///
/// The five states and their aggregation are the expression stage's, kept
/// deliberately identical so a pipeline-wide aggregation never has to
/// know which stage produced a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StatementRecoveryStatus {
    /// Every statement of the method was recovered inside the scope.
    Complete,
    /// Some structure could not be recovered.
    Partial,
    /// Part of the result relies on inference.
    Approximate,
    /// An unsupported JVM or Java construct was hit.
    Unsupported,
    /// Recovery itself failed.
    Failed,
}

impl StatementRecoveryStatus {
    /// Aggregation rank, mirroring [`RecoveryStatus::rank`].
    fn rank(self) -> u8 {
        match self {
            Self::Complete => 0,
            Self::Approximate => 1,
            Self::Partial => 2,
            Self::Unsupported => 3,
            Self::Failed => 4,
        }
    }

    /// The worse of two statuses.
    pub fn worst(self, other: Self) -> Self {
        if other.rank() >= self.rank() {
            other
        } else {
            self
        }
    }

    /// Maps to the subsystem status the pipeline aggregates.
    pub fn to_recovery_status(self) -> RecoveryStatus {
        match self {
            Self::Complete => RecoveryStatus::Complete,
            Self::Approximate => RecoveryStatus::Approximate,
            Self::Partial => RecoveryStatus::Partial,
            Self::Unsupported => RecoveryStatus::Unsupported,
            Self::Failed => RecoveryStatus::Failed,
        }
    }

    /// Status implied by one node's local status.
    pub fn from_node_status(status: SemanticNodeStatus) -> Self {
        match status {
            SemanticNodeStatus::Complete => Self::Complete,
            SemanticNodeStatus::Approximate => Self::Approximate,
            SemanticNodeStatus::Partial => Self::Partial,
            SemanticNodeStatus::Unsupported => Self::Unsupported,
            SemanticNodeStatus::Invalid => Self::Failed,
        }
    }

    /// Stable tag for reports.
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

impl Default for StatementRecoveryStatus {
    /// A stage starts optimistic: nothing is degraded until a finding
    /// says so (§16).
    fn default() -> Self {
        Self::Complete
    }
}

// ---------------------------------------------------------------------------
// Policies (§9.6, §17.2, §18.3)
// ---------------------------------------------------------------------------

/// How intermediate values become Java variables (§9.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum TemporaryVariablePolicy {
    /// Keep an intermediate variable wherever the IR has one.
    Preserve,
    /// Inline when it is safe, bind when it is not (the V1 default).
    #[default]
    InlineWhenSafe,
    /// Pick the readable structure when semantics allow it.
    ///
    /// V1 resolves this to [`Self::InlineWhenSafe`]: readability is not
    /// decidable here without the source-level intent the later stages
    /// do not have, and guessing it would be a heuristic this stage is
    /// not allowed to launder into a result (§19.3, ADR-038).
    PreferReadable,
}

impl TemporaryVariablePolicy {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Preserve => "preserve",
            Self::InlineWhenSafe => "inline-when-safe",
            Self::PreferReadable => "prefer-readable",
        }
    }

    /// Whether one shared node must be bound to a variable instead of
    /// being written at each use site (§9.6, §7.5 of JRX-M4-003).
    fn binding_required(self, node: &ExpressionNode, uses: u32) -> bool {
        if uses < 2 {
            return false;
        }
        match self {
            Self::Preserve => !matches!(
                node.expression_kind,
                JavaExpressionKind::Literal(JavaConstantSemantic::Unknown)
                    | JavaExpressionKind::VariableReference { .. }
                    | JavaExpressionKind::ThisReference
                    | JavaExpressionKind::SuperReference
            ),
            // `CostDependentInline` means duplication is *allowed* and a
            // later cost decision may still inline it, so binding it here
            // would lose the readability the policy exists to keep.
            Self::InlineWhenSafe | Self::PreferReadable => {
                matches!(
                    node.inlining,
                    InliningDecision::Prohibited | InliningDecision::NotEstablished
                )
            }
        }
    }
}

/// How compiler-generated structures are treated (§17.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum SyntheticStatementPolicy {
    /// Keep the structure the bytecode shows.
    #[default]
    Preserve,
    /// Hide it only when the semantics are proven unchanged.
    HideWhenSemanticsPreserved,
    /// Rewrite it into the high-level Java construct.
    TransformToHighLevel,
}

impl SyntheticStatementPolicy {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Preserve => "preserve",
            Self::HideWhenSemanticsPreserved => "hide-when-safe",
            Self::TransformToHighLevel => "transform",
        }
    }

    /// Whether hiding is admissible at all (§17.3).
    ///
    /// V1 never hides or rewrites: the five conditions of §17.3 need
    /// exception, monitor and initialization evidence that only M4-D and
    /// M4-E can supply, and §17.3 closes with "无法证明时保留结构".
    /// The request is therefore recorded as a finding, not performed.
    pub fn hides_in_v1(self) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------
// Statement model (§6, §9.2, §12.2, §13.1, §14.1, §15.2, §16.1, §18.2)
// ---------------------------------------------------------------------------

/// Statement order as an explicit semantic attribute (§6.3, ADR-031).
///
/// JRX-M4-002 §8.4 gives [`JavaStatementSemantic`] no order field, so the
/// stage publishes this side table instead: `sequence_index` is the
/// position in the method's provisional sequence, `block_ordinal` the
/// position inside the source block, and the two bytecode bounds are the
/// span of the statement's operand closure, which is what makes the order
/// checkable against the input (§19.1 ProvenanceValidator).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementOrder {
    /// Position in the method-wide provisional sequence.
    pub sequence_index: u32,
    /// Position inside the basic block the statement came from.
    pub block_ordinal: u32,
    /// CFG block the statement belongs to, named by its leader offset.
    pub source_block_id: Option<String>,
    /// First bytecode offset the statement was derived from.
    pub bytecode_start: Option<u32>,
    /// Last bytecode offset plus one, so the span is half-open.
    pub bytecode_end: Option<u32>,
}

/// Statement classification of phase one (§7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StatementCandidateKind {
    /// An expression evaluated for its effects (§10.1).
    ExpressionStatement,
    /// A local, field or array write (§11).
    Assignment,
    /// A local variable declaration, or the candidate of one (§9.2).
    VariableDeclaration,
    /// `return` (§12).
    Return,
    /// `throw` (§13).
    Throw,
    /// A `goto` that may become `break`/`continue` (§14).
    ControlTransfer,
    /// A `monitorenter`/`monitorexit` pair member (§15).
    Synchronized,
    /// An `assert` skeleton (§16).
    Assert,
    /// An empty statement, produced only where the CFG proves one (§6.2).
    Empty,
    /// Semantics that could not be spelled (§7.1 "Unknown").
    Unknown,
}

impl StatementCandidateKind {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::ExpressionStatement => "expression",
            Self::Assignment => "assignment",
            Self::VariableDeclaration => "declaration",
            Self::Return => "return",
            Self::Throw => "throw",
            Self::ControlTransfer => "transfer",
            Self::Synchronized => "synchronized",
            Self::Assert => "assert",
            Self::Empty => "empty",
            Self::Unknown => "unknown",
        }
    }

    /// Whether this candidate kind is published as a statement.
    ///
    /// The three that are not (`ControlTransfer`, `Synchronized`,
    /// `Assert`) exist only as candidates in V1, each for the reason its
    /// section states: ADR-034, ADR-035 and §16.2 respectively.
    pub fn is_emitted(self) -> bool {
        !matches!(
            self,
            Self::ControlTransfer | Self::Synchronized | Self::Assert
        )
    }
}

/// One phase-one statement candidate (§5.3 step 1, ADR-029).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatementCandidate {
    /// CFG block the candidate came from.
    pub block: BasicBlockId,
    /// Leader offset of that block, the identity anchor of the statement.
    pub block_offset: u32,
    /// Position inside the block, in program order.
    pub ordinal: u32,
    /// Classification.
    pub kind: StatementCandidateKind,
    /// Offset of the instruction the candidate was derived from.
    pub bytecode_offset: u32,
    /// Anchor expression the statement spells, when it has one.
    pub expression: Option<JavaExpressionId>,
    /// Local slot written, when the candidate writes one (§9.4).
    pub slot: Option<u16>,
    /// Variable the candidate declares, when it declares one (§9.2).
    pub declared: Option<JavaVariableId>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Candidate status.
    pub status: SemanticNodeStatus,
    /// Whether phase two published this candidate as a statement.
    pub emitted: bool,
}

/// How the identity of a declared variable was established (§9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DeclarationEvidence {
    /// Debug metadata starts a live range at this write.
    DebugRangeStart,
    /// No debug metadata exists, and this is the first write of the slot
    /// in the method, in a block that dominates every other access.
    FirstWriteInMethod,
    /// The binding is a temporary this stage introduced, so it has no JVM
    /// slot at all.
    SyntheticBinding,
}

impl DeclarationEvidence {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::DebugRangeStart => "debug-range-start",
            Self::FirstWriteInMethod => "first-write",
            Self::SyntheticBinding => "synthetic-binding",
        }
    }

    /// Confidence the evidence can support (§9.2, JRX-M4-002 §11.1).
    pub fn confidence(self) -> SemanticConfidence {
        match self {
            Self::DebugRangeStart => SemanticConfidence::High,
            Self::FirstWriteInMethod => SemanticConfidence::Medium,
            Self::SyntheticBinding => SemanticConfidence::Medium,
        }
    }
}

/// Where the declaration may be written (§9.3, ADR-037).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DeclarationPlacement {
    /// At the statement itself: the first write is the declaration.
    WithStatement,
    /// A position is provable, but the enclosing scope is JRX-M4-007's
    /// conclusion (the first write is not the only write).
    NeedsScopeConfirmation,
    /// No legal position can be established from these inputs.
    Deferred,
}

impl DeclarationPlacement {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::WithStatement => "with-statement",
            Self::NeedsScopeConfirmation => "needs-scope",
            Self::Deferred => "deferred",
        }
    }
}

/// Declaration candidate contract (§9.2, deliverable 5).
///
/// This is the hand-off to JRX-M4-007: the statement stage says *what* a
/// variable is and *where* its candidate statement sits; the name, the
/// final position and the lifetime merge are decided there (ADR-037).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VariableDeclarationCandidate {
    /// Declaration identity (§9.2).
    pub declaration_id: JavaDeclarationId,
    /// Variable identity the initializer statement refers to.
    pub variable_id: JavaVariableId,
    /// Statement that carries the declaration, when one was published.
    pub statement: Option<JavaStatementId>,
    /// SSA definitions feeding the variable, as stable value references.
    pub ssa_definitions: Vec<String>,
    /// Local slots the variable occupies (two for `long`/`double`).
    pub local_slots: Vec<u16>,
    /// Declared type, never guessed (§9.2, JRX-M4-002 §10.5).
    pub variable_type: JavaTypeRef,
    /// Initializer expression, the value of the first write (§9.4).
    pub initializer: Option<JavaExpressionId>,
    /// Confidence of the whole candidate.
    pub confidence: SemanticConfidence,
    /// Candidate status.
    pub status: SemanticNodeStatus,
    /// Where the declaration may be written (§9.3).
    pub placement: DeclarationPlacement,
    /// How the identity was established (§9.3).
    pub evidence: DeclarationEvidence,
    /// Whether this is a temporary binding or a Java-visible local.
    pub variable_kind: JavaVariableKind,
}

/// One control transfer that is not yet a statement (§14.1, ADR-034).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlTransferCandidate {
    /// Block the `goto` terminator belongs to.
    pub source_block: BasicBlockId,
    /// Offset of the jump instruction.
    pub source_offset: u32,
    /// Block the jump addresses.
    pub target_block: BasicBlockId,
    /// Leader offset of that block.
    pub target_offset: u32,
    /// Whether the jump goes back to a block that starts earlier.
    pub hint: TransferHint,
    /// Why no statement was published.
    pub reason: String,
}

/// Direction of an unconditional jump (§14.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TransferHint {
    /// Targets a block that starts at or before the source: the shape a
    /// loop latch has, so `continue` is the likely reading.
    Backward,
    /// Targets a later block: the shape a loop exit or an `else` skip
    /// has, so `break` is the likely reading.
    Forward,
    /// No offset evidence to decide, which happens for the virtual exit.
    Unknown,
}

impl TransferHint {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Backward => "backward",
            Self::Forward => "forward",
            Self::Unknown => "unknown",
        }
    }
}

/// Monitor structure candidate (§15.2, ADR-035).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SynchronizedCandidate {
    /// Offset of the `monitorenter`/`monitorexit` instruction.
    pub bytecode_offset: u32,
    /// Raw opcode, so the reader can tell enter from exit.
    pub opcode: u8,
    /// Lock object expression.
    pub lock_expression: Option<JavaExpressionId>,
    /// Offset of the paired operation, when the pairing is established.
    pub paired_offset: Option<u32>,
    /// Candidate status.
    pub status: SemanticNodeStatus,
    /// §15.3: which condition of the four could not be established.
    pub reason: String,
}

/// Assert structure candidate (§16.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AssertCandidate {
    /// Offset of the instruction that revealed the pattern.
    pub bytecode_offset: u32,
    /// Condition expression, when one was located.
    pub condition: Option<JavaExpressionId>,
    /// Message expression, when one was located.
    pub message: Option<JavaExpressionId>,
    /// Candidate status.
    pub status: SemanticNodeStatus,
    /// §16.2: why the structure was kept as plain control flow.
    pub reason: String,
}

/// Why an expression is consumed by something that is not a statement.
///
/// The expression graph's roots are not a statement list: a `return`
/// operand, a branch condition, a catch binding and a monitor operand are
/// all roots that must never be spelled as standalone statements (§7.2,
/// §10.1). Each one is therefore *claimed* here and published in
/// [`StatementRecoveryResult::claims`] so the consuming stage finds it
/// instead of having to re-derive it, and so the SideEffectValidator can
/// prove that no effect was dropped on the way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NonStatementClaim {
    /// Block the claim belongs to.
    pub block: BasicBlockId,
    /// Offset of the instruction that consumes the expression.
    pub bytecode_offset: u32,
    /// Which kind of consumer it is.
    pub role: ClaimRole,
    /// Expression nodes the consumer takes over.
    pub nodes: Vec<JavaExpressionId>,
}

/// Consumer classification of a [`NonStatementClaim`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ClaimRole {
    /// The condition of an `if` (§8 of JRX-M4-005).
    IfCondition,
    /// The selector of a `switch` (§9 of JRX-M4-005).
    SwitchSelector,
    /// The exception parameter of a handler (§11 of JRX-M4-006).
    ExceptionBinding,
    /// A `monitorenter` operand (§15 of JRX-M4-006).
    MonitorEnter,
    /// A `monitorexit` operand (§15 of JRX-M4-006).
    MonitorExit,
}

impl ClaimRole {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::IfCondition => "if-condition",
            Self::SwitchSelector => "switch-selector",
            Self::ExceptionBinding => "exception-binding",
            Self::MonitorEnter => "monitor-enter",
            Self::MonitorExit => "monitor-exit",
        }
    }
}

/// One recorded normalization step (§18.2, ADR-036).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatementTransformation {
    /// Rule identifier (§18.2 "有明确规则 ID").
    pub rule_id: String,
    /// Statements the rule consumed.
    pub input_statements: Vec<JavaStatementId>,
    /// Statements the rule produced; empty when the rule removed
    /// structure rather than replacing it (§18.2 "不得静默丢弃原始节点":
    /// an empty output is only admissible together with an explicit
    /// precondition list).
    pub output_statements: Vec<JavaStatementId>,
    /// Preconditions the rule proved before applying (§18.2).
    pub preconditions: Vec<String>,
    /// Evidence of the transformation itself (§18.2).
    pub provenance: SemanticOrigin,
}

/// Rule identifiers this stage can apply (§18.2).
mod rules {
    /// A first write to a slot becomes `T v = expr;` (§9.4).
    pub const DECLARATION_INITIALIZER: &str = "m4.stmt.declaration-initializer";
    /// `v = v op expr` becomes `v op= expr` (§11.4).
    pub const COMPOUND_ASSIGNMENT: &str = "m4.stmt.compound-assignment";
    /// A trailing `return;` that every path reaches is omitted (§12.4).
    pub const IMPLICIT_RETURN_ELISION: &str = "m4.stmt.implicit-return-elision";
    /// A shared value that may not be duplicated gets a binding (§9.6).
    pub const TEMPORARY_INTRODUCTION: &str = "m4.stmt.temporary-introduction";
    /// An empty branch arm is spelled as the empty statement (§6.2).
    pub const EMPTY_ARM_PLACEHOLDER: &str = "m4.stmt.empty-arm-placeholder";
}

// ---------------------------------------------------------------------------
// Stage contract (§20)
// ---------------------------------------------------------------------------

/// Tuning knobs (§20).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatementRecoveryOptions {
    /// How intermediate values become variables (§9.6).
    pub temporary_variable_policy: TemporaryVariablePolicy,
    /// How compiler-generated structures are treated (§17.2).
    pub synthetic_statement_policy: SyntheticStatementPolicy,
    /// Allow the local normalizations of §18.1; V1 implements only the
    /// rules whose preconditions are decidable inside one method.
    pub allow_statement_normalization: bool,
    /// Trust debug metadata when establishing a variable identity (§9.3).
    pub preserve_debug_variables: bool,
    /// Statement cap, narrowed further by [`RecoveryLimits`].
    pub max_statement_count: usize,
}

impl Default for StatementRecoveryOptions {
    fn default() -> Self {
        Self {
            // Frozen plan decision 7.
            temporary_variable_policy: TemporaryVariablePolicy::default(),
            // Frozen plan decision 7: §17.3 makes hiding the exception.
            synthetic_statement_policy: SyntheticStatementPolicy::default(),
            allow_statement_normalization: true,
            // §9.3 lists debug metadata as an input to the identity
            // decision; ignoring it would be a deliberate information
            // loss, so the default reads it.
            preserve_debug_variables: true,
            max_statement_count: 65_536,
        }
    }
}

impl StatementRecoveryOptions {
    /// The statement cap actually in force: the narrower of the request
    // and the subsystem limit, so a per-call option can never lift a
    // global resource boundary (§21, frozen plan decision 5).
    pub fn effective_statement_limit(&self, limits: &RecoveryLimits) -> usize {
        let limit = usize::try_from(limits.max_statements_per_method).unwrap_or(usize::MAX);
        self.max_statement_count.min(limit)
    }
}

/// One stage request (§20).
///
/// The §20 signature names `method_id`, `ir`, `cfg`, `ssa`, `expressions`
/// and `variables`. The engine's frozen input shape carries the first five
/// of them through [`MethodSemanticInput`] (frozen plan decision 1), and
/// `variables` does not exist yet: variable recovery (JRX-M4-007) runs
/// after this stage, so the declaration contract published here is an
/// output, which is exactly what ADR-037 asks for.
#[derive(Debug)]
pub struct StatementRecoveryRequest<'a> {
    /// Adapted M3 artifacts for one method (§4.1).
    pub input: &'a MethodSemanticInput,
    /// Expression graph the statements spell (§3.3, deliverable 2).
    pub graph: &'a ExpressionGraph,
    /// Tuning knobs.
    pub options: StatementRecoveryOptions,
    /// Resource limits (frozen plan decision 5).
    pub limits: RecoveryLimits,
    /// Allocation accounting.
    pub budget: &'a mut RecoveryBudget,
    /// Cooperative cancellation flag (§20.1 "支持取消").
    pub cancellation: CancellationToken,
}

/// Result of the stage (§16, §20).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatementRecoveryResult {
    /// Method the statements belong to.
    pub method_id: JavaMethodId,
    /// The method body block, absent when nothing was recovered.
    pub body: Option<JavaBlockSemantic>,
    /// One block per recovered CFG block, in reverse-post-order.
    pub blocks: Vec<JavaBlockSemantic>,
    /// Statements, in sequence order (§6.1).
    pub statements: Vec<JavaStatementSemantic>,
    /// Order of every published statement (§6.3, ADR-031).
    pub order: BTreeMap<JavaStatementId, StatementOrder>,
    /// Phase-one candidates, in discovery order (§5.3).
    pub candidates: Vec<StatementCandidate>,
    /// Declaration candidates handed to JRX-M4-007 (§9.2, ADR-037).
    pub declarations: Vec<VariableDeclarationCandidate>,
    /// `goto` sites waiting for a control structure (§14).
    pub transfers: Vec<ControlTransferCandidate>,
    /// Monitor sites waiting for exit-path evidence (§15).
    pub monitors: Vec<SynchronizedCandidate>,
    /// Assert skeletons recognized but not collapsed (§16).
    pub asserts: Vec<AssertCandidate>,
    /// Normalization steps applied (§18.2).
    pub transformations: Vec<StatementTransformation>,
    /// Expressions consumed by non-statement constructs (§7.2).
    pub claims: Vec<NonStatementClaim>,
    /// Statements whose assignment was proven safe as a compound
    /// assignment, keyed by statement (§11.4).
    pub compound_assignments: BTreeMap<JavaStatementId, JavaOperator>,
    /// Roots that no statement and no claim accounts for (§7.3).
    pub unaccounted: Vec<JavaExpressionId>,
    /// Blocks M3 did not lift: their effects are reported, never invented
    /// (§4.3 rule 2, JRX-M3-006 §15).
    pub abandoned_blocks: Vec<BasicBlockId>,
    /// Bytecode offsets of the `return;` statements §12.4 allows to drop.
    pub elided_returns: Vec<u32>,
    /// Stage status.
    pub status: StatementRecoveryStatus,
    /// Findings of this stage.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

impl StatementRecoveryResult {
    /// Published statement with the given identity.
    pub fn statement(&self, id: &JavaStatementId) -> Option<&JavaStatementSemantic> {
        self.statements.iter().find(|item| item.statement_id == *id)
    }

    /// Recovered block with the given identity.
    pub fn block(&self, id: &JavaStatementId) -> Option<&JavaBlockSemantic> {
        self.blocks.iter().find(|block| block.block_id == *id)
    }

    /// Number of candidates that did not become statements (§5.3).
    pub fn deferred_candidates(&self) -> usize {
        self.candidates.iter().filter(|item| !item.emitted).count()
    }

    /// Declarations this stage could not place (§9.3).
    pub fn unplaced_declarations(&self) -> Vec<&VariableDeclarationCandidate> {
        self.declarations
            .iter()
            .filter(|item| item.placement == DeclarationPlacement::Deferred)
            .collect()
    }
}

/// Stage entry point (§20).
///
/// §20 sketches `Result<StatementRecoveryResult, StatementRecoveryError>`.
/// The subsystem's frozen outcome shape (frozen plan decision 2) carries
/// the same information — status, artifact, findings and statistics — and
/// keeps a degraded artifact publishable, which a `Result` would force
/// either to discard or to launder. `RecoveryError` remains the channel
/// for internal-consistency violations.
pub trait StatementRecoveryEngine {
    /// Recovers the statement structure of one method.
    fn recover(
        &self,
        request: StatementRecoveryRequest<'_>,
    ) -> RecoveryOutcome<StatementRecoveryResult>;
}

/// The V1 engine.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultStatementRecovery;

impl StatementRecoveryEngine for DefaultStatementRecovery {
    fn recover(
        &self,
        request: StatementRecoveryRequest<'_>,
    ) -> RecoveryOutcome<StatementRecoveryResult> {
        recover_statements(request)
    }
}

// ---------------------------------------------------------------------------
// The recovery run (§5.1 component pipeline, §5.3 two phases)
// ---------------------------------------------------------------------------

/// What one IR/SSA operation means for the statement sequence (§7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpEffect {
    /// The operation opens a statement candidate.
    Statement(StatementCandidateKind),
    /// The operation is a monitor enter or exit (§15).
    Monitor {
        /// Whether this is the `monitorexit` form.
        exit: bool,
    },
    /// The operation is a handler entry parameter (§13 of JRX-M4-006).
    ExceptionBinding,
    /// Internal computation only: no statement of its own (§7.3).
    Internal,
}

/// One operation the walk saw, with the statement decision deferred to
/// phase two (§5.3).
#[derive(Debug, Clone)]
struct OpSite {
    /// Block the operation belongs to.
    block: BasicBlockId,
    /// SSA value the operation defines.
    value: u32,
    /// Offset of the originating instruction.
    bytecode_offset: u32,
    /// Local slot the operation writes or reads, when it touches one.
    slot: Option<u16>,
    /// Classification.
    effect: OpEffect,
}

/// Slot access facts the declaration decision needs (§9.3, §9.4).
#[derive(Debug, Default)]
struct SlotFacts {
    /// Every store of the slot in offset order: (offset, block, stored value).
    /// Kept as a list rather than as one "first store" because javac reuses a
    /// slot: the write that declares something is the first write of the
    /// lifetime a store sits in, not the first write of the slot (§9.3).
    stores: BTreeMap<u16, Vec<(u32, BasicBlockId, u32)>>,
    /// Every read of the slot in offset order: (offset, block). A read is what
    /// a declaration has to stay above, and it is recorded per slot because the
    /// value a store writes can serve several lifetimes at once (§9.3).
    reads: BTreeMap<u16, Vec<(u32, BasicBlockId)>>,
    /// SSA values a real local store writes. Such a value already has a
    /// variable binding (the assignment names it), so §9.6 must not also mint a
    /// synthetic temporary for it — that duplicates the expression under an
    /// unresolvable `var:` id.
    stored_values: BTreeSet<u32>,
}

/// One terminator statement phase two still has to publish at the end of
/// its block (§8.2 rule 6).
#[derive(Debug, Clone)]
struct PendingExit {
    /// Block the terminator belongs to.
    block: BasicBlockId,
    /// Statement classification.
    kind: StatementCandidateKind,
    /// Offset of the terminating instruction.
    bytecode_offset: u32,
    /// Expression spelled inside the statement.
    anchor: Option<JavaExpressionId>,
    /// Status the candidate carried.
    status: SemanticNodeStatus,
}

/// Everything phase one and phase two produced (§5.3).
#[derive(Default)]
struct Built {
    candidates: Vec<StatementCandidate>,
    exits: Vec<PendingExit>,
    statements: Vec<JavaStatementSemantic>,
    blocks: Vec<JavaBlockSemantic>,
    body: Option<JavaBlockSemantic>,
    order: BTreeMap<JavaStatementId, StatementOrder>,
    declarations: Vec<VariableDeclarationCandidate>,
    transfers: Vec<ControlTransferCandidate>,
    monitors: Vec<SynchronizedCandidate>,
    asserts: Vec<AssertCandidate>,
    transformations: Vec<StatementTransformation>,
    claims: Vec<NonStatementClaim>,
    compound_assignments: BTreeMap<JavaStatementId, JavaOperator>,
    unaccounted: Vec<JavaExpressionId>,
    elided_returns: Vec<u32>,
    /// Statements and claims by anchor, for the accounting checks.
    anchors: BTreeMap<JavaExpressionId, JavaStatementId>,
    claim_nodes: BTreeSet<JavaExpressionId>,
    /// Next statement ordinal inside each block (§6.1 identity anchor).
    next_block_ordinal: BTreeMap<BasicBlockId, u32>,
    /// Next candidate ordinal inside each block (phase one bookkeeping).
    next_candidate_ordinal: BTreeMap<BasicBlockId, u32>,
    diagnostics: Vec<RecoveryDiagnostic>,
    status: StatementRecoveryStatus,
    stop: Option<String>,
    cancelled: bool,
    abandoned: Vec<BasicBlockId>,
}

impl Built {
    /// Degradation is cumulative and never improves (§16, frozen plan
    /// decision 2).
    fn degrade(&mut self, status: StatementRecoveryStatus) {
        self.status = StatementRecoveryStatus::worst(self.status, status);
    }

    /// Records a finding about one stage decision (§17.3 of JRX-M4-011:
    /// the message names the method and, when known, the offset).
    fn finding(&mut self, severity: FindingSeverity, code: &'static str, message: String) {
        self.finding_at(severity, code, message, None);
    }

    /// Records a finding located at one bytecode offset.
    fn finding_at(
        &mut self,
        severity: FindingSeverity,
        code: &'static str,
        message: String,
        offset: Option<u32>,
    ) {
        let diagnostic = match severity {
            FindingSeverity::Warning => {
                RecoveryDiagnostic::warning(RecoveryStage::Statement, code, message)
            }
            FindingSeverity::Info => {
                RecoveryDiagnostic::info(RecoveryStage::Statement, code, message)
            }
        };
        let mut diagnostic = diagnostic;
        if let Some(offset) = offset {
            diagnostic = diagnostic.with_bytecode_offset(offset);
        }
        self.diagnostics.push(diagnostic);
    }
}

/// Severity vocabulary used while building, mapped onto the subsystem's
/// diagnostic constructors.
///
/// There is no error level here on purpose: an internal-consistency
/// violation is a validator finding (§19), not a stage decision, and the
/// stage may not declare itself wrong while it is still building.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindingSeverity {
    Warning,
    Info,
}

/// The statement stage run for one method.
struct StatementRun<'a> {
    request_input: &'a MethodSemanticInput,
    graph: &'a ExpressionGraph,
    ir: &'a MethodIR,
    ssa: &'a SsaFunction,
    /// Def-use chains, so §9.3 can ask which accesses one definition owns.
    def_use: &'a DefUseInfo,
    options: &'a StatementRecoveryOptions,
    limits: &'a RecoveryLimits,
    cancellation: CancellationToken,
    /// Post-dominance, when M3's pass is decidable (§12.4 needs it).
    post: Option<PostDominatorTree>,
    /// Slot access facts (§9.3).
    facts: SlotFacts,
    /// Aggregate SSA uses per expression node (§7.5, §9.6).
    node_uses: BTreeMap<JavaExpressionId, u32>,
    /// First local slot that is not a parameter slot (§9.4: a parameter is
    /// never declared by a store).
    parameter_slot_end: u16,
    /// Whether the declared return type carries a value (§12.1, §12.3).
    returns_value: Option<bool>,
    /// Whether the class carries any debug metadata at all (§9.3).
    has_debug_metadata: bool,
}

impl<'a> StatementRun<'a> {
    /// Prepares one method: the derived views are computed once so no
    /// per-statement decision re-scans the whole method (§21 memoization).
    fn new(
        input: &'a MethodSemanticInput,
        graph: &'a ExpressionGraph,
        artifacts: Artifacts<'a>,
        options: &'a StatementRecoveryOptions,
        limits: &'a RecoveryLimits,
        cancellation: CancellationToken,
    ) -> Self {
        let Artifacts { ir, ssa, def_use } = artifacts;
        let post = compute_post_dominance(&ir.cfg).result;
        let facts = scan_slots(ir, ssa);
        let node_uses = aggregate_uses(graph, def_use, ssa);
        Self {
            request_input: input,
            graph,
            ir,
            ssa,
            def_use,
            options,
            limits,
            cancellation,
            post,
            facts,
            node_uses,
            parameter_slot_end: parameter_slot_end(input),
            returns_value: descriptor_returns_value(&input.method_descriptor),
            has_debug_metadata: !input.debug_variables.is_empty(),
        }
    }

    /// Runs both phases and assembles the artifact (§5.3).
    ///
    /// The allocation budget is charged for the whole method up front
    /// rather than per statement: the run is an immutable reader of its
    /// own inputs (§20.1 "输入不可变"), and the statement count is bounded
    /// by the number of operations the input can open, so charging that
    /// bound once is both effective and side-effect free (§21).
    fn build(self, budget: &mut RecoveryBudget) -> Built {
        let mut built = Built::default();
        // §4.1 consumes the CFG through the IR copy M3 keeps adjacent to
        // it, so the block order below is the same order the analysis
        // verified.
        let blocks: Vec<(BasicBlockId, &SsaBlock)> = self.walking_blocks();
        let planned: usize = blocks
            .iter()
            .map(|(_, block)| block.operations.len().saturating_add(1))
            .sum();
        let reservation = planned.saturating_mul(STATEMENT_COST_BYTES as usize);
        let reservation = u64::try_from(reservation).unwrap_or(u64::MAX);
        if budget.charge(reservation).is_err() {
            built.stop = Some("recovery allocation budget exhausted".to_string());
            built.finding(
                FindingSeverity::Warning,
                codes::RCV_STMT_006,
                format!(
                    "{}: the recovery allocation budget cannot cover the {} statement positions \
                     of this method (§21); nothing was published",
                    self.request_input.method_label, planned
                ),
            );
            // §21 with §7.3: the expressions that would have opened
            // statements are published as unaccounted, so the accounting
            // check can tell a resource stop from a lost effect.
            built.unaccounted = self.graph.roots.clone();
            built.degrade(StatementRecoveryStatus::Partial);
            return built;
        }
        // Phase one: candidates and non-statement claims, block by block.
        let mut sites_by_block: BTreeMap<BasicBlockId, Vec<OpSite>> = BTreeMap::new();
        let mut walked: Vec<BasicBlockId> = Vec::new();
        for (id, block) in &blocks {
            if self.check_cancelled() {
                built.cancelled = true;
                break;
            }
            if !self.block_is_lifted(*id) {
                // JRX-M3-006 §15: an unlifted block has no trustworthy
                // operation list. One Unknown statement records it (§7.1),
                // the block is marked abandoned, and no semantics are
                // fabricated for the rest (§4.3 rule 2). M3 already said why
                // it stopped; repeating that is the difference between a
                // placeholder naming a missing capability and one naming a
                // missing block.
                built.abandoned.push(*id);
                let offset = self.block_start(*id);
                let reason = self.lifting_refusal(*id);
                self.push_unknown_candidate(
                    *id,
                    offset,
                    &mut built,
                    &format!(
                        "the basic block at offset {offset} was not lifted into IR \
                         ({reason}), so none of its operations could become a \
                         statement (JRX-M3-006 §15)"
                    ),
                );
                continue;
            }
            // Operations first, then the terminator: the terminator
            // statement is the block's last statement (§8.2 rule 6), and
            // its candidate ordinal must reflect that.
            let sites = self.scan_operations(*id, block, &mut built);
            self.scan_terminator(*id, block, &mut built);
            sites_by_block.insert(*id, sites);
        }
        if !built.cancelled {
            // §7.2: an expression that another statement or claim already
            // spells opens no statement of its own. The set must be
            // computed over the whole method, because a value defined in
            // one block may be consumed in another.
            let consumed = self.consumed_nodes(&sites_by_block, &built);
            // Phase two: expression binding, declaration resolution and
            // the sequence build (§5.1).
            for (id, _) in &blocks {
                if self.check_cancelled() {
                    built.cancelled = true;
                    break;
                }
                let empty = Vec::new();
                let sites = sites_by_block.get(id).unwrap_or(&empty);
                self.emit_block(sites, &consumed, &mut built);
                self.emit_exits(*id, &mut built);
                walked.push(*id);
            }
        }
        // The remaining steps run for a cancelled run too: §20.1 keeps the
        // partial artifact, and an unfinished sequence must still be
        // described completely (§19.2 incomplete_statements).
        let walked: Vec<(BasicBlockId, &SsaBlock)> = blocks
            .into_iter()
            .filter(|(id, _)| walked.contains(id))
            .collect();
        pair_monitors(&mut built);
        self.fill_empty_arms(&walked, &mut built);
        self.collect_unaccounted(&mut built);
        built.blocks = self.block_records(&walked, &built);
        built.body = self.body_record(&built);
        if self.options.synthetic_statement_policy != SyntheticStatementPolicy::Preserve {
            // §17.3: hiding needs evidence this stage does not have.
            built.finding(
                FindingSeverity::Info,
                codes::RCV_STMT_005,
                format!(
                    "synthetic policy {} is not applied: {} still publishes the structure \
                     JRX-M4-004 §17.3 can prove",
                    self.options.synthetic_statement_policy.tag(),
                    self.request_input.method_label
                ),
            );
        }
        built
    }

    /// Blocks in the order the sequence is built: reverse post order over
    /// the reachable CFG, which is the deterministic provisional order
    /// §6.3 hands to control-flow recovery.
    fn walking_blocks(&self) -> Vec<(BasicBlockId, &SsaBlock)> {
        let index: BTreeMap<BasicBlockId, &SsaBlock> =
            self.ssa.blocks.iter().map(|b| (b.id, b)).collect();
        self.ir
            .cfg
            .reverse_post_order()
            .into_iter()
            .filter_map(|id| index.get(&id).copied().map(|block| (id, block)))
            .collect()
    }

    /// Cancellation is checked at block boundaries only, so a partially
    /// recovered method keeps what it has (§20.1, §19.3 of JRX-M4-003).
    fn check_cancelled(&self) -> bool {
        super::limits::check_cancelled(&self.cancellation).is_err()
    }

    /// Whether M3 lifted one block completely (§4.2 "IR 是否有效").
    fn block_is_lifted(&self, id: BasicBlockId) -> bool {
        self.ir
            .block(id)
            .is_some_and(|block| matches!(block.lifted, Lifted::Lifted))
    }

    /// M3's own explanation for stopping in this block, verbatim (§4.3 rule 2
    /// keeps the refusal, and a reader of the output cannot consult the IR).
    fn lifting_refusal(&self, id: BasicBlockId) -> String {
        self.ir
            .block(id)
            .map(|block| match &block.lifted {
                Lifted::Unsupported { reason } => reason.clone(),
                Lifted::Lifted => "every instruction lifted".to_string(),
            })
            .unwrap_or_else(|| "the block is absent from the IR".to_string())
    }

    /// §15, §7.1: the monitor and handler-parameter operations are
    /// claimed here so phase two never spells a statement for them.
    fn handle_claimed_effect(&self, id: BasicBlockId, site: &OpSite, built: &mut Built) {
        match site.effect {
            OpEffect::Monitor { exit } => {
                self.record_monitor(id, site.value, site.bytecode_offset, exit, built)
            }
            OpEffect::ExceptionBinding => {
                let nodes = self.bound_nodes(std::iter::once(site.value));
                self.claim(
                    id,
                    site.bytecode_offset,
                    ClaimRole::ExceptionBinding,
                    nodes,
                    built,
                );
            }
            OpEffect::Statement(_) | OpEffect::Internal => {}
        }
    }

    /// Phase one for the operations of one block.
    fn scan_operations(
        &self,
        id: BasicBlockId,
        block: &SsaBlock,
        built: &mut Built,
    ) -> Vec<OpSite> {
        let mut sites = Vec::with_capacity(block.operations.len());
        for value in &block.operations {
            let Some(producer) = self.ssa.value(*value) else {
                continue;
            };
            let offset = producer.source.bytecode_offset;
            let (effect, slot) = self.classify(&producer.operation);
            let site = OpSite {
                block: id,
                value: value.0,
                bytecode_offset: offset,
                slot,
                effect,
            };
            self.record_candidate(id, &site, built);
            self.handle_claimed_effect(id, &site, built);
            self.record_pattern(&producer.operation, offset, built);
            sites.push(site);
        }
        sites
    }

    /// Publishes the phase-one candidate an operation opened (§5.3 step 1,
    /// §7.1). Phase two either turns it into a statement or leaves it
    /// unemitted with the reason in its own record.
    fn record_candidate(&self, id: BasicBlockId, site: &OpSite, built: &mut Built) {
        let kind = match site.effect {
            OpEffect::Statement(kind) => kind,
            // §7.1: a monitor enters as a *candidate*, never as a
            // statement, and the candidate is what records it.
            OpEffect::Monitor { .. } => StatementCandidateKind::Synchronized,
            OpEffect::ExceptionBinding | OpEffect::Internal => return,
        };
        let ordinal = self.next_candidate_ordinal(id, built);
        let expression = self.graph.binding(site.value).cloned();
        let status = if expression.is_some() {
            SemanticNodeStatus::Complete
        } else {
            SemanticNodeStatus::Partial
        };
        built.candidates.push(StatementCandidate {
            block: id,
            block_offset: self.block_start(id),
            ordinal,
            kind,
            bytecode_offset: site.bytecode_offset,
            expression,
            slot: site.slot,
            declared: None,
            origin: self.origin(site.bytecode_offset, id, InferenceKind::DerivedFromAnalysis),
            status,
            emitted: false,
        });
    }

    /// §7.1 classification of one operation, plus the slot it touches.
    fn classify(&self, operation: &IrOperation) -> (OpEffect, Option<u16>) {
        match operation {
            IrOperation::LocalStore { index, .. } => (
                OpEffect::Statement(StatementCandidateKind::Assignment),
                Some(*index),
            ),
            IrOperation::Increment { index, .. } => (
                OpEffect::Statement(StatementCandidateKind::ExpressionStatement),
                Some(*index),
            ),
            IrOperation::Field { kind, .. } => match kind {
                FieldAccessKind::Put | FieldAccessKind::PutStatic => (
                    OpEffect::Statement(StatementCandidateKind::Assignment),
                    None,
                ),
                FieldAccessKind::Get | FieldAccessKind::GetStatic => (OpEffect::Internal, None),
            },
            IrOperation::Array { kind, .. } => match kind {
                ArrayOpKind::Access { store: true, .. } => (
                    OpEffect::Statement(StatementCandidateKind::Assignment),
                    None,
                ),
                // `new int[n]` is not a Java statement expression (§10.1),
                // so an allocation only ever opens a statement through the
                // store or declaration that consumes it.
                ArrayOpKind::Access { store: false, .. }
                | ArrayOpKind::Length
                | ArrayOpKind::NewPrimitive { .. }
                | ArrayOpKind::NewReference { .. }
                | ArrayOpKind::NewMulti { .. } => (OpEffect::Internal, None),
            },
            IrOperation::Call { .. } | IrOperation::ObjectCreation { .. } => (
                OpEffect::Statement(StatementCandidateKind::ExpressionStatement),
                None,
            ),
            IrOperation::Algebraic { opcode, .. } => match *opcode {
                MONITOR_ENTER => (OpEffect::Monitor { exit: false }, None),
                MONITOR_EXIT => (OpEffect::Monitor { exit: true }, None),
                _ => (OpEffect::Internal, None),
            },
            IrOperation::ExceptionFlow { handler_param, .. } => (
                if *handler_param {
                    OpEffect::ExceptionBinding
                } else {
                    OpEffect::Internal
                },
                None,
            ),
            IrOperation::Constant(_)
            | IrOperation::LocalLoad { .. }
            | IrOperation::BlockParam { .. }
            | IrOperation::Phi { .. } => (OpEffect::Internal, None),
        }
    }

    /// Records the synthetic and assert structures the operation is part
    /// of (§16.2, §17.1). Nothing here changes the statement sequence.
    fn record_pattern(&self, operation: &IrOperation, offset: u32, built: &mut Built) {
        match operation {
            IrOperation::Field {
                kind: FieldAccessKind::GetStatic,
                access,
                ..
            } if access.name == ASSERTIONS_DISABLED => {
                // §16.2: the guard alone is not enough evidence — the
                // condition, the AssertionError construction and the throw
                // sit in three places the control-flow and exception stages
                // still have to identify, so the skeleton is reported and
                // the plain structure is kept.
                built.asserts.push(AssertCandidate {
                    bytecode_offset: offset,
                    condition: None,
                    message: None,
                    status: SemanticNodeStatus::Partial,
                    reason: format!(
                        "the assertion guard {} was found at offset {offset}; collapsing the \
                         skeleton needs the branch and exception structure of JRX-M4-005 and \
                         JRX-M4-006 (§16.2)",
                        access.name
                    ),
                });
            }
            IrOperation::Call { site, .. }
                if site.owner.as_deref() == Some(ASSERTION_ERROR) && site.name == "<init>" =>
            {
                built.asserts.push(AssertCandidate {
                    bytecode_offset: offset,
                    condition: None,
                    message: None,
                    status: SemanticNodeStatus::Partial,
                    reason: format!(
                        "an {ASSERTION_ERROR} initializer at offset {offset} is an assert \
                         candidate; the guard evidence of §16.2 is not complete in this block"
                    ),
                });
            }
            IrOperation::Field { access, .. } if is_captured_field(&access.name) => {
                self.note_capture(&access.name, offset, built);
            }
            _ => {}
        }
    }

    /// §17.2: a captured synthetic field is reported only when the policy
    /// asked for something other than plain preservation, and even then
    /// the structure is kept (§17.3).
    fn note_capture(&self, name: &str, offset: u32, built: &mut Built) {
        if self.options.synthetic_statement_policy == SyntheticStatementPolicy::Preserve {
            return;
        }
        built.finding(
            FindingSeverity::Info,
            codes::RCV_STMT_005,
            format!("synthetic capture field {name} at offset {offset} is kept (§17.1)"),
        );
    }

    /// Phase one for one block terminator (§12, §13, §14, §8 of
    /// JRX-M4-005).
    fn scan_terminator(&self, id: BasicBlockId, block: &SsaBlock, built: &mut Built) {
        let Some(source) = self.ir.block(id).and_then(|b| b.terminator_source) else {
            // JRX-M3-006 §7: a lifted block whose last instruction is not a
            // terminator simply *falls through*. There is no terminator
            // statement to publish and nothing was lost, so §8.2 rule 6 is
            // satisfied by publishing nothing here.
            return;
        };
        let offset = source.bytecode_offset;
        match &block.terminator {
            IrTerminator::Branch { condition, .. } => {
                // Prefer the materialized comparison (§8.3): the opcode's
                // relation read on the fall-through arm, which the bare
                // operand list cannot express. Fall back to the raw operands
                // when none was minted (a proven-boolean truth test).
                let nodes = match self.graph.branch_conditions.get(&id.0) {
                    Some(node) => vec![node.clone()],
                    None => self.bound_nodes(condition.iter().map(|value| value.0)),
                };
                self.claim(id, offset, ClaimRole::IfCondition, nodes, built);
            }
            IrTerminator::Switch { selector, .. } => {
                let nodes = self.bound_nodes(std::iter::once(selector.0));
                self.claim(id, offset, ClaimRole::SwitchSelector, nodes, built);
            }
            IrTerminator::Jump { target } => {
                let source_offset = offset;
                let target_offset = self
                    .ir
                    .cfg
                    .block(*target)
                    .map(|block| block.start_offset)
                    .unwrap_or(source_offset);
                let hint = if self.ir.cfg.block(*target).is_none() {
                    TransferHint::Unknown
                } else if target_offset <= source_offset {
                    TransferHint::Backward
                } else {
                    TransferHint::Forward
                };
                // ADR-034: a `goto` alone never proves `break`/`continue`.
                // Only a real jump instruction reaches this arm at all, because
                // a block that merely falls through has no terminator source
                // in JRX-M3-006's lifting (§14.1).
                built.transfers.push(ControlTransferCandidate {
                    source_block: id,
                    source_offset,
                    target_block: *target,
                    target_offset,
                    hint,
                    reason: "the jump target is a control-flow position, and the control \
                             structure that owns it is JRX-M4-005's conclusion (§14.3)"
                        .to_string(),
                });
            }
            IrTerminator::Return { value } => {
                let value = value.map(|id| id.0);
                if value.is_none() && self.elide_void_return(id) {
                    // §12.4 with ADR-036: recorded, never silently gone.
                    built.elided_returns.push(offset);
                    built.transformations.push(StatementTransformation {
                        rule_id: rules::IMPLICIT_RETURN_ELISION.to_string(),
                        input_statements: Vec::new(),
                        output_statements: Vec::new(),
                        preconditions: vec![
                            "the declared return type is void".to_string(),
                            format!("every normal path from the entry passes block @{offset}"),
                            "no value is returned".to_string(),
                        ],
                        provenance: self.origin(offset, id, InferenceKind::StructuralInference),
                    });
                    return;
                }
                let carries_value = value.is_some();
                let nodes = self.bound_nodes(value.into_iter());
                let anchor = nodes.first().cloned();
                // The anchor is spelled *inside* the return statement, so
                // the operation that produced it must not open a second
                // statement (§7.2, §12.3).
                built.claim_nodes.extend(nodes.iter().cloned());
                self.push_terminator_candidate(
                    id,
                    StatementCandidateKind::Return,
                    offset,
                    anchor,
                    carries_value,
                    built,
                );
            }
            IrTerminator::Throw { value } => {
                let nodes = self.bound_nodes(std::iter::once(value.0));
                let anchor = nodes.first().cloned();
                built.claim_nodes.extend(nodes.iter().cloned());
                self.push_terminator_candidate(
                    id,
                    StatementCandidateKind::Throw,
                    offset,
                    anchor,
                    true,
                    built,
                );
            }
            IrTerminator::Unlifted => {
                // Only reachable when M3 reported a terminator source for an
                // unlifted terminator, which the lifting model does not
                // produce for a lifted block: the abandoned-block path in
                // `build` already covered the genuine case (§4.3 rule 2).
            }
        }
    }

    /// Registers a non-statement claim and publishes it (§7.2).
    fn claim(
        &self,
        block: BasicBlockId,
        offset: u32,
        role: ClaimRole,
        nodes: Vec<JavaExpressionId>,
        built: &mut Built,
    ) {
        for node in &nodes {
            built.claim_nodes.insert(node.clone());
        }
        built.claims.push(NonStatementClaim {
            block,
            bytecode_offset: offset,
            role,
            nodes,
        });
    }

    /// Expression nodes the graph binds to a sequence of SSA values, in
    /// the order given and deduplicated (§3.3: the statements reuse the
    /// expression stage's nodes, they never rebuild them).
    fn bound_nodes(&self, values: impl Iterator<Item = u32>) -> Vec<JavaExpressionId> {
        let mut seen = BTreeSet::new();
        let mut nodes = Vec::new();
        for value in values {
            let Some(id) = self.graph.binding(value) else {
                continue;
            };
            if seen.insert(id.clone()) {
                nodes.push(id.clone());
            }
        }
        nodes
    }

    /// §12.4: a void `return` may be omitted only when every normal path
    /// of the method passes through its block, which is exactly the
    /// block's post-dominance over the entry. Without the fact, the
    /// statement is kept (§4.3 rule 4).
    fn elide_void_return(&self, id: BasicBlockId) -> bool {
        self.options.allow_statement_normalization && self.void_return_elision_provable(id)
    }

    /// The pure evidence question of §12.4: a trailing `return;` may be
    /// omitted exactly when *every* path from the entry to the exit passes
    /// through its block — the block's post-dominance over the entry. A
    /// method with an early exit keeps both returns, because dropping the
    /// tail one would let the early arm fall into code it must not reach
    /// (§12.3 rule 5). Without post-dominance facts the statement is kept
    /// (§4.3 rule 4).
    fn void_return_elision_provable(&self, id: BasicBlockId) -> bool {
        if self.returns_value != Some(false) {
            return false;
        }
        let Some(post) = self.post.as_ref() else {
            return false;
        };
        let entry = self.ir.cfg.entry();
        id == entry || post.post_dominates(id, entry)
    }
}

/// How far before its `LocalVariableTable` range a defining store may sit.
///
/// javac opens the range at the instruction *after* the store that brings the
/// variable into scope, so strict equality against the store offset never
/// matches and the first write degrades to a plain assignment (§9.3). The gap is
/// the store instruction's own width: `astore_n` is one byte while the explicit
/// `astore index` form is two, and `wide astore` reaches four (JVMS 6.11-6.12,
/// 6.25). This is the same slack `MethodSemanticInput::debug_name_for_store`
/// grants when it names the assignment target, so the declaration and the
/// reference cannot disagree.
const DEBUG_RANGE_WINDOW: u32 = 4;

/// Whether a `LocalVariableTable` range beginning at `start` identifies the
/// store at `store` as the variable's declaration.
fn debug_range_starts_at_store(start: u32, store: u32) -> bool {
    start == store || (start > store && start - store <= DEBUG_RANGE_WINDOW)
}

/// Computes the slot access facts of §9.3 over the whole method.
fn scan_slots(ir: &MethodIR, ssa: &SsaFunction) -> SlotFacts {
    let mut facts = SlotFacts::default();
    for block in &ssa.blocks {
        let Some(ir_block) = ir.block(block.id) else {
            continue;
        };
        if !matches!(ir_block.lifted, Lifted::Lifted) {
            continue;
        }
        for value in block.operations.iter().chain(block.phis.iter()) {
            let Some(producer) = ssa.value(*value) else {
                continue;
            };
            match &producer.operation {
                IrOperation::LocalStore { index, value } => {
                    let offset = producer.source.bytecode_offset;
                    facts
                        .stores
                        .entry(*index)
                        .or_default()
                        .push((offset, block.id, value.0));
                    facts.stored_values.insert(value.0);
                }
                IrOperation::Increment { index, current, .. } => {
                    let offset = producer.source.bytecode_offset;
                    facts
                        .stores
                        .entry(*index)
                        .or_default()
                        .push((offset, block.id, current.0));
                }
                IrOperation::LocalLoad { index } => {
                    facts
                        .reads
                        .entry(*index)
                        .or_default()
                        .push((producer.source.bytecode_offset, block.id));
                }
                // The entry block's local parameter is the method reading an
                // argument, and a later block's is a slot whose value arrives
                // from several arms; either way the block touches the slot.
                IrOperation::BlockParam {
                    which: BlockParamSource::Local(index),
                    ..
                } => {
                    facts
                        .reads
                        .entry(*index)
                        .or_default()
                        .push((producer.source.bytecode_offset, block.id));
                }
                _ => {}
            }
        }
    }
    // Walk order is the SSA block order, which is offset order; sorting keeps
    // the "first store of a lifetime" query independent of it.
    for stores in facts.stores.values_mut() {
        stores.sort_by_key(|(offset, block, _)| (*offset, block.0));
    }
    for reads in facts.reads.values_mut() {
        reads.sort_by_key(|(offset, block)| (*offset, block.0));
    }
    facts
}

/// Sums the SSA use counts of every value that explains one expression
/// node (§7.5 of JRX-M4-003, §9.6 of this specification).
/// Sums the uses of every SSA value that explains one expression node
/// (§7.5 of JRX-M4-003, §9.6 of this specification).
///
/// Uses by a Phi are skipped: an SSA merge only records that the value
/// reaches a join point and spells no Java text of its own. The question
/// this answers is "how many times would the expression have to appear in
/// the source", which is what both the duplication rule and the temporary
/// policy turn on.
fn aggregate_uses(
    graph: &ExpressionGraph,
    def_use: &DefUseInfo,
    ssa: &SsaFunction,
) -> BTreeMap<JavaExpressionId, u32> {
    let mut uses: BTreeMap<JavaExpressionId, u32> = BTreeMap::new();
    for (value, id) in &graph.value_bindings {
        for site in def_use.uses_of(ValueId(*value)) {
            if matches!(
                ssa.value(site.user).map(|producer| &producer.operation),
                Some(IrOperation::Phi { .. })
            ) {
                continue;
            }
            let entry = uses.entry(id.clone()).or_insert(0);
            *entry = entry.saturating_add(1);
        }
    }
    uses
}

/// The first local slot that no parameter occupies — `this` included
/// (§9.4: a slot the caller already filled is never declared by a store).
/// A zero result means the descriptor was unreadable, in which case no
/// slot is treated as a parameter slot.
pub(crate) fn parameter_slot_end(input: &MethodSemanticInput) -> u16 {
    let Ok(descriptor) = parse_method_descriptor(&input.method_descriptor) else {
        return 0;
    };
    let mut slot: u32 = u32::from(!input.method_is_static);
    for parameter in &descriptor.parameters {
        let wide = matches!(
            parameter,
            FieldType::Base(BaseType::Long) | FieldType::Base(BaseType::Double)
        );
        slot = slot.saturating_add(if wide { 2 } else { 1 });
    }
    u16::try_from(slot).unwrap_or(u16::MAX)
}

/// Whether the declared return type carries a value (§12.1).
fn descriptor_returns_value(text: &str) -> Option<bool> {
    let descriptor = parse_method_descriptor(text).ok()?;
    Some(match descriptor.return_type {
        ReturnType::Void => false,
        ReturnType::Field(_) => true,
    })
}

/// Whether a field name is one of the capture / helper shapes §17.1
/// lists. The test is deliberately name-based and conservative: this
/// stage may report a synthetic structure, it may never act on the report
/// (§17.3).
fn is_captured_field(name: &str) -> bool {
    name.starts_with("this$") || name.starts_with("val$") || name.contains("$switch_map")
}

// ---------------------------------------------------------------------------
// Phase two: expression binding, sequence build, blocks (§5.1, §8.2)
// ---------------------------------------------------------------------------

impl StatementRun<'_> {
    /// Every expression that a statement or a claim already spells,
    /// transitively over the operand edges (§7.2 rule 3, §6.2 of
    /// JRX-M4-003).
    ///
    /// The traversal is a worklist over an arena whose size the budget
    /// bounds, and a node is visited once, so the cost is linear in the
    /// graph even though the operand relation is a DAG (§21 bounded
    /// traversal, no recursion).
    fn consumed_nodes(
        &self,
        sites: &BTreeMap<BasicBlockId, Vec<OpSite>>,
        built: &Built,
    ) -> BTreeSet<JavaExpressionId> {
        let mut seeds: Vec<JavaExpressionId> = built.claim_nodes.iter().cloned().collect();
        for block_sites in sites.values() {
            for site in block_sites {
                if !matches!(site.effect, OpEffect::Statement(_)) {
                    continue;
                }
                if let Some(id) = self.graph.binding(site.value) {
                    seeds.push(id.clone());
                }
            }
        }
        let mut consumed = BTreeSet::new();
        let mut visited: BTreeSet<JavaExpressionId> = seeds.iter().cloned().collect();
        let mut queue: VecDeque<JavaExpressionId> = seeds.iter().cloned().collect();
        while let Some(id) = queue.pop_front() {
            let Some(node) = self.graph.node(&id) else {
                continue;
            };
            for operand in &node.operands {
                consumed.insert(operand.clone());
                if visited.insert(operand.clone()) {
                    queue.push_back(operand.clone());
                }
            }
        }
        consumed
    }

    /// Builds the statement sequence of one block: the candidates of the
    /// block in program order, filtered by §7.2 and §10.1, then published
    /// with their order record (§8.2).
    fn emit_block(
        &self,
        sites: &[OpSite],
        consumed: &BTreeSet<JavaExpressionId>,
        built: &mut Built,
    ) {
        for site in sites {
            match site.effect {
                OpEffect::Statement(kind) => self.emit_operation(site, kind, consumed, built),
                // Monitors and exception bindings were claimed in phase
                // one; the remaining effects are expression internals
                // (§7.3) and open no statement.
                OpEffect::Monitor { .. } | OpEffect::ExceptionBinding | OpEffect::Internal => {}
            }
        }
    }

    /// Publishes the statement one operation opens, or explains why it
    /// does not (§7.2, §10.1, §11, §9).
    fn emit_operation(
        &self,
        site: &OpSite,
        kind: StatementCandidateKind,
        consumed: &BTreeSet<JavaExpressionId>,
        built: &mut Built,
    ) {
        let Some(anchor) = self.graph.binding(site.value) else {
            // §7.1 "Unknown": the operation exists in the IR but the
            // expression stage published nothing for it, so there is no
            // expression to spell. Reporting the operation is the only
            // honest output; substituting an empty statement is forbidden
            // (§4.3 rule 3).
            self.push_unknown_candidate(
                site.block,
                site.bytecode_offset,
                built,
                &format!(
                    "the IR operation at offset {} has no expression node, so no statement could \
                 be spelled for it",
                    site.bytecode_offset
                ),
            );
            return;
        };
        if built.claim_nodes.contains(anchor) {
            // The expression is spelled inside a `return`, a `throw`, a
            // condition, a monitor or a catch binding (§7.2, §12.3, §13).
            self.mark_emitted_for(anchor, kind, built);
            return;
        }
        if self.graph.is_alias(site.value) {
            // §6.3: this operation's value has no node of its own — the node
            // the binding names also explains the value it was folded from
            // (javac's `new`/`<init>`/`append` chain of a concatenation, an
            // implicit widening, an invisible box). The operation is
            // therefore an expression internal (§7.3) and opens no statement:
            // publishing the shared anchor once per bytecode operation it
            // explains is exactly the duplicate evaluation §7.5 forbids, and
            // it used to fail every method that concatenates.
            self.mark_emitted_for(anchor, kind, built);
            return;
        }
        let Some(node) = self.graph.node(anchor) else {
            return;
        };
        let uses = self
            .node_uses
            .get(anchor)
            .copied()
            .unwrap_or(node.use_count);
        let bound = self
            .options
            .temporary_variable_policy
            .binding_required(node, uses);
        // The value is an operand of a statement that spells it (§7.2 rule 3):
        // publishing it again would evaluate it twice. A value a real local store
        // binds to a named variable is already spelled there too, so it needs no
        // synthetic temporary — minting one duplicated the expression under an
        // unresolvable `var:` id (§9.6).
        let bound_to_slot = self.facts.stored_values.contains(&site.value);
        if consumed.contains(anchor) && (!bound || bound_to_slot) {
            return;
        }
        match kind {
            StatementCandidateKind::Assignment if !bound => {
                self.emit_assignment(site, node, anchor, built);
            }
            StatementCandidateKind::Assignment | StatementCandidateKind::ExpressionStatement => {
                if bound {
                    self.emit_temporary(site, node, anchor, built);
                } else if is_statement_expression(&node.expression_kind) {
                    self.publish(
                        site,
                        kind,
                        vec![anchor.clone()],
                        Vec::new(),
                        node.status,
                        built,
                    );
                } else {
                    self.refuse_statement(site, node, anchor, built);
                }
            }
            _ => {
                self.publish(
                    site,
                    kind,
                    vec![anchor.clone()],
                    Vec::new(),
                    node.status,
                    built,
                );
            }
        }
    }

    /// Local, field and array assignment (§11), including the declaration
    /// decision of §9.4 and the compound-assignment proof of §11.4.
    fn emit_assignment(
        &self,
        site: &OpSite,
        node: &ExpressionNode,
        anchor: &JavaExpressionId,
        built: &mut Built,
    ) {
        let plan = site
            .slot
            .map(|slot| self.declaration_plan(site, slot, node))
            .unwrap_or(DeclarationPlan::NotADeclaration);
        let declaration = match plan {
            DeclarationPlan::WithStatement {
                evidence,
                placement,
                variable,
                value,
            } => {
                let id = self.publish(
                    site,
                    StatementCandidateKind::VariableDeclaration,
                    vec![anchor.clone()],
                    vec![variable.clone()],
                    node.status,
                    built,
                );
                let Some(id) = id else { return };
                built.transformations.push(StatementTransformation {
                    rule_id: rules::DECLARATION_INITIALIZER.to_string(),
                    input_statements: vec![id.clone()],
                    output_statements: vec![id.clone()],
                    preconditions: vec![
                        format!(
                            "the write is the first definition of slot {}",
                            site.slot.unwrap_or(SYNTHETIC_SLOT)
                        ),
                        format!("identity evidence is {}", evidence.tag()),
                        "the stored value is not an SSA merge (§9.5)".to_string(),
                    ],
                    provenance: self.origin(
                        site.bytecode_offset,
                        site.block,
                        evidence_inference(evidence),
                    ),
                });
                self.publish_candidate(
                    site,
                    CandidateInfo {
                        statement: Some(&id),
                        value,
                        evidence,
                        placement,
                        variable_kind: JavaVariableKind::Local,
                        variable,
                    },
                    built,
                );
                return;
            }
            DeclarationPlan::CandidateOnly { placement, reason } => {
                // §9.5 with ADR-030: the value a merge feeds is not a
                // declaration, but the variable still needs one, so the
                // candidate is published without a statement and the
                // placement decision is handed to JRX-M4-007.
                Some((placement, reason))
            }
            DeclarationPlan::NotADeclaration => {
                if site.slot.is_some() && self.first_write_of(site) {
                    // §9.4: the write looks like the definition point but
                    // the identity could not be established, so it stays a
                    // plain assignment. This is the ADR-030 case, not an
                    // error, so no degradation follows.
                    built.finding_at(
                        FindingSeverity::Info,
                        codes::RCV_STMT_004,
                        format!(
                            "the first write of slot {} stays an assignment: the variable \
                             identity is not established at offset {}",
                            site.slot.unwrap_or(SYNTHETIC_SLOT),
                            site.bytecode_offset
                        ),
                        Some(site.bytecode_offset),
                    );
                }
                None
            }
        };
        // The write itself is always spelled: as a declaration above, as
        // an assignment here (§9.4 rule 1).
        self.publish(
            site,
            StatementCandidateKind::Assignment,
            vec![anchor.clone()],
            Vec::new(),
            node.status,
            built,
        );
        if let Some((placement, reason)) = declaration {
            self.publish_candidate(
                site,
                CandidateInfo {
                    statement: None,
                    value: node.operands.get(1).cloned(),
                    evidence: DeclarationEvidence::FirstWriteInMethod,
                    placement,
                    variable_kind: JavaVariableKind::Local,
                    variable: self
                        .variable_id(site.slot.unwrap_or(SYNTHETIC_SLOT), site.bytecode_offset),
                },
                built,
            );
            built.finding_at(
                FindingSeverity::Warning,
                codes::RCV_STMT_004,
                format!(
                    "{reason}; the declaration of slot {} is left to JRX-M4-007 (§9.3, ADR-037)",
                    site.slot.unwrap_or(SYNTHETIC_SLOT)
                ),
                Some(site.bytecode_offset),
            );
            built.degrade(StatementRecoveryStatus::Partial);
        }
        self.prove_compound_assignment(site, anchor, built);
    }

    /// §9.6: a shared value whose duplication is forbidden becomes a
    /// temporary binding instead of being written at each use site.
    fn emit_temporary(
        &self,
        site: &OpSite,
        node: &ExpressionNode,
        anchor: &JavaExpressionId,
        built: &mut Built,
    ) {
        let uses = self
            .node_uses
            .get(anchor)
            .copied()
            .unwrap_or(node.use_count);
        let slot = SYNTHETIC_SLOT;
        let variable = self.variable_id(slot, site.bytecode_offset);
        let id = self.publish(
            site,
            StatementCandidateKind::VariableDeclaration,
            vec![anchor.clone()],
            vec![variable.clone()],
            node.status,
            built,
        );
        let Some(id) = id else { return };
        built.transformations.push(StatementTransformation {
            rule_id: rules::TEMPORARY_INTRODUCTION.to_string(),
            input_statements: Vec::new(),
            output_statements: vec![id.clone()],
            preconditions: vec![
                format!("the value has {uses} uses"),
                format!(
                    "duplication is {} for this expression (JRX-M4-003 §7.5)",
                    node.inlining.tag()
                ),
                format!(
                    "the temporary policy is {}",
                    self.options.temporary_variable_policy.tag()
                ),
            ],
            provenance: self.origin(
                site.bytecode_offset,
                site.block,
                InferenceKind::DerivedFromAnalysis,
            ),
        });
        self.publish_candidate(
            site,
            CandidateInfo {
                statement: Some(&id),
                value: Some(anchor.clone()),
                evidence: DeclarationEvidence::SyntheticBinding,
                // The binding is defined here and read wherever the graph
                // shares it; whether that scope is a legal Java scope is
                // the control-flow and variable stages' conclusion (§9.3).
                placement: DeclarationPlacement::NeedsScopeConfirmation,
                variable_kind: JavaVariableKind::Synthetic,
                variable,
            },
            built,
        );
    }

    /// §10.1 with ADR-032: some effectful expressions cannot stand alone
    /// as a Java statement. The value is still accounted for, but the
    /// stage says so instead of fabricating syntax.
    fn refuse_statement(
        &self,
        site: &OpSite,
        node: &ExpressionNode,
        anchor: &JavaExpressionId,
        built: &mut Built,
    ) {
        let pure = node.side_effects.is_pure();
        built.unaccounted.push(anchor.clone());
        if pure {
            // §7.3: pure computation is an expression internal, and
            // JRX-M4-003 already published it where it is used. Nothing
            // observable is lost, so this is not a finding.
            return;
        }
        built.finding_at(
            FindingSeverity::Warning,
            codes::RCV_STMT_001,
            format!(
                "the {} expression at offset {} has effects but is not a legal Java statement \
                 expression (§10.1, ADR-032), so no statement was published for it",
                node.expression_kind.tag(),
                site.bytecode_offset
            ),
            Some(site.bytecode_offset),
        );
        built.degrade(StatementRecoveryStatus::Partial);
    }

    /// §11.4: the compound form is published only with its proof. The
    /// expression arena is never rewritten here — the side table says how
    /// the assignment may be spelled, and the renderer decides.
    fn prove_compound_assignment(
        &self,
        site: &OpSite,
        anchor: &JavaExpressionId,
        built: &mut Built,
    ) {
        if !self.options.allow_statement_normalization {
            return;
        }
        let Some(report) = self.compound_proof(site, anchor) else {
            return;
        };
        match report {
            Ok(operator) => {
                let Some(id) = self.last_statement(built, anchor) else {
                    return;
                };
                built.compound_assignments.insert(id.clone(), operator);
                built.transformations.push(StatementTransformation {
                    rule_id: rules::COMPOUND_ASSIGNMENT.to_string(),
                    input_statements: vec![id],
                    output_statements: Vec::new(),
                    preconditions: vec![
                        format!("the assignment is spelled as `v {operator:?}= expr`"),
                        "the left-hand value is read exactly once (§11.2, §11.4)".to_string(),
                        "the sum is consumed by no other statement (§7.5)".to_string(),
                        "any conversion is the implicit one of JLS 15.26.2 (§11.4)".to_string(),
                    ],
                    provenance: self.origin(site.bytecode_offset, site.block, InferenceKind::DerivedFromAnalysis),
                });
            }
            Err(reason) => built.finding_at(
                FindingSeverity::Info,
                codes::RCV_STMT_003,
                format!(
                    "the assignment at offset {} looks compound-shaped but stays expanded: {reason}",
                    site.bytecode_offset
                ),
                Some(site.bytecode_offset),
            ),
        }
    }

    /// Decides whether one assignment anchor is provably a compound
    /// assignment. `None` means the shape is not compound at all.
    fn compound_proof(
        &self,
        site: &OpSite,
        anchor: &JavaExpressionId,
    ) -> Option<Result<JavaOperator, String>> {
        let node = self.graph.node(anchor)?;
        if node.expression_kind != JavaExpressionKind::Assignment {
            return None;
        }
        if self
            .node_uses
            .get(anchor)
            .copied()
            .unwrap_or(node.use_count)
            != 0
        {
            return Some(Err(
                "the assignment value is consumed by another expression".to_string(),
            ));
        }
        let (target_id, value_id) = (node.operands.first()?, node.operands.get(1)?);
        let target = self.graph.node(target_id)?;
        let value = self.graph.node(value_id)?;
        // §11.1: the slot of the write is the evidence the statement was
        // built from; the graph's own slot map is the fallback for nodes
        // the expression stage recorded.
        let written = site.slot;
        // JLS 15.26.2 defines `a op= b` as `a = (T)(a op b)`, so an
        // *implicit* conversion wrapper is part of the compound form. An
        // explicit cast is source syntax this stage must not reinterpret.
        let mut inner_id = value_id.clone();
        let (inner, narrowed) = match &value.expression_kind {
            JavaExpressionKind::Cast { explicit, .. } => {
                if *explicit {
                    return None;
                }
                let Some(id) = value.operands.first() else {
                    return Some(Err("the conversion has no operand".to_string()));
                };
                inner_id = id.clone();
                (self.graph.node(&inner_id)?, true)
            }
            _ => (value, false),
        };
        let JavaExpressionKind::Binary { operator } = inner.expression_kind else {
            return None;
        };
        // §7.5: rewriting the sum into `v op= expr` removes the node from
        // the statement text, so it may be read by nothing else.
        let inner_uses = self
            .node_uses
            .get(&inner_id)
            .copied()
            .unwrap_or(inner.use_count);
        if inner_uses != 1 {
            return Some(Err(format!(
                "the computed value is read {inner_uses} times, so the compound form would drop \
                 a use (JRX-M4-003 §7.5)"
            )));
        }
        let Some(operator) = compound_form(operator) else {
            return Some(Err(format!("{operator:?} has no compound form")));
        };
        let left_id = inner.operands.first()?;
        let left = self.graph.node(left_id)?;
        let left_uses = self
            .node_uses
            .get(left_id)
            .copied()
            .unwrap_or(left.use_count);
        if left_uses != 1 {
            return Some(Err(format!(
                "the left-hand value of {operator:?} has {left_uses} uses, so the target would \
                 be evaluated more than once"
            )));
        }
        match self.same_target(written, target, left) {
            Some(true) => {}
            Some(false) => {
                return Some(Err(
                    "the read and the write do not address the same variable".to_string(),
                ));
            }
            None => return Some(Err("the target shape is not comparable".to_string())),
        }
        if !narrowed && self.types_conflict(value_id, anchor) {
            return Some(Err(
                "the binary result type differs from the target type with no implicit \
                 conversion present (§11.4)"
                    .to_string(),
            ));
        }
        Some(Ok(operator))
    }

    /// Whether the assignment target and the value being added address
    /// exactly the same variable (§11.4, §11.1, §11.3).
    fn same_target(
        &self,
        written: Option<u16>,
        target: &ExpressionNode,
        read: &ExpressionNode,
    ) -> Option<bool> {
        if matches!(
            (&target.expression_kind, &read.expression_kind),
            (
                JavaExpressionKind::VariableReference { .. },
                JavaExpressionKind::VariableReference { .. }
            )
        ) {
            // §11.1: the slot *is* the identity of a local read, so two
            // references prove nothing until both slots are known.
            let target_slot = written.or(self.graph.local_slots.get(&target.id).copied());
            let read_slot = self.graph.local_slots.get(&read.id).copied();
            return Some(match (target_slot, read_slot) {
                (Some(left), Some(right)) => left == right,
                _ => false,
            });
        }
        if matches!(
            (&target.expression_kind, &read.expression_kind),
            (
                JavaExpressionKind::ArrayAccess,
                JavaExpressionKind::ArrayAccess
            )
        ) {
            // §11.3: array reference *and* index must be the very same
            // expressions, in the same order.
            return Some(target.operands == read.operands);
        }
        same_target_shape(&target.expression_kind, &read.expression_kind)
    }

    /// Whether the stored value and the binary result are *known* to have
    /// different types. An unknown reference is not a conflict: §11.4's
    /// condition is about the conversion the pattern carries, and JLS
    /// 15.26.2 already defines `a op= b` as `a = (T)(a op b)`, so it is
    /// the shape above that proves the conversion consistent — never a
    /// guessed type (JRX-M4-002 §10.5).
    fn types_conflict(&self, value_id: &JavaExpressionId, anchor: &JavaExpressionId) -> bool {
        let (Some(value), Some(assignment)) = (self.graph.node(value_id), self.graph.node(anchor))
        else {
            return false;
        };
        let (left, right) = (&assignment.expression_type, &value.expression_type);
        left.type_id.is_some() && right.type_id.is_some() && left != right
    }
}

// ---------------------------------------------------------------------------
// Declarations, publication and the block assembly (§8, §9, §12, §15)
// ---------------------------------------------------------------------------

/// M3 artifacts the statement run reads, grouped so the constructor stays
/// inside the argument budget (§20). Nothing here is re-derived (§2.2).
struct Artifacts<'a> {
    /// Stackless IR.
    ir: &'a MethodIR,
    /// SSA form.
    ssa: &'a SsaFunction,
    /// Def-use chains.
    def_use: &'a DefUseInfo,
}

/// What §9.3 and §9.4 concluded about one local write.
enum DeclarationPlan {
    /// The write is the definition point: spell `T v = expr;`.
    WithStatement {
        /// How the identity was established.
        evidence: DeclarationEvidence,
        /// Where the declaration may be written.
        placement: DeclarationPlacement,
        /// Variable the statement declares.
        variable: JavaVariableId,
        /// Initializer expression.
        value: Option<JavaExpressionId>,
    },
    /// A declaration is needed but cannot be placed here (§9.5).
    CandidateOnly {
        /// How far the placement decision got.
        placement: DeclarationPlacement,
        /// Why, for the diagnostic (§9.5).
        reason: String,
    },
    /// The write is a plain assignment (§11.1).
    NotADeclaration,
}

/// Everything `publish_candidate` needs beyond the site.
struct CandidateInfo<'b> {
    /// Statement carrying the declaration, when one was published.
    statement: Option<&'b JavaStatementId>,
    /// Initializer expression.
    value: Option<JavaExpressionId>,
    /// Identity evidence.
    evidence: DeclarationEvidence,
    /// Placement decision.
    placement: DeclarationPlacement,
    /// Variable classification (§9.2, ADR-037).
    variable_kind: JavaVariableKind,
    /// Variable identity.
    variable: JavaVariableId,
}

impl StatementRun<'_> {
    /// §9.3 and §9.4, in the order the evidence is trusted: a debug range
    /// start is direct metadata, the first write of a lifetime is structural
    /// inference, and an SSA merge is never a declaration (§9.5).
    ///
    /// A slot is not a variable. `javac` writes several source variables to
    /// one slot one after another, and the debug rows record that as separate
    /// ranges (JVMS 4.7.13 lists live ranges, not identities). Asking "is this
    /// the first write of the slot" therefore made every variable after the
    /// first an assignment to a name no statement had ever declared, and the
    /// `LocalVariableTable` evidence for the later ones - which is exactly the
    /// evidence that says a new lifetime starts here - was never consulted.
    fn declaration_plan(&self, site: &OpSite, slot: u16, node: &ExpressionNode) -> DeclarationPlan {
        let value = node.operands.get(1).cloned();
        if slot < self.parameter_slot_end {
            // §9.4: the caller already wrote this slot; the method
            // signature declares it, not this statement.
            return DeclarationPlan::NotADeclaration;
        }
        // §9.3 direct evidence: the store opens a debug range, so this is
        // where that variable begins - whatever the slot held earlier.
        if let Some(start) = self.declared_range_at(slot, site.bytecode_offset) {
            // §9.3 with §9.5's exception: the metadata says a named local
            // begins at this store. When the value it begins with already has
            // a Java spelling, the source wrote `T v = a ? b : c;` and the
            // statement is the declaration; only a merge with no spelling -
            // the bare phi §9.5 forbids spelling - is handed onward.
            if self.store_is_merge(slot, site) && !self.merge_has_java_shape(node) {
                return DeclarationPlan::CandidateOnly {
                    placement: DeclarationPlacement::Deferred,
                    reason: "the stored value is an SSA merge, and §9.5 forbids turning a merge \
                             into a declaration"
                        .to_string(),
                };
            }
            return DeclarationPlan::WithStatement {
                evidence: DeclarationEvidence::DebugRangeStart,
                placement: self.placement_for(slot, start.saturating_sub(DEBUG_RANGE_WINDOW)),
                variable: self.variable_id(slot, start),
                value,
            };
        }
        if self.lifetime_is_open(slot, site.bytecode_offset) {
            // A range covers this write: the variable already exists, so this
            // is an assignment inside its lifetime (§9.4).
            return DeclarationPlan::NotADeclaration;
        }
        // Between two ranges - and in a slot no row mentions - the write
        // belongs to a compiler temporary whose lifetime starts where the
        // previous row stopped.
        let bound = self.lifetime_bound(slot, site.bytecode_offset);
        let Some((first_block, first_value, first_offset)) = self.first_store_at(slot, bound)
        else {
            return DeclarationPlan::NotADeclaration;
        };
        let changed_hands = first_offset != site.bytecode_offset || first_block != site.block;
        if changed_hands
            && !self
                .request_input
                .starts_slot_fragment(slot, site.bytecode_offset)
        {
            // Not the first write of the lifetime: an assignment inside a
            // variable the slot already carries (§9.4). A write that opens a
            // new lifetime does declare, and the adapter's lifetime table says
            // which writes do - naming and declaring read the same table, so
            // the declaration and every read of the slot inside it agree on the
            // name (§8.10).
            return DeclarationPlan::NotADeclaration;
        }
        // A slot that changed hands carries a different variable from here on,
        // so the two questions below - is the stored value a merge, and does
        // this write dominate the uses of what it stores - belong to this write
        // and not to the one that opened the slot (§9.3).
        let definition = match (changed_hands, self.stored_value_at(slot, site)) {
            (true, Some(value)) => value,
            (true, None) => return DeclarationPlan::NotADeclaration,
            (false, _) => first_value,
        };
        let merged = matches!(
            self.ssa.value(ValueId(definition)).map(|p| &p.operation),
            Some(IrOperation::Phi { .. })
        );
        if merged {
            return DeclarationPlan::CandidateOnly {
                placement: DeclarationPlacement::Deferred,
                reason: "the stored value is an SSA merge, and §9.5 forbids turning a merge \
                         into a declaration"
                    .to_string(),
            };
        }
        // §9.3 without metadata: the first write may stand for the
        // declaration only if every other access to the slot happens in a
        // block this one dominates; otherwise the declaration belongs
        // above the branch and JRX-M4-007 must place it.
        let Some(dominance) = self.request_input.dominance.as_ref() else {
            return DeclarationPlan::CandidateOnly {
                placement: DeclarationPlacement::Deferred,
                reason: "dominance facts are missing, so no declaration position is provable \
                         (§9.3)"
                    .to_string(),
            };
        };
        // The unit the dominance question belongs to is the variable, not the
        // slot and not the value it was initialised from. For the first
        // lifetime of a slot the two coincide, and the definition's own uses are
        // the accesses (JLS 6.4). Where the slot changed hands they do not: the
        // stored value can be a source variable this lifetime merely copies, so
        // the accesses are the ones the slot sees before it is handed on again
        // (§9.3).
        let accesses = if changed_hands {
            self.lifetime_access_blocks(slot, site.bytecode_offset)
        } else {
            self.value_access_blocks(definition, site.block, &dominance.dominators)
        };
        let dominates = accesses
            .iter()
            .all(|access| dominance.dominators.dominates(site.block, *access));
        if !dominates {
            return DeclarationPlan::CandidateOnly {
                placement: DeclarationPlacement::NeedsScopeConfirmation,
                reason: "the first write does not dominate every access to the slot, so the \
                         declaration belongs in a wider scope (§9.3)"
                    .to_string(),
            };
        }
        DeclarationPlan::WithStatement {
            evidence: DeclarationEvidence::FirstWriteInMethod,
            placement: self.placement_for(
                slot,
                if changed_hands {
                    bound.max(site.bytecode_offset)
                } else {
                    bound
                },
            ),
            variable: self.variable_id(slot, site.bytecode_offset),
            value,
        }
    }

    /// The lifetime start the store at `offset` opens, when the debug metadata
    /// says so (§9.3).
    ///
    /// `javac` starts a variable's range at the instruction after the store
    /// that defines it, so the row to look for is the one beginning within one
    /// instruction of the write. The identity is the first range of the
    /// `(slot, name)` group, because that is how JRX-M4-007 groups the
    /// fragments (ADR-037); a later range of the same group is the same
    /// variable re-entering scope, and declaring it twice would not compile.
    fn declared_range_at(&self, slot: u16, offset: u32) -> Option<u32> {
        if !self.options.preserve_debug_variables || !self.has_debug_metadata {
            return None;
        }
        let rows = self
            .request_input
            .debug_variables
            .iter()
            .filter(|fact| fact.slot == slot)
            .collect::<Vec<_>>();
        let fact = rows
            .iter()
            .copied()
            .filter(|fact| debug_range_starts_at_store(fact.start_offset, offset))
            .min_by_key(|fact| fact.start_offset)?;
        let first_start = rows
            .iter()
            .filter(|other| other.name == fact.name)
            .map(|other| other.start_offset)
            .min()
            .unwrap_or(fact.start_offset);
        (first_start == fact.start_offset).then_some(first_start)
    }

    /// Whether a debug range is live at `offset`, meaning the slot already
    /// holds a variable this write merely assigns to (§9.4).
    fn lifetime_is_open(&self, slot: u16, offset: u32) -> bool {
        if !self.options.preserve_debug_variables || !self.has_debug_metadata {
            return false;
        }
        self.request_input.debug_name_for(slot, offset).is_some()
    }

    /// Blocks that read the value this store defines: the accesses one
    /// definition owns, which is what the dominance question of §9.3 is about.
    ///
    /// A merge counts only when it gathers competing definitions. A join that
    /// brings this value back together with an arm from a block this store sits
    /// below - one lifetime re-entering a loop header - is read from inside the
    /// scope the declaration opens, so it says nothing about the position. A
    /// sibling branch carrying a different definition to the same join does:
    /// the name is then read below a branch this write does not dominate, which
    /// is exactly the wider-scope case §9.3 hands to JRX-M4-007.
    fn value_access_blocks(
        &self,
        value: u32,
        site: BasicBlockId,
        dominators: &DominatorTree,
    ) -> BTreeSet<BasicBlockId> {
        self.def_use
            .uses_of(ValueId(value))
            .iter()
            .filter(|access| self.access_competes(access.user, ValueId(value), site, dominators))
            .map(|access| access.block)
            .collect()
    }

    /// Whether a use of the value is an access the store has to dominate.
    /// Anything that is not a merge is; a merge is only when one of its arms
    /// arrives from a block this store does not sit below with a definition
    /// other than this one.
    fn access_competes(
        &self,
        user: ValueId,
        value: ValueId,
        site: BasicBlockId,
        dominators: &DominatorTree,
    ) -> bool {
        match self.ssa.value(user).map(|node| &node.operation) {
            Some(IrOperation::Phi { incoming }) => incoming
                .iter()
                .any(|(from, arm)| *arm != value && !dominators.dominates(*from, site)),
            _ => true,
        }
    }

    /// Where the lifetime opened at `from` gives the slot to the next variable.
    ///
    /// Two events end a lifetime: the adapter's table handing the slot to the
    /// next anonymous local, and a `LocalVariableTable` row beginning, since the
    /// write before that row belongs to a variable the metadata names (§9.3,
    /// JLS 6.4).
    fn lifetime_end(&self, slot: u16, from: u32) -> u32 {
        if !self.options.preserve_debug_variables || !self.has_debug_metadata {
            return u32::MAX;
        }
        let fragment = self
            .request_input
            .slot_fragment_starts(slot)
            .iter()
            .copied()
            .find(|start| *start > from);
        let named = self
            .request_input
            .debug_variables
            .iter()
            .filter(|fact| fact.slot == slot)
            .map(|fact| fact.start_offset)
            .filter(|start| *start > from)
            .min();
        fragment.into_iter().chain(named).min().unwrap_or(u32::MAX)
    }

    /// The blocks that touch `slot` inside the lifetime opening at `from`.
    ///
    /// This is the access set §9.3 asks about: the variable a write declares is
    /// the one the slot holds between this write and the next hand-over, so
    /// neither a later lifetime's reads nor the reads of the value stored belong
    /// to it. The value in particular can be a source variable several
    /// lifetimes copy - a parameter read by two loops' array temporaries - and
    /// its uses then name blocks this write was never expected to dominate,
    /// which suppressed the declaration and left the store a bare assignment to
    /// an undeclared name.
    fn lifetime_access_blocks(&self, slot: u16, from: u32) -> BTreeSet<BasicBlockId> {
        let end = self.lifetime_end(slot, from);
        let inside = |offset: &u32| *offset >= from && *offset < end;
        self.facts
            .stores
            .get(&slot)
            .into_iter()
            .flat_map(|stores| stores.iter())
            .filter(|(offset, _, _)| inside(offset))
            .map(|(_, block, _)| *block)
            .chain(
                self.facts
                    .reads
                    .get(&slot)
                    .into_iter()
                    .flat_map(|reads| reads.iter())
                    .filter(|(offset, _)| inside(offset))
                    .map(|(_, block)| *block),
            )
            .collect()
    }

    /// Where the lifetime containing `offset` begins, for the structural
    /// reading of §9.3: after the last range the slot already gave up.
    fn lifetime_bound(&self, slot: u16, offset: u32) -> u32 {
        if !self.options.preserve_debug_variables || !self.has_debug_metadata {
            return 0;
        }
        self.request_input
            .debug_variables
            .iter()
            .filter(|fact| fact.slot == slot)
            .map(|fact| fact.start_offset.saturating_add(fact.length))
            .filter(|end| *end <= offset)
            .max()
            .unwrap_or(0)
    }

    /// The first store of `slot` at or after `bound`: (block, stored value,
    /// offset).
    fn first_store_at(&self, slot: u16, bound: u32) -> Option<(BasicBlockId, u32, u32)> {
        self.facts
            .stores
            .get(&slot)?
            .iter()
            .find(|(offset, _, _)| *offset >= bound)
            .map(|(offset, block, value)| (*block, *value, *offset))
    }

    /// The value the store at this site writes, when the site is one.
    fn stored_value_at(&self, slot: u16, site: &OpSite) -> Option<u32> {
        self.facts
            .stores
            .get(&slot)?
            .iter()
            .find(|(offset, block, _)| *offset == site.bytecode_offset && *block == site.block)
            .map(|(_, _, value)| *value)
    }

    /// §9.5's exception the rule itself implies: what the rule forbids is
    /// spelling a *bare* phi, and a merge the expression stage already gave a
    /// Java shape to - a recovered ternary, a short-circuit chain - is not one.
    /// `boolean v = a ? b : c;` is exactly what the source wrote, so the store
    /// may open the declaration; a merge that is still a residual belongs to
    /// control-flow recovery and stays a candidate.
    fn merge_has_java_shape(&self, node: &ExpressionNode) -> bool {
        node.operands
            .get(1)
            .and_then(|id| self.graph.node(id))
            .is_some_and(|value| {
                !value.is_residual() && value.status == SemanticNodeStatus::Complete
            })
    }

    /// §9.5: whether this store writes an SSA merge.
    fn store_is_merge(&self, slot: u16, site: &OpSite) -> bool {
        self.stored_value_at(slot, site).is_some_and(|value| {
            matches!(
                self.ssa.value(ValueId(value)).map(|p| &p.operation),
                Some(IrOperation::Phi { .. })
            )
        })
    }

    /// §9.3: one write site and one lifetime means the statement itself
    /// is the whole declaration; more writes mean later assignments exist
    /// whose scope the variable stage has to confirm.
    fn placement_for(&self, slot: u16, bound: u32) -> DeclarationPlacement {
        let writes = self
            .facts
            .stores
            .get(&slot)
            .map(|stores| {
                stores
                    .iter()
                    .filter(|(offset, _, _)| *offset >= bound)
                    .count()
            })
            .unwrap_or(0);
        if writes <= 1 {
            DeclarationPlacement::WithStatement
        } else {
            DeclarationPlacement::NeedsScopeConfirmation
        }
    }

    /// Whether this site is the first write of its lifetime (§9.4 evidence).
    fn first_write_of(&self, site: &OpSite) -> bool {
        let Some(slot) = site.slot else {
            return false;
        };
        let bound = self.lifetime_bound(slot, site.bytecode_offset);
        self.first_store_at(slot, bound)
            .is_some_and(|(block, _, offset)| block == site.block && offset == site.bytecode_offset)
    }

    /// Variable identity of one slot lifetime fragment (JRX-M4-007 §6).
    fn variable_id(&self, slot: u16, start_offset: u32) -> JavaVariableId {
        SemanticIdBuilder::variable_id(self.context(), slot, start_offset)
    }

    /// Identity context of this method.
    fn context(&self) -> &str {
        &self.request_input.method_context
    }

    /// Leader offset of one block, the statement identity anchor.
    fn block_start(&self, id: BasicBlockId) -> u32 {
        self.ir
            .cfg
            .block(id)
            .map(|block| block.start_offset)
            .unwrap_or(0)
    }

    /// Evidence of one statement (§4.2 "Source Provenance 是否保留").
    fn origin(&self, offset: u32, block: BasicBlockId, inference: InferenceKind) -> SemanticOrigin {
        let context = self.context();
        SemanticOrigin::new(
            vec![
                SourceOrigin::bytecode(offset),
                SourceOrigin::block(context, self.block_start(block)),
            ],
            inference,
        )
    }

    /// Statement ordinal bookkeeping inside one block (§6.1 anchor).
    fn next_statement_ordinal(&self, id: BasicBlockId, built: &mut Built) -> u32 {
        let entry = built.next_block_ordinal.entry(id).or_insert(0);
        let ordinal = *entry;
        *entry = ordinal.saturating_add(1);
        ordinal
    }

    /// Candidate ordinal bookkeeping inside one block (§5.3).
    fn next_candidate_ordinal(&self, id: BasicBlockId, built: &mut Built) -> u32 {
        let entry = built.next_candidate_ordinal.entry(id).or_insert(0);
        let ordinal = *entry;
        *entry = ordinal.saturating_add(1);
        ordinal
    }

    /// Marks every phase-one candidate the published statement represents
    /// (§5.3). A creation and its initializer share one anchor expression,
    /// so one statement can represent two candidates, and a candidate that
    /// phase two decided against stays unemitted on purpose.
    fn mark_emitted_for(
        &self,
        anchor: &JavaExpressionId,
        published: StatementCandidateKind,
        built: &mut Built,
    ) {
        for candidate in &mut built.candidates {
            if !candidate.emitted
                && candidate.expression.as_ref() == Some(anchor)
                && candidate_matches(published, candidate.kind)
            {
                candidate.emitted = true;
            }
        }
    }

    /// The statement that published this anchor expression.
    fn last_statement(&self, built: &Built, anchor: &JavaExpressionId) -> Option<JavaStatementId> {
        built.anchors.get(anchor).cloned()
    }

    /// §12, §13: the terminator candidate becomes the block's last
    /// statement, with the anchor expression spelled inside it.
    fn push_terminator_candidate(
        &self,
        id: BasicBlockId,
        kind: StatementCandidateKind,
        offset: u32,
        anchor: Option<JavaExpressionId>,
        needs_anchor: bool,
        built: &mut Built,
    ) {
        let ordinal = self.next_candidate_ordinal(id, built);
        let status = if !needs_anchor {
            // A void `return;` has no expression at all (§12.1), so the
            // missing anchor is the expected shape, not a gap.
            SemanticNodeStatus::Complete
        } else if anchor.is_some() {
            SemanticNodeStatus::Complete
        } else {
            // §12.3 rule 4: the exit still exists even when the value it
            // carries could not be spelled, so the statement is published
            // without an anchor and the stage says so.
            built.degrade(StatementRecoveryStatus::Partial);
            SemanticNodeStatus::Partial
        };
        built.exits.push(PendingExit {
            block: id,
            kind,
            bytecode_offset: offset,
            anchor: anchor.clone(),
            status,
        });
        built.candidates.push(StatementCandidate {
            block: id,
            block_offset: self.block_start(id),
            ordinal,
            kind,
            bytecode_offset: offset,
            expression: anchor,
            slot: None,
            declared: None,
            origin: self.origin(offset, id, InferenceKind::DerivedFromAnalysis),
            status,
            emitted: false,
        });
    }

    /// §7.1 "Unknown": a structure this stage cannot spell is published
    /// as one Unknown statement, and the finding says why (§4.3).
    fn push_unknown_candidate(
        &self,
        id: BasicBlockId,
        offset: u32,
        built: &mut Built,
        reason: &str,
    ) {
        let candidate_ordinal = self.next_candidate_ordinal(id, built);
        let block_offset = self.block_start(id);
        let statement_ordinal = self.next_statement_ordinal(id, built);
        let statement_id =
            SemanticIdBuilder::statement_id(self.context(), block_offset, statement_ordinal);
        let mut statement = JavaStatementSemantic::new(
            statement_id.clone(),
            JavaStatementKind::Unknown,
            self.origin(offset, id, InferenceKind::StructuralInference),
            SemanticNodeStatus::Partial,
        );
        statement.uncertainty.push(SemanticUncertainty {
            reason: UncertaintyReason::UnsupportedOpcodeSemantics,
            description: reason.to_string(),
            affected_sources: vec![SourceOrigin::bytecode(offset)],
        });
        if self
            .push_statement(&statement_id, id, statement_ordinal, offset, None, built)
            .is_none()
        {
            // The resource stop already owns the finding; give the
            // ordinal back so the sequence stays gap-free (§19.1 order).
            built.next_block_ordinal.insert(id, statement_ordinal);
            return;
        }
        built.candidates.push(StatementCandidate {
            block: id,
            block_offset,
            ordinal: candidate_ordinal,
            kind: StatementCandidateKind::Unknown,
            bytecode_offset: offset,
            expression: None,
            slot: None,
            declared: None,
            origin: self.origin(offset, id, InferenceKind::StructuralInference),
            status: SemanticNodeStatus::Partial,
            emitted: true,
        });
        built.statements.push(statement);
        built.degrade(StatementRecoveryStatus::Partial);
        built.finding_at(
            FindingSeverity::Warning,
            codes::RCV_STMT_001,
            format!("{}: {reason}", self.request_input.method_label),
            Some(offset),
        );
    }

    /// Publishes the terminator statements of one block after its
    /// operation statements, which is the program order §8.2 rule 6 asks
    /// for and what makes a `return` the last statement of its block.
    fn emit_exits(&self, id: BasicBlockId, built: &mut Built) {
        let all = std::mem::take(&mut built.exits);
        let (mine, rest): (Vec<PendingExit>, Vec<PendingExit>) =
            all.into_iter().partition(|exit| exit.block == id);
        built.exits = rest;
        for exit in mine {
            let expressions: Vec<JavaExpressionId> = exit.anchor.clone().into_iter().collect();
            let ordinal = self.next_statement_ordinal(id, built);
            let block_offset = self.block_start(id);
            let statement_id =
                SemanticIdBuilder::statement_id(self.context(), block_offset, ordinal);
            if self
                .push_statement(
                    &statement_id,
                    id,
                    ordinal,
                    exit.bytecode_offset,
                    exit.anchor.as_ref(),
                    built,
                )
                .is_none()
            {
                built.next_block_ordinal.insert(id, ordinal);
                return;
            }
            let anchor = exit.anchor.clone();
            let mut statement = JavaStatementSemantic::new(
                statement_id.clone(),
                self.statement_kind(exit.kind, &expressions, id),
                self.origin(exit.bytecode_offset, id, InferenceKind::DerivedFromAnalysis),
                exit.status,
            );
            statement.expressions = expressions;
            built.statements.push(statement);
            if let Some(anchor) = anchor {
                self.mark_emitted_for(&anchor, exit.kind, built);
            }
        }
    }

    /// §15: a monitor operation is claimed and reported, never turned
    /// into a `synchronized` statement here (ADR-035, §15.3).
    fn record_monitor(
        &self,
        block: BasicBlockId,
        value: u32,
        offset: u32,
        exit: bool,
        built: &mut Built,
    ) {
        let nodes = self.bound_nodes(std::iter::once(value));
        let role = if exit {
            ClaimRole::MonitorExit
        } else {
            ClaimRole::MonitorEnter
        };
        let lock = nodes.first().cloned();
        self.claim(block, offset, role, nodes, built);
        built.monitors.push(SynchronizedCandidate {
            bytecode_offset: offset,
            opcode: if exit { MONITOR_EXIT } else { MONITOR_ENTER },
            lock_expression: lock,
            paired_offset: None,
            status: SemanticNodeStatus::Partial,
            reason: if exit {
                "a monitorexit on its own does not identify the region it closes; the pairing \
                 and the exceptional exits belong to JRX-M4-006 (§15.3)"
                    .to_string()
            } else {
                "a monitorenter alone does not establish all exit paths or the exceptional \
                 release, which §15.3 requires before a synchronized statement is produced \
                 (ADR-035)"
                    .to_string()
            },
        });
        built.degrade(StatementRecoveryStatus::Partial);
        built.finding_at(
            FindingSeverity::Warning,
            codes::RCV_STMT_001,
            format!(
                "the monitor {} at offset {offset} of {} is kept as a candidate, not a statement \
                 (§15.3)",
                if exit { "exit" } else { "enter" },
                self.request_input.method_label
            ),
            Some(offset),
        );
    }

    /// Publishes one statement and its order record (§6.1, §6.3, §21).
    fn publish(
        &self,
        site: &OpSite,
        kind: StatementCandidateKind,
        expressions: Vec<JavaExpressionId>,
        declared: Vec<JavaVariableId>,
        status: SemanticNodeStatus,
        built: &mut Built,
    ) -> Option<JavaStatementId> {
        let ordinal = self.next_statement_ordinal(site.block, built);
        let block_offset = self.block_start(site.block);
        let id = SemanticIdBuilder::statement_id(self.context(), block_offset, ordinal);
        // The resource gate lives in `push_statement`: when it stops the
        // run, this statement is simply not published (§21).
        self.push_statement(
            &id,
            site.block,
            ordinal,
            site.bytecode_offset,
            expressions.first(),
            built,
        )?;
        let mut statement = JavaStatementSemantic::new(
            id.clone(),
            self.statement_kind(kind, &expressions, site.block),
            self.origin(
                site.bytecode_offset,
                site.block,
                InferenceKind::DerivedFromAnalysis,
            ),
            status,
        );
        statement.expressions = expressions;
        statement.declared = declared;
        for anchor in &statement.expressions {
            if let Some(node) = self.graph.node(anchor)
                && node.status != SemanticNodeStatus::Complete
            {
                statement.uncertainty.push(SemanticUncertainty {
                    reason: UncertaintyReason::LostSourceInformation,
                    description: format!(
                        "the anchor expression {anchor} is {} in the expression graph",
                        node.status.tag()
                    ),
                    affected_sources: vec![SourceOrigin::bytecode(site.bytecode_offset)],
                });
            }
        }
        let anchor_for_order = statement.expressions.first().cloned();
        built.statements.push(statement);
        // The candidate list mirrors the discovery order (§5.3): mark the
        // candidates this statement published.
        if let Some(anchor) = anchor_for_order {
            self.mark_emitted_for(&anchor, kind, built);
        }
        Some(id)
    }

    /// §6.2 classification of a published statement from the candidate
    /// kind and the anchor it spells.
    fn statement_kind(
        &self,
        kind: StatementCandidateKind,
        expressions: &[JavaExpressionId],
        _block: BasicBlockId,
    ) -> JavaStatementKind {
        match kind {
            StatementCandidateKind::VariableDeclaration => JavaStatementKind::VariableDeclaration,
            StatementCandidateKind::Return => JavaStatementKind::Return {
                carries_value: !expressions.is_empty(),
            },
            StatementCandidateKind::Throw => JavaStatementKind::Throw,
            StatementCandidateKind::Empty => JavaStatementKind::Empty,
            StatementCandidateKind::Unknown => JavaStatementKind::Unknown,
            StatementCandidateKind::Assignment
            | StatementCandidateKind::ExpressionStatement
            | StatementCandidateKind::ControlTransfer
            | StatementCandidateKind::Synchronized
            | StatementCandidateKind::Assert => JavaStatementKind::Expression,
        }
    }

    /// Records one declaration candidate (§9.2, deliverable 5).
    fn publish_candidate(&self, site: &OpSite, info: CandidateInfo<'_>, built: &mut Built) {
        let slot = site.slot.unwrap_or(SYNTHETIC_SLOT);
        let definition = format!("{}#v{}", self.context(), site.value);
        let mut local_slots = vec![slot];
        if info
            .value
            .as_ref()
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| {
                matches!(
                    node.expression_type.display_name.as_deref(),
                    Some("long") | Some("double")
                )
            })
            && slot != SYNTHETIC_SLOT
        {
            // A `long`/`double` local occupies two slots (§9.2).
            local_slots.push(slot.saturating_add(1));
        }
        let declaration_id = SemanticIdBuilder::declaration_id(
            self.context(),
            if info.variable_kind == JavaVariableKind::Synthetic {
                "temporary"
            } else {
                "local"
            },
            &format!("s{slot}"),
            &format!("@{}", site.bytecode_offset),
        );
        let confidence = info.evidence.confidence();
        let variable_type = info
            .value
            .as_ref()
            .and_then(|id| self.graph.node(id))
            .map(|node| node.expression_type.clone())
            .unwrap_or_else(JavaTypeRef::unknown);
        let status = if info.placement == DeclarationPlacement::Deferred {
            SemanticNodeStatus::Partial
        } else {
            SemanticNodeStatus::Complete
        };
        built.declarations.push(VariableDeclarationCandidate {
            declaration_id,
            variable_id: info.variable.clone(),
            statement: info.statement.cloned(),
            ssa_definitions: vec![definition],
            local_slots,
            variable_type,
            initializer: info.value.clone(),
            confidence,
            status,
            placement: info.placement,
            evidence: info.evidence,
            variable_kind: info.variable_kind,
        });
    }

    /// Bookkeeping shared by every published statement: the identity, the
    /// order record, the anchor map, and the resource gates (§21).
    fn push_statement(
        &self,
        id: &JavaStatementId,
        block: BasicBlockId,
        ordinal: u32,
        bytecode_offset: u32,
        anchor: Option<&JavaExpressionId>,
        built: &mut Built,
    ) -> Option<u32> {
        let count = u32::try_from(built.statements.len()).unwrap_or(u32::MAX);
        let limit = self.options.effective_statement_limit(self.limits);
        if built.stop.is_none() && usize::try_from(count).unwrap_or(usize::MAX) >= limit {
            built.stop = Some(format!("statement limit {limit} exhausted"));
            built.finding_at(
                FindingSeverity::Warning,
                codes::RCV_STMT_006,
                format!(
                    "{}: statement recovery stopped at the {limit} statement budget (§21); the \
                     statements published so far are kept",
                    self.request_input.method_label
                ),
                Some(bytecode_offset),
            );
            built.degrade(StatementRecoveryStatus::Partial);
        }
        if built.stop.is_some() {
            return None;
        }
        // The instruction the statement came from always bounds the span;
        // an anchor closure can only widen it (§4.2 rule 3).
        let closure = self.span_of(anchor);
        let instruction_end = bytecode_offset.saturating_add(1);
        let start = Some(
            closure
                .0
                .map_or(bytecode_offset, |value| value.min(bytecode_offset)),
        );
        let end = Some(
            closure
                .1
                .map_or(instruction_end, |value| value.max(instruction_end)),
        );
        built.order.insert(
            id.clone(),
            StatementOrder {
                sequence_index: u32::try_from(built.statements.len()).unwrap_or(u32::MAX),
                block_ordinal: ordinal,
                source_block_id: Some(format!("@{}", self.block_start(block))),
                bytecode_start: start,
                bytecode_end: end,
            },
        );
        if let Some(anchor) = anchor {
            built.anchors.insert(anchor.clone(), id.clone());
        }
        Some(count)
    }

    /// Bytecode span of one statement: the offsets of the anchor's whole
    /// operand closure (§6.3, §4.2 rule 3).
    fn span_of(&self, anchor: Option<&JavaExpressionId>) -> (Option<u32>, Option<u32>) {
        let Some(anchor) = anchor else {
            return (None, None);
        };
        let mut start: Option<u32> = None;
        let mut end: Option<u32> = None;
        let mut visited = BTreeSet::new();
        let mut queue: VecDeque<JavaExpressionId> = VecDeque::new();
        queue.push_back(anchor.clone());
        visited.insert(anchor.clone());
        while let Some(id) = queue.pop_front() {
            let Some(node) = self.graph.node(&id) else {
                continue;
            };
            if let Some(offset) = node.bytecode_offset {
                start = Some(start.map_or(offset, |value| value.min(offset)));
                end = Some(end.map_or(offset, |value| value.max(offset)));
            }
            for operand in &node.operands {
                if visited.insert(operand.clone()) {
                    queue.push_back(operand.clone());
                }
            }
        }
        (start, end)
    }

    /// §6.2: an arm the bytecode proves empty. The rule is narrow on
    /// purpose: a branch whose target is also its fall-through cannot have
    /// contained a statement, and the position still has to exist in the
    /// Java block, so one empty statement is published there.
    fn fill_empty_arms(&self, blocks: &[(BasicBlockId, &SsaBlock)], built: &mut Built) {
        if built.stop.is_some() {
            return;
        }
        let mut arms: Vec<(BasicBlockId, u32)> = Vec::new();
        let entry = self.ir.cfg.entry();
        for (id, block) in blocks {
            if *id == entry {
                continue;
            }
            let IrTerminator::Branch {
                target,
                fall_through,
                ..
            } = &block.terminator
            else {
                continue;
            };
            if target != fall_through || target != id {
                continue;
            }
            let offset = self
                .ir
                .block(*id)
                .and_then(|block| block.terminator_source)
                .map(|source| source.bytecode_offset)
                .unwrap_or(self.block_start(*id));
            arms.push((*id, offset));
        }
        for (id, offset) in arms {
            if self.block_has_statements(id, built) {
                continue;
            }
            let ordinal = {
                let entry = built.next_block_ordinal.entry(id).or_insert(0);
                let ordinal = *entry;
                *entry = ordinal.saturating_add(1);
                ordinal
            };
            let block_offset = self.block_start(id);
            let statement_id =
                SemanticIdBuilder::statement_id(self.context(), block_offset, ordinal);
            if self
                .push_statement(&statement_id, id, ordinal, offset, None, built)
                .is_none()
            {
                continue;
            }
            let mut statement = JavaStatementSemantic::new(
                statement_id.clone(),
                JavaStatementKind::Empty,
                self.origin(offset, id, InferenceKind::StructuralInference),
                SemanticNodeStatus::Complete,
            );
            statement.uncertainty.push(SemanticUncertainty {
                reason: UncertaintyReason::LostSourceInformation,
                description: "the bytecode proves the branch arm held no statement; whether the \
                 source wrote `;` or `{}` is not recoverable (§6.2)"
                    .to_string(),
                affected_sources: vec![SourceOrigin::bytecode(offset)],
            });
            built.statements.push(statement);
            built.transformations.push(StatementTransformation {
                rule_id: rules::EMPTY_ARM_PLACEHOLDER.to_string(),
                input_statements: Vec::new(),
                output_statements: vec![statement_id],
                preconditions: vec![
                    "the branch target equals its fall-through".to_string(),
                    "the block contributed no other statement".to_string(),
                ],
                provenance: self.origin(offset, id, InferenceKind::StructuralInference),
            });
        }
    }

    /// Whether a block already published at least one statement.
    fn block_has_statements(&self, id: BasicBlockId, built: &Built) -> bool {
        let anchor = format!("@{}", self.block_start(id));
        built
            .order
            .values()
            .any(|order| order.source_block_id.as_deref() == Some(anchor.as_str()))
    }

    /// Roots that neither a statement nor a claim accounts for (§7.3).
    ///
    /// The set is *not* a failure list: a pure computation root is exactly
    /// what §7.3 says should never become a statement, and an expression
    /// only the analysis reads has no source spelling at all. It is
    /// published so the quality stage (§10 of JRX-M4-010) can count what
    /// the bytecode knew and the source never wrote.
    fn collect_unaccounted(&self, built: &mut Built) {
        for root in &self.graph.roots {
            if built.anchors.contains_key(root)
                || built.claim_nodes.contains(root)
                || built.unaccounted.contains(root)
            {
                continue;
            }
            built.unaccounted.push(root.clone());
        }
        built
            .unaccounted
            .sort_by(|left, right| left.as_str().cmp(right.as_str()));
        built.unaccounted.dedup();
    }

    /// One recovered Java block per reachable CFG block (§8.1).
    fn block_records(
        &self,
        blocks: &[(BasicBlockId, &SsaBlock)],
        built: &Built,
    ) -> Vec<JavaBlockSemantic> {
        blocks
            .iter()
            .map(|(id, _)| {
                let block_offset = self.block_start(*id);
                let anchor = format!("@{block_offset}");
                let statements: Vec<JavaStatementId> = built
                    .order
                    .iter()
                    .filter(|(_, order)| order.source_block_id.as_deref() == Some(anchor.as_str()))
                    .map(|(statement_id, order)| (order.sequence_index, statement_id.clone()))
                    .collect::<Vec<(u32, JavaStatementId)>>()
                    .into_iter()
                    .map(|(_, statement_id)| statement_id)
                    .collect();
                let status = if self
                    .ir
                    .block(*id)
                    .is_some_and(|block| matches!(block.lifted, Lifted::Lifted))
                {
                    SemanticNodeStatus::Complete
                } else {
                    SemanticNodeStatus::Partial
                };
                JavaBlockSemantic {
                    block_id: SemanticIdBuilder::block_id(self.context(), &anchor),
                    statements,
                    // §9.3 with ADR-037: scopes are the variable stage's
                    // conclusion, so none is fabricated here.
                    scope_id: None,
                    source_blocks: vec![anchor],
                    origin: SemanticOrigin::new(
                        vec![SourceOrigin::block(self.context(), block_offset)],
                        InferenceKind::DerivedFromAnalysis,
                    ),
                    status,
                }
            })
            .collect()
    }

    /// The method body block: every statement in provisional sequence
    /// order (§6.3, §8.2 rule 7).
    fn body_record(&self, built: &Built) -> Option<JavaBlockSemantic> {
        if built.statements.is_empty() && built.blocks.is_empty() {
            return None;
        }
        let mut ordered: Vec<(u32, JavaStatementId)> = built
            .order
            .iter()
            .map(|(id, order)| (order.sequence_index, id.clone()))
            .collect();
        ordered.sort_by_key(|(index, _)| *index);
        let source_blocks: Vec<String> = built
            .blocks
            .iter()
            .map(|block| block.source_blocks.join("+"))
            .collect();
        let multi_block = built.blocks.len() > 1;
        let status = if multi_block || built.stop.is_some() {
            SemanticNodeStatus::Partial
        } else {
            SemanticNodeStatus::Complete
        };
        let body = JavaBlockSemantic {
            block_id: SemanticIdBuilder::block_id(self.context(), "body"),
            statements: ordered.into_iter().map(|(_, id)| id).collect(),
            scope_id: None,
            source_blocks,
            origin: SemanticOrigin::new(
                vec![SourceOrigin::block(self.context(), 0)],
                InferenceKind::DerivedFromAnalysis,
            ),
            status,
        };
        Some(body)
    }
}

/// Pairs each `monitorenter` candidate with the first later
/// `monitorexit` in the same bytecode range (§15.2). Unpaired operations
/// keep their reason text.
fn pair_monitors(built: &mut Built) {
    let mut exits: Vec<(u32, bool)> = built
        .monitors
        .iter()
        .filter(|monitor| monitor.opcode == MONITOR_EXIT)
        .map(|monitor| (monitor.bytecode_offset, false))
        .collect();
    exits.sort();
    for monitor in built.monitors.iter_mut() {
        if monitor.opcode != MONITOR_ENTER {
            continue;
        }
        let offset = monitor.bytecode_offset;
        let paired = exits
            .iter_mut()
            .find(|(exit, used)| *exit > offset && !*used)
            .map(|(exit, used)| {
                *used = true;
                *exit
            });
        monitor.paired_offset = paired;
    }
}

/// The evidence a declaration position rests on maps onto the inference
/// kind that produced it (§9.3, JRX-M4-002 §11.2).
fn evidence_inference(evidence: DeclarationEvidence) -> InferenceKind {
    match evidence {
        DeclarationEvidence::DebugRangeStart => InferenceKind::DirectMetadata,
        DeclarationEvidence::FirstWriteInMethod => InferenceKind::StructuralInference,
        DeclarationEvidence::SyntheticBinding => InferenceKind::DerivedFromAnalysis,
    }
}

/// Whether a published statement represents a phase-one candidate
/// (§5.3). A declaration is the assignment candidate spelled with a type,
/// so the two kinds represent each other; nothing else does.
fn candidate_matches(published: StatementCandidateKind, candidate: StatementCandidateKind) -> bool {
    if published == candidate {
        return true;
    }
    matches!(
        (published, candidate),
        (
            StatementCandidateKind::VariableDeclaration,
            StatementCandidateKind::Assignment | StatementCandidateKind::ExpressionStatement
        ) | (
            StatementCandidateKind::Assignment | StatementCandidateKind::ExpressionStatement,
            StatementCandidateKind::VariableDeclaration
        )
    )
}

/// The compound form of a binary operator, `None` when Java has none
/// (§11.4).
fn compound_form(operator: JavaOperator) -> Option<JavaOperator> {
    Some(match operator {
        JavaOperator::Add => JavaOperator::AddAssign,
        JavaOperator::Subtract => JavaOperator::SubtractAssign,
        JavaOperator::Multiply => JavaOperator::MultiplyAssign,
        JavaOperator::Divide => JavaOperator::DivideAssign,
        JavaOperator::Remainder => JavaOperator::RemainderAssign,
        JavaOperator::BitAnd => JavaOperator::BitAndAssign,
        JavaOperator::BitOr => JavaOperator::BitOrAssign,
        JavaOperator::BitXor => JavaOperator::BitXorAssign,
        JavaOperator::LeftShift => JavaOperator::LeftShiftAssign,
        JavaOperator::RightShift => JavaOperator::RightShiftAssign,
        JavaOperator::UnsignedRightShift => JavaOperator::UnsignedRightShiftAssign,
        _ => return None,
    })
}

/// Whether two field-access shapes address the same field of the same
/// receiver (§11.2).
///
/// `Some(true)` proves it, `Some(false)` refutes it, `None` means the
/// shapes are not comparable — and an unproven case is never turned into a
/// compound assignment (§11.4, §19.3). Locals and array elements are
/// answered by `StatementRun::same_target`, which can read the slot and
/// the operand lists the shapes alone do not carry (§11.1, §11.3).
fn same_target_shape(target: &JavaExpressionKind, read: &JavaExpressionKind) -> Option<bool> {
    let (
        JavaExpressionKind::FieldAccess {
            target: left_target,
            owner: left_owner,
            name: left_name,
            is_super: left_super,
            ..
        },
        JavaExpressionKind::FieldAccess {
            target: right_target,
            owner: right_owner,
            name: right_name,
            is_super: right_super,
            ..
        },
    ) = (target, read)
    else {
        return None;
    };
    // The receiver must be the very same expression node, which is what a
    // `dup` proves in the IR (JRX-M4-003 §7.5).
    let same_owner = match (left_owner, right_owner) {
        (Some(left), Some(right)) => left == right,
        (None, None) => true,
        _ => false,
    };
    Some(
        left_target == right_target
            && left_name == right_name
            && left_super == right_super
            && same_owner,
    )
}

/// §10.1: the expression forms Java allows as a statement. The list is
/// the JLS `StatementExpression` grammar, and it is deliberately closed:
/// an array creation, a cast, a comparison or an arithmetic node is not a
/// statement no matter how readable the text would look (ADR-032).
fn is_statement_expression(kind: &JavaExpressionKind) -> bool {
    match kind {
        JavaExpressionKind::Assignment
        | JavaExpressionKind::CompoundAssignment { .. }
        | JavaExpressionKind::MethodInvocation(..)
        | JavaExpressionKind::ConstructorInvocation(..)
        | JavaExpressionKind::NewObject { .. } => true,
        JavaExpressionKind::Unary { operator } => matches!(
            operator,
            JavaOperator::PreIncrement
                | JavaOperator::PostIncrement
                | JavaOperator::PreDecrement
                | JavaOperator::PostDecrement
        ),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Validation (§19)
// ---------------------------------------------------------------------------

/// The eleven validator categories of §19.1.
///
/// Each category is a statement about the *published* artifact, so the
/// checks read the result, the graph and the input — never the builder's
/// private bookkeeping. That is what makes them a check: §19.3 forbids
/// repairing anything found here, and a check that shared the builder's
/// intermediate state could not tell a wrong conclusion from a wrong
/// temporary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StatementValidationCode {
    /// `StatementIdentityValidator`: identifiers are unique and well formed.
    Identity,
    /// `StatementOrderValidator`: the sequence is one consistent order (§6.3).
    Order,
    /// `ExpressionReferenceValidator`: every expression reference resolves.
    ExpressionReference,
    /// `DeclarationValidator`: declaration candidates are legal (§9).
    Declaration,
    /// `AssignmentValidator`: assignment targets are established (§11).
    Assignment,
    /// `ReturnValidator`: returns match the declared return type (§12).
    Return,
    /// `ThrowValidator`: thrown expressions are exception expressions (§13).
    Throw,
    /// `ControlTransferValidator`: transfer targets are traceable (§14).
    ControlTransfer,
    /// `ScopeValidator`: no scope or control reference is invented (§3.6).
    Scope,
    /// `SideEffectValidator`: no observable effect was dropped (§3.7).
    SideEffect,
    /// `ProvenanceValidator`: every statement maps back to the input (§4.2).
    Provenance,
}

impl StatementValidationCode {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Identity => "identity",
            Self::Order => "order",
            Self::ExpressionReference => "expression-reference",
            Self::Declaration => "declaration",
            Self::Assignment => "assignment",
            Self::Return => "return",
            Self::Throw => "throw",
            Self::ControlTransfer => "control-transfer",
            Self::Scope => "scope",
            Self::SideEffect => "side-effect",
            Self::Provenance => "provenance",
        }
    }

    /// The code a validator finding carries.
    ///
    /// Same rule as JRX-M4-003 §17.3: a validator failure is an internal
    /// consistency violation of this subsystem, so it is `CV-RCV-INT-001`.
    /// Degradation of a *result* is reported by the stage codes instead.
    pub fn diagnostic_code(self) -> &'static str {
        let _ = self;
        codes::RCV_INT_001
    }
}

/// One validator finding (§19.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementValidationIssue {
    /// Category that produced the finding.
    pub category: StatementValidationCode,
    /// Statement the finding is about, when it is about a single one.
    pub statement: Option<JavaStatementId>,
    /// Deterministic detail text.
    pub message: String,
}

/// §19.2 validation status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum StatementValidationStatus {
    /// Every category holds and nothing is incomplete.
    Valid,
    /// Every category holds, with findings that only annotate.
    ValidWithWarnings,
    /// Integrity holds, but some statements are known to be incomplete.
    Partial,
    /// An integrity constraint is violated.
    Invalid,
}

impl StatementValidationStatus {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::ValidWithWarnings => "valid-with-warnings",
            Self::Partial => "partial",
            Self::Invalid => "invalid",
        }
    }
}

/// §19.2 validation result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementValidationResult {
    /// Aggregated state of the eleven categories.
    pub status: StatementValidationStatus,
    /// Integrity violations; each one fails the stage.
    pub errors: Vec<StatementValidationIssue>,
    /// Findings that annotate the result without invalidating it.
    pub warnings: Vec<StatementValidationIssue>,
    /// Statements knowingly published incomplete (§16).
    pub incomplete_statements: Vec<JavaStatementId>,
}

impl StatementValidationResult {
    /// Whether the artifact is both valid and free of findings.
    pub fn is_clean(&self) -> bool {
        self.status == StatementValidationStatus::Valid
    }
}

/// Accumulator shared by the eleven checks.
#[derive(Debug, Default)]
struct Findings {
    errors: Vec<StatementValidationIssue>,
    warnings: Vec<StatementValidationIssue>,
    incomplete: Vec<JavaStatementId>,
}

impl Findings {
    /// Records an integrity violation.
    fn error(
        &mut self,
        category: StatementValidationCode,
        statement: Option<JavaStatementId>,
        message: impl Into<String>,
    ) {
        self.errors.push(StatementValidationIssue {
            category,
            statement,
            message: message.into(),
        });
    }

    /// Records a finding that only annotates the result.
    fn warning(
        &mut self,
        category: StatementValidationCode,
        statement: Option<JavaStatementId>,
        message: impl Into<String>,
    ) {
        self.warnings.push(StatementValidationIssue {
            category,
            statement,
            message: message.into(),
        });
    }
}

/// The §19.1 validator.
///
/// Checks only, never repairs (§19.3): whatever comes out of here is a
/// statement about the published structure, and the caller decides what
/// the run status becomes.
pub struct StatementValidator<'a> {
    result: &'a StatementRecoveryResult,
    graph: &'a ExpressionGraph,
    input: &'a MethodSemanticInput,
}

impl<'a> StatementValidator<'a> {
    /// Validates one published statement structure.
    pub fn new(
        result: &'a StatementRecoveryResult,
        graph: &'a ExpressionGraph,
        input: &'a MethodSemanticInput,
    ) -> Self {
        Self {
            result,
            graph,
            input,
        }
    }

    /// Runs the eleven categories in declaration order.
    pub fn validate(&self) -> StatementValidationResult {
        let mut findings = Findings::default();
        self.check_identity(&mut findings);
        self.check_order(&mut findings);
        self.check_expression_references(&mut findings);
        self.check_declarations(&mut findings);
        self.check_assignments(&mut findings);
        self.check_returns(&mut findings);
        self.check_throws(&mut findings);
        self.check_control_transfers(&mut findings);
        self.check_scopes(&mut findings);
        self.check_side_effects(&mut findings);
        self.check_provenance(&mut findings);
        for statement in &self.result.statements {
            if statement.status != SemanticNodeStatus::Complete || !statement.uncertainty.is_empty()
            {
                findings.incomplete.push(statement.statement_id.clone());
            }
        }
        let status = if !findings.errors.is_empty() {
            StatementValidationStatus::Invalid
        } else if !findings.incomplete.is_empty() {
            StatementValidationStatus::Partial
        } else if !findings.warnings.is_empty() {
            StatementValidationStatus::ValidWithWarnings
        } else {
            StatementValidationStatus::Valid
        };
        StatementValidationResult {
            status,
            errors: findings.errors,
            warnings: findings.warnings,
            incomplete_statements: findings.incomplete,
        }
    }

    /// §19.1 `StatementIdentityValidator`: identifiers are unique, well
    /// formed, and consistent with the order record they pair with.
    fn check_identity(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Identity;
        let mut seen: BTreeSet<&JavaStatementId> = BTreeSet::new();
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            if !id.is_well_formed() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "statement identity is malformed",
                );
            }
            if !seen.insert(id) {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "statement identity is duplicated",
                );
            }
            let Some(order) = self.result.order.get(id) else {
                continue;
            };
            // The identity encodes `@<block offset>#<ordinal>`; if the
            // order record says otherwise the same statement would be
            // addressable in two ways (§6.1, §6.3).
            let Some((_, tail)) = id.as_str().rsplit_once('@') else {
                continue;
            };
            let block = order
                .source_block_id
                .as_deref()
                .unwrap_or_default()
                .trim_start_matches('@')
                .to_string();
            let expected = format!("{block}#{}", order.block_ordinal);
            if tail != expected {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "statement identity anchor `@{tail}` disagrees with its order record \
                         `@{expected}`"
                    ),
                );
            }
        }
        let mut blocks: BTreeSet<&JavaStatementId> = BTreeSet::new();
        for block in &self.result.blocks {
            if !block.block_id.is_well_formed() {
                findings.error(CATEGORY, None, "block identity is malformed");
            }
            if !blocks.insert(&block.block_id) {
                findings.error(
                    CATEGORY,
                    None,
                    format!("block identity {} is duplicated", block.block_id),
                );
            }
        }
        if let Some(body) = &self.result.body {
            if blocks.contains(&body.block_id) {
                findings.error(
                    CATEGORY,
                    None,
                    "the method body block shares an identity with a basic block",
                );
            }
            if !body.block_id.is_well_formed() {
                findings.error(CATEGORY, None, "method body identity is malformed");
            }
        }
    }

    /// §19.1 `StatementOrderValidator`: one total order, no gaps, and no
    /// reordering of the sequence this stage proved (§8.3).
    fn check_order(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Order;
        let mut indices: BTreeSet<u32> = BTreeSet::new();
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            let Some(order) = self.result.order.get(id) else {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "statement has no order record (§6.3)",
                );
                continue;
            };
            if !indices.insert(order.sequence_index) {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!("sequence index {} is used twice", order.sequence_index),
                );
            }
            if let (Some(start), Some(end)) = (order.bytecode_start, order.bytecode_end)
                && start > end
            {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!("bytecode span {start}..{end} is inverted"),
                );
            }
        }
        for id in self.result.order.keys() {
            if self.result.statement(id).is_none() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "order record refers to a statement that was not published",
                );
            }
        }
        let mut by_block: BTreeMap<String, Vec<(u32, u32)>> = BTreeMap::new();
        for order in self.result.order.values() {
            let key = order.source_block_id.clone().unwrap_or_default();
            by_block
                .entry(key)
                .or_default()
                .push((order.block_ordinal, order.sequence_index));
        }
        for (block, mut entries) in by_block {
            entries.sort();
            for position in 0..entries.len() {
                let (ordinal, index) = entries[position];
                if u32::try_from(position).unwrap_or(u32::MAX) != ordinal {
                    findings.error(
                        CATEGORY,
                        None,
                        format!("block {block} has a gap in its statement ordinals"),
                    );
                }
                if position > 0 && entries[position - 1].1 > index {
                    findings.error(
                        CATEGORY,
                        None,
                        format!("block {block} lists its statements out of sequence order"),
                    );
                }
            }
        }
        let Some(body) = &self.result.body else {
            return;
        };
        let mut expected: Vec<&JavaStatementId> = self
            .result
            .statements
            .iter()
            .map(|item| &item.statement_id)
            .collect();
        expected.sort_by_key(|id| {
            self.result
                .order
                .get(id)
                .map(|order| order.sequence_index)
                .unwrap_or(u32::MAX)
        });
        if body.statements.iter().collect::<Vec<&JavaStatementId>>() != expected {
            findings.error(
                CATEGORY,
                None,
                "the method body does not present the statements in recorded sequence order (§6.3)",
            );
        }
    }

    /// The expressions a declaration gives a name to.
    ///
    /// §7.5 forbids publishing one expression twice because the second spelling
    /// would evaluate it again. A value the source bound to a local is the
    /// exception the AST layer already relies on: `record_materialized_values`
    /// renders every later read as that local's name, so the two `return future;`
    /// arms of a diamond each print `future` and the allocation is spelled once.
    /// Reporting those as an error failed the whole method and dropped its body.
    fn materialized_values(&self) -> BTreeSet<JavaExpressionId> {
        let mut named: BTreeSet<JavaExpressionId> = BTreeSet::new();
        for declaration in &self.result.declarations {
            let Some(initializer) = &declaration.initializer else {
                continue;
            };
            // A declaration anchors on the write itself, so the value later reads
            // print is the assignment's right-hand side (ast.rs
            // `declaration_value` unwraps it the same way).
            let value = match self.graph.node(initializer) {
                Some(node) if matches!(node.expression_kind, JavaExpressionKind::Assignment) => {
                    node.operands.get(1).cloned()
                }
                _ => Some(initializer.clone()),
            };
            if let Some(value) = value {
                named.insert(value);
            }
        }
        named
    }

    /// §19.1 `ExpressionReferenceValidator`: statements reuse the graph
    /// (§3.3) and never publish one expression twice (§7.5).
    fn check_expression_references(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::ExpressionReference;
        let named = self.materialized_values();
        let mut owners: BTreeMap<&JavaExpressionId, &JavaStatementId> = BTreeMap::new();
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            for expression in &statement.expressions {
                if self.graph.node(expression).is_none() {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        format!("expression reference {expression} does not resolve in the graph"),
                    );
                }
                if let Some(previous) = owners.insert(expression, id) {
                    if named.contains(expression) {
                        continue;
                    }
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        format!(
                            "expression {expression} is published by two statements ({} and \
                             {}), which would evaluate it twice (§7.5)",
                            previous, id
                        ),
                    );
                }
            }
            let count = statement.expressions.len();
            match &statement.statement_kind {
                JavaStatementKind::Empty | JavaStatementKind::Unknown if count != 0 => {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        "an empty or unknown statement must not publish expressions",
                    );
                }
                JavaStatementKind::Return {
                    carries_value: false,
                } if count != 0 => {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        "a void return must not publish an expression (§12.1)",
                    );
                }
                JavaStatementKind::Expression
                | JavaStatementKind::VariableDeclaration
                | JavaStatementKind::Return {
                    carries_value: true,
                }
                | JavaStatementKind::Throw
                    if count == 0 =>
                {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        "this statement form needs the expression it spells (§6.1)",
                    );
                }
                _ => {}
            }
        }
    }

    /// §19.1 `DeclarationValidator`: the candidate contract of §9.2 holds
    /// against the published statements.
    fn check_declarations(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Declaration;
        let mut variables: BTreeSet<&JavaVariableId> = BTreeSet::new();
        for candidate in &self.result.declarations {
            if !variables.insert(&candidate.variable_id) {
                findings.error(
                    CATEGORY,
                    candidate.statement.clone(),
                    format!(
                        "variable {} is declared twice (§9.2)",
                        candidate.variable_id
                    ),
                );
            }
            if candidate.local_slots.is_empty() {
                findings.error(
                    CATEGORY,
                    candidate.statement.clone(),
                    "declaration candidate names no slot (§9.2)",
                );
            }
            match (candidate.placement, &candidate.statement) {
                (DeclarationPlacement::Deferred, Some(id)) => findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "a deferred declaration candidate must not carry a statement (§9.3)",
                ),
                (DeclarationPlacement::WithStatement, None) => findings.error(
                    CATEGORY,
                    None,
                    "a declaration placed with its statement must reference one (§9.3)",
                ),
                (DeclarationPlacement::WithStatement, Some(id)) => {
                    match self.result.statement(id) {
                        Some(statement)
                            if statement.statement_kind
                                != JavaStatementKind::VariableDeclaration =>
                        {
                            findings.error(
                                CATEGORY,
                                Some(id.clone()),
                                "the statement carrying a declaration is not a declaration",
                            );
                        }
                        None => findings.error(
                            CATEGORY,
                            Some(id.clone()),
                            "declaration candidate references a statement that was not published",
                        ),
                        Some(_) => {}
                    }
                }
                (DeclarationPlacement::NeedsScopeConfirmation, _)
                | (DeclarationPlacement::Deferred, None) => {}
            }
        }
        for statement in &self.result.statements {
            if statement.statement_kind != JavaStatementKind::VariableDeclaration {
                continue;
            }
            let id = &statement.statement_id;
            if statement.declared.is_empty() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "a declaration statement declares no variable (§9.2)",
                );
            }
            for variable in &statement.declared {
                if !self
                    .result
                    .declarations
                    .iter()
                    .any(|candidate| candidate.variable_id == *variable)
                {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        format!("declared variable {variable} has no declaration candidate (§9.2)"),
                    );
                }
            }
        }
    }

    /// §19.1 `AssignmentValidator`: the target identity §11.1 requires.
    fn check_assignments(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Assignment;
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            let Some(expression) = statement.expressions.first() else {
                continue;
            };
            let Some(node) = self.graph.node(expression) else {
                continue;
            };
            let wrong_shape = node.expression_kind != JavaExpressionKind::Assignment;
            if let Some(operator) = self
                .result
                .compound_assignments
                .get(id)
                .filter(|_| wrong_shape)
            {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "compound operator {operator:?} was recorded for a {} expression \
                         (§11.4)",
                        node.expression_kind.tag()
                    ),
                );
            }
            if node.expression_kind != JavaExpressionKind::Assignment {
                continue;
            }
            if node.operands.len() != 2 {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "an assignment must spell exactly a target and a value, found {}",
                        node.operands.len()
                    ),
                );
                continue;
            }
            let target = &node.operands[0];
            let Some(target_node) = self.graph.node(target) else {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "the assignment target does not resolve (§11.1)",
                );
                continue;
            };
            if matches!(
                target_node.expression_kind,
                JavaExpressionKind::VariableReference { .. }
            ) && !self.graph.local_slots.contains_key(target)
            {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "the assignment target is a variable reference with no known slot (§11.1)",
                );
            }
            if matches!(
                target_node.expression_kind,
                JavaExpressionKind::Literal(..)
                    | JavaExpressionKind::Binary { .. }
                    | JavaExpressionKind::MethodInvocation(..)
            ) {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "{} cannot be an assignment target (§11)",
                        target_node.expression_kind.tag()
                    ),
                );
            }
        }
    }

    /// §19.1 `ReturnValidator`: the value form matches the descriptor, and
    /// no exit swallows reachable code (§12.3 rule 5).
    fn check_returns(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Return;
        let returns_value = descriptor_returns_value(&self.input.method_descriptor);
        let mut last_in_block: BTreeMap<String, (u32, JavaStatementId)> = BTreeMap::new();
        for (id, order) in &self.result.order {
            let key = order.source_block_id.clone().unwrap_or_default();
            let entry = last_in_block
                .entry(key)
                .or_insert((order.block_ordinal, id.clone()));
            if order.block_ordinal > entry.0 {
                *entry = (order.block_ordinal, id.clone());
            }
        }
        for statement in &self.result.statements {
            let JavaStatementKind::Return { carries_value } = statement.statement_kind else {
                continue;
            };
            let id = &statement.statement_id;
            if let Some(expected) = returns_value
                && carries_value != expected
            {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "the descriptor returns {} but this return carries {}value (§12.3)",
                        if expected { "a value" } else { "void" },
                        if carries_value { "" } else { "no " }
                    ),
                );
            }
            let block = self
                .result
                .order
                .get(id)
                .and_then(|order| order.source_block_id.clone())
                .unwrap_or_default();
            if let Some((_, last)) = last_in_block.get(&block)
                && last != id
            {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "a return must be the last statement of its block (§12.3)",
                );
            }
        }
    }

    /// §19.1 `ThrowValidator` (§13.1, §13.2, §13.3).
    fn check_throws(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Throw;
        for statement in &self.result.statements {
            if statement.statement_kind != JavaStatementKind::Throw {
                continue;
            }
            let id = &statement.statement_id;
            let Some(expression) = statement.expressions.first() else {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "a throw statement spells exactly one expression (§13.1)",
                );
                continue;
            };
            if statement.expressions.len() != 1 {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "a throw statement spells exactly one expression (§13.1)",
                );
            }
            let Some(node) = self.graph.node(expression) else {
                continue;
            };
            if matches!(node.expression_kind, JavaExpressionKind::Literal(..)) {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "a literal can never be a thrown exception (§13.2)",
                );
            }
            if node.is_residual() {
                findings.warning(
                    CATEGORY,
                    Some(id.clone()),
                    "the thrown expression was not recovered, so its exception type is \
                     unconfirmed (§13.2)",
                );
            }
        }
    }

    /// §19.1 `ControlTransferValidator` with ADR-034 and §15.3: nothing
    /// that needs a control structure may be published here, and every
    /// candidate must name a real block (AC-008).
    fn check_control_transfers(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::ControlTransfer;
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            match statement.statement_kind {
                JavaStatementKind::Break
                | JavaStatementKind::Continue
                | JavaStatementKind::Synchronized
                | JavaStatementKind::Assert
                | JavaStatementKind::Labeled => findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "statement recovery may not publish a control transfer, monitor or label \
                     structure (ADR-034, ADR-035, §16.2)",
                ),
                JavaStatementKind::If { .. }
                | JavaStatementKind::Switch { .. }
                | JavaStatementKind::While
                | JavaStatementKind::DoWhile
                | JavaStatementKind::For
                | JavaStatementKind::EnhancedFor
                | JavaStatementKind::Try => findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "structured control flow is JRX-M4-005's conclusion, not this stage's (§2.2)",
                ),
                _ => {}
            }
        }
        for candidate in &self.result.transfers {
            if self
                .input
                .ir
                .as_ref()
                .and_then(|ir| ir.block(candidate.target_block))
                .is_none()
            {
                findings.error(
                    CATEGORY,
                    None,
                    format!(
                        "control transfer candidate at offset {} addresses a block that is not \
                         in the method (AC-008)",
                        candidate.source_offset
                    ),
                );
            }
        }
    }

    /// §19.1 `ScopeValidator` with §3.6 and ADR-037: this stage proposes,
    /// it does not bind, so any scope or control reference is invented.
    fn check_scopes(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Scope;
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            if let Some(control) = &statement.control {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "statement references control structure {control}, which JRX-M4-005 has \
                         not published"
                    ),
                );
            }
            if !statement.children.is_empty() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "nested statement structure is JRX-M4-005's conclusion (§2.2)",
                );
            }
        }
        for block in self.result.blocks.iter().chain(self.result.body.iter()) {
            if block.scope_id.is_some() {
                findings.error(
                    CATEGORY,
                    None,
                    format!(
                        "block {} carries a scope, which JRX-M4-007 owns (§3.6, ADR-037)",
                        block.block_id
                    ),
                );
            }
        }
    }

    /// §19.1 `SideEffectValidator` with §3.7 and ADR-033: no observable
    /// effect may be lost between the IR and the sequence.
    fn check_side_effects(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::SideEffect;
        let published: BTreeSet<JavaExpressionId> = self
            .result
            .statements
            .iter()
            .flat_map(|statement| statement.expressions.iter().cloned())
            .collect();
        let claimed: BTreeSet<JavaExpressionId> = self
            .result
            .claims
            .iter()
            .flat_map(|claim| claim.nodes.iter().cloned())
            .collect();
        let reported: BTreeSet<JavaExpressionId> =
            self.result.unaccounted.iter().cloned().collect();
        let seeds: Vec<JavaExpressionId> =
            published.iter().chain(claimed.iter()).cloned().collect();
        let consumed = operand_closure(&seeds, self.graph);
        let abandoned: BTreeSet<BasicBlockId> =
            self.result.abandoned_blocks.iter().copied().collect();
        let (Some(ssa), Some(def_use)) = (self.input.ssa.as_ref(), self.input.def_use.as_ref())
        else {
            findings.error(
                CATEGORY,
                None,
                "side-effect accounting needs the SSA arena and def-use (§4.3)",
            );
            return;
        };
        for block in &ssa.blocks {
            if abandoned.contains(&block.id) {
                // Reported by the stage as one Unknown statement plus the
                // capability finding; the validator must not double it.
                continue;
            }
            for value in &block.operations {
                let Some(producer) = ssa.value(*value) else {
                    continue;
                };
                if !operation_has_effects(&producer.operation) {
                    continue;
                }
                let offset = producer.source.bytecode_offset;
                let unused = def_use.use_count(ValueId(value.0)) == 0;
                let Some(id) = self.graph.binding(value.0) else {
                    findings.error(
                        CATEGORY,
                        None,
                        format!(
                            "the effect at offset {offset} binds to no expression node, so no \
                             statement can perform it (§3.7)"
                        ),
                    );
                    continue;
                };
                if published.contains(id)
                    || claimed.contains(id)
                    || reported.contains(id)
                    || consumed.contains(id)
                {
                    continue;
                }
                findings.error(
                    CATEGORY,
                    None,
                    format!(
                        "the effect at offset {offset} (expression {id}{}) is performed by no \
                         statement and claimed by no control structure (§3.7, §10.3)",
                        if unused { ", result unused" } else { "" }
                    ),
                );
            }
        }
    }

    /// §19.1 `ProvenanceValidator` with §4.2 rule 3 and §18.2.
    fn check_provenance(&self, findings: &mut Findings) {
        const CATEGORY: StatementValidationCode = StatementValidationCode::Provenance;
        let code_length = self.input.ir.as_ref().map_or(0, |ir| ir.cfg.code_length());
        for statement in &self.result.statements {
            let id = &statement.statement_id;
            if statement.origin.sources.is_empty() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "statement keeps no provenance (§4.2)",
                );
            }
            let Some(order) = self.result.order.get(id) else {
                continue;
            };
            for bound in [order.bytecode_start, order.bytecode_end]
                .into_iter()
                .flatten()
            {
                if bound > code_length {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        format!("bytecode offset {bound} is outside the Code attribute"),
                    );
                }
            }
            if statement.statement_kind == JavaStatementKind::Unknown
                && statement.uncertainty.is_empty()
            {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    "an unknown statement must carry the reason it is unknown (§4.3)",
                );
            }
            for expression in &statement.expressions {
                let Some(offset) = self
                    .graph
                    .node(expression)
                    .and_then(|node| node.bytecode_offset)
                else {
                    continue;
                };
                let inside = match (order.bytecode_start, order.bytecode_end) {
                    (Some(start), Some(end)) => offset >= start && offset <= end,
                    _ => true,
                };
                if !inside {
                    findings.error(
                        CATEGORY,
                        Some(id.clone()),
                        format!(
                            "expression {expression} comes from offset {offset}, outside the \
                             span its statement records (§4.2 rule 3)"
                        ),
                    );
                }
            }
        }
        for transformation in &self.result.transformations {
            if transformation.rule_id.is_empty() {
                findings.error(
                    CATEGORY,
                    None,
                    "transformation rule has no identifier (§18.2)",
                );
            }
            if transformation.preconditions.is_empty() {
                findings.error(
                    CATEGORY,
                    None,
                    format!(
                        "transformation {} recorded no precondition (§18.2)",
                        transformation.rule_id
                    ),
                );
            }
            if transformation.rule_id != rules::IMPLICIT_RETURN_ELISION
                && transformation.input_statements.is_empty()
                && transformation.output_statements.is_empty()
            {
                findings.error(
                    CATEGORY,
                    None,
                    format!(
                        "transformation {} neither consumed nor produced a statement, which is \
                         a silent discard (§18.2)",
                        transformation.rule_id
                    ),
                );
            }
        }
        for offset in &self.result.elided_returns {
            if *offset >= code_length {
                findings.error(
                    CATEGORY,
                    None,
                    format!("elided return offset {offset} is outside the Code attribute"),
                );
            }
        }
        if !self.result.elided_returns.is_empty()
            && !self
                .result
                .transformations
                .iter()
                .any(|item| item.rule_id == rules::IMPLICIT_RETURN_ELISION)
        {
            findings.error(
                CATEGORY,
                None,
                "a return was elided without a transformation record (§12.4, §18.2)",
            );
        }
    }
}

/// Transitive operand set of the given expressions (JRX-M4-003 §6.2),
/// computed with a worklist so the check cannot recurse without a bound.
fn operand_closure(
    seeds: &[JavaExpressionId],
    graph: &ExpressionGraph,
) -> BTreeSet<JavaExpressionId> {
    let mut closure = BTreeSet::new();
    let mut visited: BTreeSet<JavaExpressionId> = seeds.iter().cloned().collect();
    let mut queue: VecDeque<JavaExpressionId> = seeds.iter().cloned().collect();
    while let Some(id) = queue.pop_front() {
        let Some(node) = graph.node(&id) else {
            continue;
        };
        for operand in &node.operands {
            closure.insert(operand.clone());
            if visited.insert(operand.clone()) {
                queue.push_back(operand.clone());
            }
        }
    }
    closure
}

/// Whether one operation is observable outside the expression that uses
/// its value (JRX-M4-003 §11.2, this specification §3.7 and §10.3).
///
/// A local write is observable to the rest of the method, so it counts
/// even though it is not one of the §11.2 effect kinds.
fn operation_has_effects(operation: &IrOperation) -> bool {
    match operation {
        IrOperation::LocalStore { .. }
        | IrOperation::Increment { .. }
        | IrOperation::Call { .. }
        | IrOperation::ObjectCreation { .. } => true,
        IrOperation::Field { kind, .. } => {
            matches!(kind, FieldAccessKind::Put | FieldAccessKind::PutStatic)
        }
        IrOperation::Array { kind, .. } => matches!(
            kind,
            ArrayOpKind::Access { store: true, .. }
                | ArrayOpKind::NewPrimitive { .. }
                | ArrayOpKind::NewReference { .. }
                | ArrayOpKind::NewMulti { .. }
        ),
        IrOperation::Algebraic { opcode, .. } => matches!(*opcode, MONITOR_ENTER | MONITOR_EXIT),
        IrOperation::Constant(_)
        | IrOperation::LocalLoad { .. }
        | IrOperation::BlockParam { .. }
        | IrOperation::Phi { .. }
        | IrOperation::ExceptionFlow { .. } => false,
    }
}

// ---------------------------------------------------------------------------
// Entry point (§20.1)
// ---------------------------------------------------------------------------

/// Recovers the statement structure of one method (§20.1, §5.3).
///
/// The pipeline order is fixed by the specification: classify the input
/// (§4.2), build candidates and claims (phase one), build the ordered
/// structure (phase two), validate it (§19) and only then decide the
/// published status (§16).
pub fn recover_statements(
    request: StatementRecoveryRequest<'_>,
) -> RecoveryOutcome<StatementRecoveryResult> {
    let input = request.input;
    let graph = request.graph;
    let empty = RecoveryStatistics::default();
    let input_status = StatementInputStatus::classify(input, graph);
    if input_status == StatementInputStatus::Unsupported {
        return RecoveryOutcome::unsupported(
            RecoveryDiagnostic::new(
                RecoveryStage::Statement,
                codes::RCV_STMT_001,
                format!(
                    "statement recovery needs a lifted method body; {} does not provide one",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }
    let (Some(ir), Some(ssa), Some(def_use)) = (
        input.ir.as_ref(),
        input.ssa.as_ref(),
        input.def_use.as_ref(),
    ) else {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Statement,
                codes::RCV_STMT_001,
                format!(
                    "{} is consumed for statement recovery without IR, SSA or def-use (§4.3)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    };
    if input_status == StatementInputStatus::Invalid {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Statement,
                codes::RCV_STMT_001,
                format!(
                    "the input of {} contradicts itself and must not be consumed (§4.2, §4.3)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }
    if !input_status.is_usable() {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Statement,
                codes::RCV_STMT_001,
                "statement recovery could not classify its input".to_string(),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }

    let charged_before = request.budget.used();
    let run = StatementRun::new(
        input,
        graph,
        Artifacts { ir, ssa, def_use },
        &request.options,
        &request.limits,
        request.cancellation.clone(),
    );
    let mut built = run.build(request.budget);
    if input_status == StatementInputStatus::Partial {
        built.degrade(StatementRecoveryStatus::Partial);
    }
    if built.cancelled {
        // §21: an unfinished walk cannot be reported as a finished one.
        built.degrade(StatementRecoveryStatus::Partial);
    }
    if built.stop.is_some() {
        // §21: a resource boundary is a statement about the run, and the
        // published structure is incomplete by that fact alone.
        built.degrade(StatementRecoveryStatus::Partial);
    }
    let charged_bytes = request.budget.used().saturating_sub(charged_before);
    let cancelled = built.cancelled;
    let method_id = SemanticIdBuilder::method_id(
        &input.owner_class,
        &input.method_name,
        &input.method_descriptor,
    );
    let label = input.method_label.clone();
    let mut result = StatementRecoveryResult {
        method_id,
        body: built.body,
        blocks: built.blocks,
        statements: built.statements,
        order: built.order,
        candidates: built.candidates,
        declarations: built.declarations,
        transfers: built.transfers,
        monitors: built.monitors,
        asserts: built.asserts,
        transformations: built.transformations,
        claims: built.claims,
        compound_assignments: built.compound_assignments,
        unaccounted: built.unaccounted,
        abandoned_blocks: built.abandoned,
        elided_returns: built.elided_returns,
        status: built.status,
        diagnostics: built
            .diagnostics
            .into_iter()
            .map(|item| item.with_method(label.clone()))
            .collect(),
    };

    let validation = StatementValidator::new(&result, graph, input).validate();
    for issue in &validation.errors {
        result
            .diagnostics
            .push(statement_issue(input, &issue.category, &issue.message));
    }
    for issue in &validation.warnings {
        result.diagnostics.push(
            RecoveryDiagnostic::info(
                RecoveryStage::Statement,
                issue.category.diagnostic_code(),
                format!("[{}] {}", issue.category.tag(), issue.message),
            )
            .with_method(input.method_label.clone()),
        );
    }
    let statistics = RecoveryStatistics {
        expressions: u32::try_from(graph.nodes.len()).unwrap_or(u32::MAX),
        statements: u32::try_from(result.statements.len()).unwrap_or(u32::MAX),
        charged_bytes,
        ..RecoveryStatistics::default()
    };
    if cancelled {
        // JRX-M4-011 §9: cancelled is its own status, never a failure,
        // and the statements recovered so far stay published.
        result.diagnostics.push(
            RecoveryDiagnostic::informational(
                RecoveryStatus::Cancelled,
                RecoveryStage::Cancellation,
                codes::RCV_CAN_001,
                "statement recovery stopped at a cancellation boundary; partial results preserved",
            )
            .with_method(input.method_label.clone()),
        );
    }
    let diagnostics = result.diagnostics.clone();
    if !validation.errors.is_empty() && !cancelled {
        // §19.3: the validator reports, and an internal inconsistency
        // fails the stage rather than being quietly rewritten away. A
        // cancelled run keeps its partial artifact instead: its findings
        // describe an unfinished walk, not a contradiction (§20.1).
        return RecoveryOutcome::with_status(RecoveryStatus::Failed, None, diagnostics, statistics);
    }
    let run_status = if cancelled {
        RecoveryStatus::Cancelled
    } else {
        result.status.to_recovery_status()
    };
    RecoveryOutcome::with_status(run_status, Some(result), diagnostics, statistics)
}

/// One validator error as a located diagnostic (JRX-M4-011 §17.3).
fn statement_issue(
    input: &MethodSemanticInput,
    category: &StatementValidationCode,
    message: &str,
) -> RecoveryDiagnostic {
    RecoveryDiagnostic::new(
        RecoveryStage::Statement,
        category.diagnostic_code(),
        format!("[{}] {message}", category.tag()),
    )
    .with_method(input.method_label.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AnalysisStatus;
    use crate::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, CpEntry, code_payload};
    use crate::recovery::adapter::adapt_method_analysis;
    use crate::recovery::expression::{ExpressionRecoveryRequest, recover_expressions};
    use crate::recovery::expression::{SideEffectKind, SideEffectSummary};
    use crate::recovery::model::JavaTypeTable;
    use crate::recovery::model::semantics::{
        EvaluationOrder, JavaExpressionProperties, ValueCategory,
    };

    /// Bytes of a constant pool index in the two-operand position.
    fn cp2(index: u16) -> [u8; 2] {
        [(index >> 8) as u8, index as u8]
    }

    /// The two frame forms the statement fixtures need.
    #[derive(Clone, Copy)]
    enum DeclaredFrame {
        /// `same_frame`: locals unchanged, empty stack.
        Same(u16),
        /// `append_frame` adding one int local.
        AppendIntLocal(u16),
    }

    /// Encodes a `StackMapTable` (JVMS 4.7.1): the first frame's
    /// `offset_delta` is its target, later offsets accumulate as
    /// `previous + delta + 1`.
    fn stack_map_table(frames: &[DeclaredFrame]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(frames.len() as u16).to_be_bytes());
        let mut previous = -1i64;
        for frame in frames {
            let target = match *frame {
                DeclaredFrame::Same(target) | DeclaredFrame::AppendIntLocal(target) => {
                    i64::from(target)
                }
            };
            let delta = u16::try_from(target - previous - 1).expect("frames must ascend");
            previous = target;
            match *frame {
                DeclaredFrame::Same(_) => {
                    out.push(u8::try_from(delta).expect("short delta covers these fixtures"))
                }
                DeclaredFrame::AppendIntLocal(_) => {
                    out.push(252);
                    out.extend_from_slice(&delta.to_be_bytes());
                    out.push(1);
                }
            }
        }
        out
    }

    /// Runs M1 parsing, M2 verification and M3 lifting over the fixture
    /// bytes and then the expression stage, so no test hands this stage a
    /// hand-made IR or SSA arena (§22.2 items 1 and 2).
    ///
    /// Major 51 is used when the fixture declares frames, and the default
    /// otherwise: JRX-M2-008 requires a `StackMapTable` from 51 on, while
    /// major 50 without one leaves M3 with derivation-only frame data and
    /// blocks it will not lift, which would test the wrong branch (§4.2).
    fn prepared(
        prepare: impl FnOnce(&mut ClassBuilder) -> (Vec<u8>, Vec<(u16, u16, u16, u16)>),
        frames: Option<&[DeclaredFrame]>,
        descriptor: &str,
    ) -> (MethodSemanticInput, ExpressionGraph) {
        let mut builder = ClassBuilder::minimal();
        let (body, handlers) = prepare(&mut builder);
        let attributes = if let Some(frames) = frames {
            builder.major = 51;
            let name = builder.utf8("StackMapTable");
            let payload = stack_map_table(frames);
            vec![(
                "Code".to_string(),
                code_payload(8, 8, &body, &handlers, &[(name, payload)]),
            )]
        } else {
            vec![(
                "Code".to_string(),
                code_payload(8, 8, &body, &handlers, &[]),
            )]
        };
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
        let graph = expression_graph(&input);
        (input, graph)
    }

    /// The expression stage's graph for one adapted input.
    fn expression_graph(input: &MethodSemanticInput) -> ExpressionGraph {
        let mut types = JavaTypeTable::default();
        let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
        let expression = recover_expressions(ExpressionRecoveryRequest {
            input,
            types: &mut types,
            options: Default::default(),
            limits: RecoveryLimits::default(),
            budget: &mut budget,
            cancellation: CancellationToken::default(),
        });
        expression
            .result
            .and_then(|result| result.graph)
            .unwrap_or_else(|| panic!("expression stage produced nothing: {:?}", input.diagnostics))
    }

    /// A fixture from constant pool entries plus a code body.
    fn body_case(
        prepare: impl FnOnce(&mut ClassBuilder) -> Vec<u8>,
        descriptor: &str,
    ) -> (MethodSemanticInput, ExpressionGraph) {
        prepared(|builder| (prepare(builder), Vec::new()), None, descriptor)
    }

    /// A fixture whose branch targets carry declared frames.
    fn framed_case(
        body: &[u8],
        frames: &[DeclaredFrame],
        descriptor: &str,
    ) -> (MethodSemanticInput, ExpressionGraph) {
        prepared(|_| (body.to_vec(), Vec::new()), Some(frames), descriptor)
    }

    fn outcome(
        input: &MethodSemanticInput,
        graph: &ExpressionGraph,
        options: StatementRecoveryOptions,
        limits: RecoveryLimits,
        budget_bytes: u64,
        cancellation: CancellationToken,
    ) -> RecoveryOutcome<StatementRecoveryResult> {
        let mut budget = RecoveryBudget::new(budget_bytes);
        recover_statements(StatementRecoveryRequest {
            input,
            graph,
            options,
            limits,
            budget: &mut budget,
            cancellation,
        })
    }

    fn recovered(input: &MethodSemanticInput, graph: &ExpressionGraph) -> StatementRecoveryResult {
        recovered_with(
            input,
            graph,
            StatementRecoveryOptions::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        )
    }

    fn recovered_with(
        input: &MethodSemanticInput,
        graph: &ExpressionGraph,
        options: StatementRecoveryOptions,
        budget_bytes: u64,
        cancellation: CancellationToken,
    ) -> StatementRecoveryResult {
        let outcome = outcome(
            input,
            graph,
            options,
            RecoveryLimits::default(),
            budget_bytes,
            cancellation,
        );
        outcome.result.unwrap_or_else(|| {
            panic!(
                "stage must produce a result: {:?} {:?}",
                outcome.status, outcome.diagnostics
            )
        })
    }

    /// Statement kinds, for the sequence assertions.
    fn kinds(result: &StatementRecoveryResult) -> Vec<JavaStatementKind> {
        result
            .statements
            .iter()
            .map(|statement| statement.statement_kind.clone())
            .collect()
    }

    fn codes_of(result: &StatementRecoveryResult) -> Vec<String> {
        result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.clone())
            .collect()
    }

    fn has_code(result: &StatementRecoveryResult, code: &str) -> bool {
        codes_of(result).iter().any(|item| item == code)
    }

    fn sequence(result: &StatementRecoveryResult) -> Vec<u32> {
        result
            .statements
            .iter()
            .map(|statement| {
                result
                    .order
                    .get(&statement.statement_id)
                    .map(|order| order.sequence_index)
                    .unwrap_or(u32::MAX)
            })
            .collect()
    }

    fn validate(
        result: &StatementRecoveryResult,
        graph: &ExpressionGraph,
        input: &MethodSemanticInput,
    ) -> StatementValidationResult {
        StatementValidator::new(result, graph, input).validate()
    }

    fn has_category(
        validation: &StatementValidationResult,
        category: StatementValidationCode,
    ) -> bool {
        validation
            .errors
            .iter()
            .any(|issue| issue.category == category)
    }

    // -- Block (§22.1) ------------------------------------------------------

    #[test]
    fn statements_follow_ir_program_order() {
        // §9.1 example: `int a = 10; int b = a + 20; return b;`
        let (input, graph) = body_case(
            |_| vec![0x10, 0x0A, 0x3C, 0x1B, 0x10, 0x14, 0x60, 0x3D, 0x1C, 0xAC],
            "(I)I",
        );
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![
                JavaStatementKind::VariableDeclaration,
                JavaStatementKind::VariableDeclaration,
                JavaStatementKind::Return {
                    carries_value: true
                },
            ],
            "{:?}",
            kinds(&result)
        );
        assert_eq!(sequence(&result), vec![0, 1, 2]);
        assert_eq!(result.blocks.len(), 1, "one basic block, one record");
        let body = result.body.as_ref().expect("body expected");
        assert_eq!(body.statements.len(), 3);
        assert_eq!(
            body.block_id.as_str(),
            SemanticIdBuilder::block_id(&input.method_context, "body").as_str()
        );
        assert_eq!(
            result.status,
            StatementRecoveryStatus::Complete,
            "{:?}",
            codes_of(&result)
        );
    }

    #[test]
    fn multi_block_sequence_is_provisional_by_construction() {
        // §6.3: `if (p > 0) { return 1; } return 2;`
        let body = vec![0x1A, 0x9E, 0x00, 0x05, 0x04, 0xAC, 0x05, 0xAC];
        let (input, graph) = framed_case(&body, &[DeclaredFrame::Same(6)], "(I)I");
        let result = recovered(&input, &graph);
        assert_eq!(result.blocks.len(), 3, "{:?}", result.blocks.len());
        assert_eq!(result.statements.len(), 2, "{:?}", kinds(&result));
        let body = result.body.as_ref().expect("body expected");
        assert_eq!(
            body.status,
            SemanticNodeStatus::Partial,
            "the cross-block order is JRX-M4-005's conclusion (§6.3)"
        );
        assert!(
            result
                .statements
                .iter()
                .all(|statement| statement.control.is_none()),
            "no control structure may be referenced yet (§2.2)"
        );
        assert_eq!(result.claims.len(), 1, "{:?}", result.claims);
        assert_eq!(result.claims[0].role, ClaimRole::IfCondition);
    }

    // -- Declaration (§22.1, §22.2 items 3 and 4) ---------------------------

    #[test]
    fn first_write_without_metadata_declares_the_variable() {
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0xAC], "(I)I");
        let result = recovered(&input, &graph);
        assert_eq!(result.declarations.len(), 1, "{:?}", kinds(&result));
        let candidate = &result.declarations[0];
        assert_eq!(candidate.evidence, DeclarationEvidence::FirstWriteInMethod);
        assert_eq!(candidate.placement, DeclarationPlacement::WithStatement);
        assert_eq!(candidate.confidence, SemanticConfidence::Medium);
        assert_eq!(candidate.variable_kind, JavaVariableKind::Local);
        assert_eq!(candidate.local_slots, vec![1]);
        assert!(candidate.initializer.is_some());
        assert_eq!(
            candidate.statement,
            Some(result.statements[0].statement_id.clone())
        );
        assert_eq!(
            result.statements[0].declared,
            vec![candidate.variable_id.clone()]
        );
    }

    #[test]
    fn later_write_is_an_assignment_not_a_declaration() {
        // §9.4: `int a = 5; a = 6; return a;`
        let (input, graph) = body_case(
            |_| vec![0x10, 0x05, 0x3C, 0x10, 0x06, 0x3C, 0x1B, 0xAC],
            "(I)I",
        );
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![
                JavaStatementKind::VariableDeclaration,
                JavaStatementKind::Expression,
                JavaStatementKind::Return {
                    carries_value: true
                },
            ],
            "{:?}",
            kinds(&result)
        );
        assert_eq!(result.declarations.len(), 1);
        assert_eq!(
            result.declarations[0].placement,
            DeclarationPlacement::NeedsScopeConfirmation,
            "a second write exists, so the scope still has to be confirmed (§9.3)"
        );
    }

    #[test]
    fn parameter_slot_is_never_declared_by_a_store() {
        // ADR-030 with §9.4: the signature declares this slot.
        let (input, graph) = body_case(|_| vec![0x10, 0x07, 0x3B, 0x1A, 0xAC], "(I)I");
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![
                JavaStatementKind::Expression,
                JavaStatementKind::Return {
                    carries_value: true
                },
            ],
            "{:?}",
            kinds(&result)
        );
        assert!(result.declarations.is_empty(), "{:?}", result.declarations);
    }

    #[test]
    fn phi_never_becomes_a_declaration() {
        // §9.5: `if (p) { t = 1; } else { t = 2; } int y = t; return y;`
        let body = vec![
            0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x05, 0x05, 0x3C, 0x1B, 0x3D, 0x1C,
            0xAC,
        ];
        let (input, graph) = framed_case(
            &body,
            &[DeclaredFrame::Same(9), DeclaredFrame::AppendIntLocal(11)],
            "(I)I",
        );
        let result = recovered(&input, &graph);
        assert!(
            !kinds(&result).contains(&JavaStatementKind::VariableDeclaration),
            "a merge must not be spelled as a declaration (§9.5): {:?}",
            kinds(&result)
        );
        let deferred = result
            .declarations
            .iter()
            .find(|candidate| candidate.placement == DeclarationPlacement::Deferred)
            .unwrap_or_else(|| panic!("deferred candidate expected: {:?}", result.declarations));
        assert_eq!(deferred.statement, None);
        assert_eq!(deferred.local_slots, vec![2]);
        assert!(
            has_code(&result, codes::RCV_STMT_004),
            "{:?}",
            codes_of(&result)
        );
        assert_eq!(result.status, StatementRecoveryStatus::Partial);
        assert!(
            validate(&result, &graph, &input).errors.is_empty(),
            "{:?}",
            validate(&result, &graph, &input).errors
        );
    }

    #[test]
    fn branch_defined_variable_is_deferred_not_hoisted_into_the_branch() {
        // §9.3: the first write does not dominate the other arm.
        let body = vec![
            0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x05, 0x05, 0x3C, 0x1B, 0xAC,
        ];
        let (input, graph) = framed_case(
            &body,
            &[DeclaredFrame::Same(9), DeclaredFrame::AppendIntLocal(11)],
            "(I)I",
        );
        let result = recovered(&input, &graph);
        assert_eq!(result.declarations.len(), 1, "{:?}", result.declarations);
        assert_eq!(
            result.declarations[0].placement,
            DeclarationPlacement::NeedsScopeConfirmation
        );
        assert!(!kinds(&result).contains(&JavaStatementKind::VariableDeclaration));
        assert!(
            matches!(result.status, StatementRecoveryStatus::Partial),
            "{:?}",
            result.status
        );
    }

    #[test]
    fn unplaced_declarations_are_reportable() {
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0xAC], "(I)I");
        let mut result = recovered(&input, &graph);
        assert!(result.unplaced_declarations().is_empty());
        // §9.3: a candidate whose position was deferred must not keep a
        // declaration statement, and the validator says so.
        result.declarations[0].placement = DeclarationPlacement::Deferred;
        assert_eq!(result.unplaced_declarations().len(), 1);
        assert!(has_category(
            &validate(&result, &graph, &input),
            StatementValidationCode::Declaration
        ));
    }

    // -- Assignment (§22.1) -------------------------------------------------

    #[test]
    fn field_and_array_writes_are_assignment_statements() {
        // §11.2 and §11.3.
        let (input, graph) = body_case(
            |builder| {
                let cls = builder.class("Test");
                let nat = builder.name_and_type("f", "I");
                let field = builder.push(CpEntry::Fieldref(cls, nat));
                let [hi, lo] = cp2(field);
                vec![0x04, 0xB3, hi, lo, 0x2A, 0x03, 0x05, 0x4F, 0xB1]
            },
            "([I)V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![JavaStatementKind::Expression, JavaStatementKind::Expression,],
            "{:?}",
            kinds(&result)
        );
        for statement in &result.statements {
            let node = graph
                .node(&statement.expressions[0])
                .expect("anchor must resolve");
            assert_eq!(node.expression_kind, JavaExpressionKind::Assignment);
            assert_eq!(node.operands.len(), 2, "target and value (§11)");
        }
        assert!(result.declarations.is_empty());
        assert_eq!(result.elided_returns, vec![8u32], "§12.4");
    }

    #[test]
    fn compound_assignment_is_proven_for_a_single_evaluation() {
        // §11.4: `x += 1;` over a parameter slot, where the sum is read by
        // nothing else, so the compound form drops no use and evaluates
        // the target exactly once.
        let (input, graph) = body_case(|_| vec![0x1A, 0x04, 0x60, 0x3B, 0x03, 0xAC], "(II)I");
        let result = recovered(&input, &graph);
        assert_eq!(
            result.compound_assignments.len(),
            1,
            "diag={:?}",
            result
                .diagnostics
                .iter()
                .map(|d| (d.code.clone(), d.bytecode_offset, d.message.clone()))
                .collect::<Vec<(String, Option<u32>, String)>>()
        );
        let (statement, operator) = result
            .compound_assignments
            .iter()
            .next()
            .expect("one entry");
        assert_eq!(*operator, JavaOperator::AddAssign);
        let published = result.statement(statement).expect("key exists");
        assert_eq!(
            published.statement_kind,
            JavaStatementKind::Expression,
            "the compound form is a spelling, the statement stays an expression statement"
        );
        assert!(
            result
                .transformations
                .iter()
                .any(|item| item.rule_id == rules::COMPOUND_ASSIGNMENT),
            "{:?}",
            result.transformations
        );
    }

    #[test]
    fn compound_assignment_is_refused_when_target_and_read_differ() {
        // §11.4: `x = y + 1;` — the read and the write address different
        // variables, so the compound form is refused and the expanded
        // spelling is kept with the reason recorded (§11.1).
        let (input, graph) = body_case(
            |_| {
                vec![
                    0x10, 0x01, 0x3B, 0x10, 0x02, 0x3C, 0x1B, 0x04, 0x60, 0x3B, 0x1A, 0xAC,
                ]
            },
            "(II)I",
        );
        let result = recovered(&input, &graph);
        assert_eq!(result.statements.len(), 4, "{:?}", kinds(&result));
        assert!(
            result.compound_assignments.is_empty(),
            "{:?}",
            result.compound_assignments
        );
        assert!(
            has_code(&result, codes::RCV_STMT_003),
            "the refusal must be reported: {:?}",
            codes_of(&result)
        );
    }

    #[test]
    fn temporary_binding_is_required_only_when_duplication_is_unsafe() {
        // §9.6 with JRX-M4-003 §7.5: the decision is a function of the use
        // count and the published inlining decision, so it is checked on
        // the decision table itself. Producing such a shared value in a
        // fixture needs `dup` on a category-1 value, which JRX-M3-006
        // lifting does not model — registered as a limitation.
        let node = |inlining: InliningDecision| ExpressionNode {
            id: JavaExpressionId("expr:Test.m:()I:v1".to_string()),
            expression_kind: JavaExpressionKind::Unknown,
            expression_type: JavaTypeRef::unknown(),
            generic_signature: None,
            operands: Vec::new(),
            properties: JavaExpressionProperties {
                has_side_effect: Some(true),
                may_throw: Some(false),
                evaluation_order: EvaluationOrder::LeftToRight,
                value_category: ValueCategory::Value,
            },
            provenance: SemanticOrigin::synthetic(),
            status: SemanticNodeStatus::Complete,
            uncertainty: Vec::new(),
            side_effects: SideEffectSummary::of(SideEffectKind::MethodInvocation),
            bytecode_offset: Some(0),
            ssa_value: Some(1),
            use_count: 2,
            inlining,
        };
        let shared_call = node(InliningDecision::Prohibited);
        let unproven = node(InliningDecision::NotEstablished);
        let pure = ExpressionNode {
            expression_kind: JavaExpressionKind::Binary {
                operator: JavaOperator::Add,
            },
            side_effects: SideEffectSummary::pure(),
            inlining: InliningDecision::CostDependentInline,
            ..node(InliningDecision::CostDependentInline)
        };
        let leaf = ExpressionNode {
            expression_kind: JavaExpressionKind::VariableReference {
                variable: None,
                name: None,
            },
            side_effects: SideEffectSummary::pure(),
            inlining: InliningDecision::Inline,
            ..node(InliningDecision::Inline)
        };
        assert!(
            TemporaryVariablePolicy::InlineWhenSafe.binding_required(&shared_call, 2),
            "§7.5: a shared call may not be duplicated, so it must be bound"
        );
        assert!(
            TemporaryVariablePolicy::InlineWhenSafe.binding_required(&unproven, 2),
            "effects that are not established never get duplicated"
        );
        assert!(
            !TemporaryVariablePolicy::InlineWhenSafe.binding_required(&pure, 2),
            "a proven-pure computation may still be inlined (§9.6)"
        );
        assert!(
            TemporaryVariablePolicy::Preserve.binding_required(&pure, 2),
            "§9.6 Preserve keeps an intermediate wherever the IR has one"
        );
        assert!(
            !TemporaryVariablePolicy::InlineWhenSafe.binding_required(&leaf, 2),
            "a variable read has no evaluation cost (§9.6)"
        );
        assert!(
            !TemporaryVariablePolicy::Preserve.binding_required(&leaf, 2),
            "not even Preserve binds a leaf (§9.6)"
        );
        assert!(
            !TemporaryVariablePolicy::InlineWhenSafe.binding_required(&shared_call, 1),
            "one use never needs a binding"
        );
        assert_eq!(
            TemporaryVariablePolicy::PreferReadable.binding_required(&shared_call, 2),
            TemporaryVariablePolicy::InlineWhenSafe.binding_required(&shared_call, 2),
            "V1 resolves PreferReadable to InlineWhenSafe (§9.6)"
        );
    }

    #[test]
    fn normalization_can_be_disabled() {
        let (input, graph) = body_case(|_| vec![0x1A, 0x04, 0x60, 0x3B, 0x1A, 0xAC], "(I)I");
        let options = StatementRecoveryOptions {
            allow_statement_normalization: false,
            ..StatementRecoveryOptions::default()
        };
        let result = recovered_with(
            &input,
            &graph,
            options,
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        assert!(result.compound_assignments.is_empty());
        assert!(
            result.transformations.is_empty(),
            "{:?}",
            result.transformations
        );
        assert!(
            result.elided_returns.is_empty(),
            "§12.4 elision is a normalization too"
        );
        assert!(
            validate(&result, &graph, &input).errors.is_empty(),
            "{:?}",
            validate(&result, &graph, &input).errors
        );
    }

    // -- Expression statement (§22.1, ADR-032, ADR-033) ---------------------

    #[test]
    fn call_with_unused_result_stays_a_statement() {
        // §10.3 with ADR-033: the result is dead, the call is not.
        let (input, graph) = body_case(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("bar", "()I");
                let method = builder.methodref(cls, nat);
                let [hi, lo] = cp2(method);
                vec![0xB8, hi, lo, 0x57, 0xB1]
            },
            "()V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![JavaStatementKind::Expression],
            "{:?}",
            kinds(&result)
        );
        assert_eq!(
            result.elided_returns,
            vec![4],
            "the trailing void return is provably implicit (§12.4)"
        );
        assert_eq!(
            result.candidates.iter().filter(|item| item.emitted).count(),
            1,
            "{:?}",
            result.candidates
        );
    }

    #[test]
    fn computation_is_never_spelled_as_a_statement() {
        // ADR-032: `a + b` is the return's expression, not a statement.
        let (input, graph) = body_case(|_| vec![0x1A, 0x1B, 0x60, 0xAC], "(II)I");
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![JavaStatementKind::Return {
                carries_value: true
            }]
        );
        assert_eq!(result.statements[0].expressions.len(), 1);
        let node = graph
            .node(&result.statements[0].expressions[0])
            .expect("anchor resolves");
        assert_eq!(
            node.expression_kind,
            JavaExpressionKind::Binary {
                operator: JavaOperator::Add
            }
        );
        assert!(
            validate(&result, &graph, &input).errors.is_empty(),
            "{:?}",
            validate(&result, &graph, &input).errors
        );
    }

    #[test]
    fn java_statement_expression_grammar_is_the_gate() {
        // §10.1 lists the forms Java allows; this is the ADR-032 gate read
        // directly, so no fixture has to produce illegal-looking bytecode.
        assert!(is_statement_expression(&JavaExpressionKind::Assignment));
        assert!(is_statement_expression(
            &JavaExpressionKind::CompoundAssignment {
                operator: JavaOperator::AddAssign
            }
        ));
        assert!(is_statement_expression(&JavaExpressionKind::Unary {
            operator: JavaOperator::PostIncrement
        }));
        assert!(is_statement_expression(&JavaExpressionKind::NewObject {
            created: JavaTypeRef::unknown(),
            arguments: Vec::new(),
        }));
        assert!(!is_statement_expression(&JavaExpressionKind::Unary {
            operator: JavaOperator::LogicalNot
        }));
        assert!(!is_statement_expression(&JavaExpressionKind::Binary {
            operator: JavaOperator::Add
        }));
        assert!(!is_statement_expression(&JavaExpressionKind::NewArray {
            created: JavaTypeRef::unknown(),
            dimensions: Vec::new(),
            initializer: Vec::new(),
        }));
        assert!(!is_statement_expression(&JavaExpressionKind::Unknown));
    }

    #[test]
    fn same_target_proof_needs_the_identical_subexpression() {
        // §11.2: the receiver must be the very same expression node, which
        // is what a `dup` proves in the IR (JRX-M4-003 §7.5).
        let left = JavaExpressionKind::FieldAccess {
            target: Some(JavaExpressionId("expr:c:@v1".to_string())),
            owner: None,
            field: None,
            name: "f".to_string(),
            is_super: false,
        };
        let right = JavaExpressionKind::FieldAccess {
            target: Some(JavaExpressionId("expr:c:@v2".to_string())),
            owner: None,
            field: None,
            name: "f".to_string(),
            is_super: false,
        };
        assert_eq!(same_target_shape(&left, &right), Some(false));
        assert_eq!(same_target_shape(&left, &left), Some(true));
        // A local or an array element needs the slot / operand evidence
        // the shape alone cannot give (§11.1, §11.3).
        let reference = JavaExpressionKind::VariableReference {
            variable: None,
            name: None,
        };
        assert_eq!(same_target_shape(&reference, &reference), None);
        let array = JavaExpressionKind::ArrayAccess;
        assert_eq!(same_target_shape(&array, &array), None);
        assert_eq!(same_target_shape(&reference, &array), None);
    }

    // -- Return and Throw (§22.1, §22.2 item 6) -----------------------------

    #[test]
    fn void_and_value_return_are_distinguished() {
        let (input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![JavaStatementKind::Return {
                carries_value: true
            }]
        );
        assert_eq!(result.elided_returns, Vec::<u32>::new());

        // An empty method body: the only return is the implicit one.
        let (input, graph) = body_case(|_| vec![0xB1], "()V");
        let result = recovered(&input, &graph);
        assert!(result.statements.is_empty(), "{:?}", kinds(&result));
        assert_eq!(result.elided_returns, vec![0u32], "§12.4");
        assert!(
            result
                .transformations
                .iter()
                .any(|item| item.rule_id == rules::IMPLICIT_RETURN_ELISION),
            "{:?}",
            result.transformations
        );
        assert_eq!(
            result.status,
            StatementRecoveryStatus::Complete,
            "{:?}",
            codes_of(&result)
        );
    }

    #[test]
    fn early_void_return_is_kept() {
        // §12.4: only a return every path passes through may be dropped.
        // `if (p != 0) { return; }` — the arm return stays, the tail one
        // is elided (§12.3 rule 5).
        let body = vec![0x1A, 0x99, 0x00, 0x04, 0xB1, 0xB1];
        let (input, graph) = framed_case(&body, &[DeclaredFrame::Same(5)], "(I)V");
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![
                JavaStatementKind::Return {
                    carries_value: false
                },
                JavaStatementKind::Return {
                    carries_value: false
                },
            ],
            "§12.4 keeps both: neither return block post-dominates the entry"
        );
        assert!(
            result.elided_returns.is_empty(),
            "{:?}",
            result.elided_returns
        );
        assert!(
            result.statements[0].expressions.is_empty(),
            "a void return has no expression (§12.1)"
        );
        assert_eq!(
            result.status,
            StatementRecoveryStatus::Complete,
            "{:?}",
            codes_of(&result)
        );
    }

    #[test]
    fn throw_is_a_throw_and_never_a_return() {
        // §13.3, with the creation folded into one anchor expression.
        let (input, graph) = body_case(
            |builder| {
                let cls = builder.class("java/lang/IllegalStateException");
                let [chi, clo] = cp2(cls);
                let init = builder.name_and_type("<init>", "()V");
                let method = builder.methodref(cls, init);
                let [mhi, mlo] = cp2(method);
                vec![0xBB, chi, clo, 0x59, 0xB7, mhi, mlo, 0xBF]
            },
            "()V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(
            kinds(&result),
            vec![JavaStatementKind::Throw],
            "{:?}",
            kinds(&result)
        );
        let statement = &result.statements[0];
        assert_eq!(statement.expressions.len(), 1, "§13.1");
        let node = graph
            .node(&statement.expressions[0])
            .expect("anchor resolves");
        assert!(
            matches!(node.expression_kind, JavaExpressionKind::NewObject { .. }),
            "{:?}",
            node.expression_kind
        );
        assert_eq!(result.elided_returns, Vec::<u32>::new());
        // The creation, its initializer and the athrow are three
        // candidates; the first two are represented by the one expression
        // the throw statement spells (§5.3, §7.2).
        assert_eq!(result.candidates.len(), 3, "{:?}", result.candidates);
        assert_eq!(result.deferred_candidates(), 0, "{:?}", result.candidates);
        let validation = validate(&result, &graph, &input);
        assert!(validation.errors.is_empty(), "{:?}", validation.errors);
    }

    // -- Control transfer (§22.1, §22.2 item 7, ADR-034) --------------------

    #[test]
    fn backward_goto_yields_a_candidate_not_a_continue() {
        // `int i = 0; while (i < 10) { i++; }` — javac spells the latch as
        // an `iinc`, and the latch jumps back to the condition.
        let body = vec![
            0x03, 0x3B, 0x1A, 0x10, 0x0A, 0xA0, 0x00, 0x04, 0xB1, 0x84, 0x00, 0x01, 0xA7, 0xFF,
            0xF6,
        ];
        let (input, graph) = framed_case(
            &body,
            &[DeclaredFrame::AppendIntLocal(2), DeclaredFrame::Same(9)],
            "()V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(
            result.transfers.len(),
            1,
            "the condition block falls through, so only the latch is a jump: {:?}",
            result.transfers
        );
        let latch = &result.transfers[0];
        assert_eq!(latch.hint, TransferHint::Backward);
        assert_eq!(latch.source_offset, 12);
        assert_eq!(latch.target_offset, 2, "AC-008 keeps the target");
        assert!(
            !kinds(&result).contains(&JavaStatementKind::Continue),
            "a goto alone never proves continue (ADR-034): {:?}",
            kinds(&result)
        );
        assert!(!kinds(&result).contains(&JavaStatementKind::Break));
        // §9.3 lists loop definitions as a placement factor: `i` is written
        // before the loop and updated inside it, so the first write carries the
        // declaration and the later one stays an assignment (ADR-030, ADR-037).
        // This only works when the loop-header merge is stamped with its own
        // leader offset: while every phi claimed offset 0, the preheader's
        // `istore` looked like it already belonged to the merge, so nothing
        // proved slot 0 started at offset 1 and `int i = 0` degraded to `i = 0`.
        assert_eq!(
            kinds(&result),
            vec![
                JavaStatementKind::VariableDeclaration,
                JavaStatementKind::Expression,
            ],
            "candidates={:?} diag={:?}",
            result
                .candidates
                .iter()
                .map(|c| (c.bytecode_offset, format!("{:?}", c.kind), c.emitted))
                .collect::<Vec<(u32, String, bool)>>(),
            result
                .diagnostics
                .iter()
                .map(|d| (d.code.clone(), d.bytecode_offset, d.message.clone()))
                .collect::<Vec<(String, Option<u32>, String)>>()
        );
        assert_eq!(result.declarations.len(), 1, "{:?}", result.declarations);
        // The single candidate carries its own statement now: slot 0 is written
        // again inside the loop, so the position is proven while the enclosing
        // scope stays JRX-M4-007's call (§9.3), and no deferral is left to
        // report.
        let placed = &result.declarations[0];
        assert_eq!(
            placed.placement,
            DeclarationPlacement::NeedsScopeConfirmation,
            "{placed:?}"
        );
        assert!(placed.statement.is_some(), "{placed:?}");
        assert_eq!(placed.local_slots, vec![0]);
        assert!(
            !has_code(&result, codes::RCV_STMT_004),
            "the declaration is placed, not deferred: {:?}",
            codes_of(&result)
        );
        assert_eq!(result.elided_returns, vec![8u32], "§12.4 inside a loop");
        assert!(
            validate(&result, &graph, &input).errors.is_empty(),
            "{:?}",
            validate(&result, &graph, &input).errors
        );
    }

    #[test]
    fn forward_goto_is_recorded_as_a_candidate_too() {
        // `if (p) { a = 1; } else { a = 2; } return a;` — the then-arm
        // jumps over the else-arm.
        let body = vec![
            0x1A, 0x99, 0x00, 0x09, 0x10, 0x01, 0x3C, 0xA7, 0x00, 0x06, 0x10, 0x02, 0x3C, 0x1B,
            0xAC,
        ];
        let (input, graph) = framed_case(
            &body,
            &[DeclaredFrame::Same(10), DeclaredFrame::AppendIntLocal(13)],
            "(I)I",
        );
        let result = recovered(&input, &graph);
        assert!(
            result
                .transfers
                .iter()
                .any(|item| item.hint == TransferHint::Forward
                    && item.source_offset == 7
                    && item.target_offset == 13),
            "{:?}",
            result.transfers
        );
        assert!(!kinds(&result).contains(&JavaStatementKind::Break));
        assert_eq!(result.statements.len(), 3, "{:?}", kinds(&result));
    }

    // -- Synchronized candidate (§22.1, §22.2 item 8, ADR-035) --------------

    #[test]
    fn monitor_operations_are_candidates_only() {
        // §15.3: `synchronized (lock) { }` as a balanced enter/exit pair.
        let (input, graph) = body_case(
            |_| vec![0x2A, 0xC2, 0x2A, 0xC3, 0xB1],
            "(Ljava/lang/Object;)V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(result.monitors.len(), 2, "{:?}", result.monitors);
        let enter = &result.monitors[0];
        assert_eq!(enter.opcode, MONITOR_ENTER);
        assert!(enter.lock_expression.is_some(), "§15.3 needs the lock");
        assert_eq!(result.monitors[1].opcode, MONITOR_EXIT);
        assert_eq!(enter.paired_offset, Some(3), "the pairing is reported");
        assert!(
            !kinds(&result).contains(&JavaStatementKind::Synchronized),
            "§15.3 forbids spelling a block from one enter: {:?}",
            kinds(&result)
        );
        assert!(
            has_code(&result, codes::RCV_STMT_001),
            "{:?}",
            codes_of(&result)
        );
        assert_eq!(result.status, StatementRecoveryStatus::Partial);
        // The monitor operations are claimed, so no effect is lost.
        assert!(
            result
                .claims
                .iter()
                .any(|claim| claim.role == ClaimRole::MonitorEnter),
            "{:?}",
            result.claims
        );
        let validation = validate(&result, &graph, &input);
        assert!(validation.errors.is_empty(), "{:?}", validation.errors);
    }

    // -- Assert candidate (§22.1, §16.2) -----------------------------------

    #[test]
    fn assertion_guard_is_reported_and_structure_kept() {
        let (input, graph) = body_case(
            |builder| {
                let cls = builder.class("Test");
                let nat = builder.name_and_type("$assertionsDisabled", "Z");
                let field = builder.push(CpEntry::Fieldref(cls, nat));
                let [hi, lo] = cp2(field);
                vec![0xB2, hi, lo, 0x57, 0xB1]
            },
            "()V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(result.asserts.len(), 1, "{:?}", result.asserts);
        assert!(
            !kinds(&result).contains(&JavaStatementKind::Assert),
            "{:?}",
            kinds(&result)
        );
        assert!(
            result
                .asserts
                .iter()
                .all(|item| item.status == SemanticNodeStatus::Partial),
            "the skeleton is not collapsed without §16.2 evidence"
        );
    }

    // -- Synthetic statements (§22.1, §22.2 item 9, §17.3) ------------------

    #[test]
    fn synthetic_structure_is_preserved_under_every_policy() {
        // `this$0 = null;` — an inner-class capture write (§17.1).
        let fixture = |builder: &mut ClassBuilder| -> Vec<u8> {
            let cls = builder.class("Test");
            let nat = builder.name_and_type("this$0", "LTest;");
            let field = builder.push(CpEntry::Fieldref(cls, nat));
            let [hi, lo] = cp2(field);
            vec![0x2A, 0x01, 0xB5, hi, lo, 0xB1]
        };
        for policy in [
            SyntheticStatementPolicy::Preserve,
            SyntheticStatementPolicy::HideWhenSemanticsPreserved,
            SyntheticStatementPolicy::TransformToHighLevel,
        ] {
            let (input, graph) = body_case(fixture, "(LTest;)V");
            let options = StatementRecoveryOptions {
                synthetic_statement_policy: policy,
                ..StatementRecoveryOptions::default()
            };
            let result = recovered_with(
                &input,
                &graph,
                options,
                u64::from(u32::MAX),
                CancellationToken::default(),
            );
            // §17.3: hiding needs proof this stage does not have, so the
            // capture write is always published.
            assert!(
                kinds(&result).contains(&JavaStatementKind::Expression),
                "{:?} dropped the capture write: {:?}",
                policy,
                kinds(&result)
            );
            assert_eq!(
                result.status,
                StatementRecoveryStatus::Complete,
                "{:?} degraded a preserved structure",
                policy
            );
            if policy == SyntheticStatementPolicy::Preserve {
                assert!(
                    !has_code(&result, codes::RCV_STMT_005),
                    "{:?}",
                    codes_of(&result)
                );
            } else {
                assert!(
                    has_code(&result, codes::RCV_STMT_005),
                    "{:?} said nothing: {:?}",
                    policy,
                    codes_of(&result)
                );
            }
        }
    }

    // -- Temporary variables (§9.6) ----------------------------------------

    #[test]
    fn default_policies_follow_the_frozen_decision() {
        // Frozen plan decision 7.
        assert_eq!(
            StatementRecoveryOptions::default().temporary_variable_policy,
            TemporaryVariablePolicy::InlineWhenSafe
        );
        assert_eq!(
            SyntheticStatementPolicy::default(),
            SyntheticStatementPolicy::Preserve
        );
        assert!(StatementRecoveryOptions::default().allow_statement_normalization);
        assert_eq!(
            TemporaryVariablePolicy::PreferReadable.tag(),
            "prefer-readable"
        );
        assert!(!SyntheticStatementPolicy::HideWhenSemanticsPreserved.hides_in_v1());
    }

    // -- Accounting (§7.3, §22.2 item 2) -----------------------------------

    #[test]
    fn every_effect_is_accounted_for() {
        let (input, graph) = body_case(
            |builder| {
                let cls = builder.class("Foo");
                let bar = builder.name_and_type("bar", "()V");
                let bar_ref = builder.methodref(cls, bar);
                let [hi, lo] = cp2(bar_ref);
                vec![0xB8, hi, lo, 0xB8, hi, lo, 0xB1]
            },
            "()V",
        );
        let result = recovered(&input, &graph);
        assert_eq!(result.statements.len(), 2, "{:?}", kinds(&result));
        assert!(
            result.unaccounted.is_empty(),
            "every call is published: {:?}",
            result.unaccounted
        );
        let validation = validate(&result, &graph, &input);
        assert!(validation.errors.is_empty(), "{:?}", validation.errors);
        assert_eq!(
            validation.status,
            StatementValidationStatus::Valid,
            "{validation:?}"
        );
    }

    #[test]
    fn branch_condition_is_claimed_for_control_flow_recovery() {
        // §7.2: the condition feeds JRX-M4-005, never a statement.
        let body = vec![0x1A, 0x9A, 0x00, 0x04, 0xB1, 0xB1];
        let (input, graph) = framed_case(&body, &[DeclaredFrame::Same(5)], "(I)V");
        let result = recovered(&input, &graph);
        let claim = result
            .claims
            .iter()
            .find(|claim| claim.role == ClaimRole::IfCondition)
            .expect("the branch condition must be claimed (§7.2)");
        assert!(!claim.nodes.is_empty());
        assert!(
            !kinds(&result).contains(&JavaStatementKind::If { has_else: false }),
            "{:?}",
            kinds(&result)
        );
        let validation = validate(&result, &graph, &input);
        assert!(validation.errors.is_empty(), "{:?}", validation.errors);
    }

    #[test]
    fn dead_pure_computation_opens_no_statement_and_no_finding() {
        // §7.3: a value nothing reads is neither a statement nor a defect.
        let (input, graph) = body_case(|_| vec![0x1A, 0x1B, 0x60, 0x57, 0xB1], "(II)V");
        let result = recovered(&input, &graph);
        assert!(result.statements.is_empty(), "{:?}", kinds(&result));
        assert!(
            !has_code(&result, codes::RCV_STMT_001),
            "{:?}",
            codes_of(&result)
        );
        assert_eq!(result.status, StatementRecoveryStatus::Complete);
    }

    // -- Resources, cancellation, input (§21, §20.1, §22.2 item 10) --------

    #[test]
    fn statement_budget_stops_and_keeps_what_it_has() {
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0x3D, 0x1C, 0xAC], "(I)I");
        let options = StatementRecoveryOptions {
            max_statement_count: 1,
            ..StatementRecoveryOptions::default()
        };
        let result = recovered_with(
            &input,
            &graph,
            options,
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        assert_eq!(result.statements.len(), 1, "{:?}", kinds(&result));
        assert_eq!(result.status, StatementRecoveryStatus::Partial);
        assert!(
            has_code(&result, codes::RCV_STMT_006),
            "{:?}",
            codes_of(&result)
        );
    }

    #[test]
    fn the_effective_limit_is_the_narrower_bound() {
        let options = StatementRecoveryOptions {
            max_statement_count: 7,
            ..StatementRecoveryOptions::default()
        };
        assert_eq!(
            options.effective_statement_limit(&RecoveryLimits::default()),
            7
        );
        let options = StatementRecoveryOptions::default();
        assert_eq!(
            options.effective_statement_limit(&RecoveryLimits::default()),
            usize::try_from(RecoveryLimits::default().max_statements_per_method).unwrap()
        );
    }

    #[test]
    fn allocation_budget_is_reported_not_silently_truncated() {
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0xAC], "(I)I");
        let outcome = outcome(
            &input,
            &graph,
            StatementRecoveryOptions::default(),
            RecoveryLimits::default(),
            16,
            CancellationToken::default(),
        );
        let result = outcome
            .result
            .expect("a capped run still reports its state");
        assert_eq!(result.status, StatementRecoveryStatus::Partial);
        assert!(
            has_code(&result, codes::RCV_STMT_006),
            "{:?}",
            codes_of(&result)
        );
        assert!(result.statements.is_empty());
    }

    #[test]
    fn cancellation_is_not_failure() {
        // JRX-M4-011 §9 with §20.1.
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0xAC], "(I)I");
        let token = CancellationToken::default();
        token.cancel();
        let outcome = outcome(
            &input,
            &graph,
            StatementRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            token,
        );
        assert_eq!(outcome.status, RecoveryStatus::Cancelled);
        assert_ne!(outcome.status, RecoveryStatus::Failed);
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_CAN_001),
            "{:?}",
            outcome.diagnostics
        );
        let result = outcome
            .result
            .expect("cancelled keeps its partial artifact");
        assert!(
            !matches!(result.status, StatementRecoveryStatus::Failed),
            "{:?}",
            result.status
        );
    }

    /// A graph carrying no nodes, for the input-level tests that never
    /// reach the expression stage.
    fn graph_placeholder(input: &MethodSemanticInput) -> ExpressionGraph {
        ExpressionGraph {
            method_id: SemanticIdBuilder::method_id(
                &input.owner_class,
                &input.method_name,
                &input.method_descriptor,
            ),
            nodes: Vec::new(),
            roots: Vec::new(),
            dependencies: Vec::new(),
            status: ExpressionRecoveryStatus::Unsupported,
            value_bindings: BTreeMap::new(),
            value_aliases: BTreeSet::new(),
            phi_inputs: BTreeMap::new(),
            branch_conditions: BTreeMap::new(),
            folded_branches: BTreeSet::new(),
            condition_chains: BTreeMap::new(),
            deferred_conditionals: Vec::new(),
            local_slots: BTreeMap::new(),
            parenthesized: BTreeSet::new(),
        }
    }

    #[test]
    fn unsupported_and_invalid_input_are_separated() {
        // §4.2: a body-less method is a capability boundary; an input the
        // classification rejected is a contradiction (§4.3).
        let mut builder = ClassBuilder::minimal();
        builder.method(0x0401, "m", "()V", Vec::new());
        let bytes = builder.build();
        let class = ClassParser::parse(&bytes, &ParseOptions::default())
            .expect("fixture must parse")
            .class_file;
        let analysis =
            MethodAnalyzer::analyze_method(&class, &class.methods[0], &AnalysisOptions::default());
        let input = adapt_method_analysis(&class, &class.methods[0], &analysis);
        let graph = graph_placeholder(&input);
        assert_eq!(
            StatementInputStatus::classify(&input, &graph),
            StatementInputStatus::Unsupported,
            "an abstract method has no body to recover"
        );
        let unsupported = outcome(
            &input,
            &graph,
            StatementRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        assert_eq!(
            unsupported.status,
            RecoveryStatus::Unsupported,
            "{:?}",
            unsupported.diagnostics
        );
        assert_eq!(unsupported.result, None);
        assert_eq!(unsupported.diagnostics[0].code, codes::RCV_STMT_001);

        let (mut input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        input.ssa = None;
        assert_eq!(
            StatementInputStatus::classify(&input, &graph),
            StatementInputStatus::Invalid
        );
        assert!(!StatementInputStatus::Invalid.is_usable());
        assert!(StatementInputStatus::Partial.is_usable());
        let rejected = outcome(
            &input,
            &graph,
            StatementRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        assert_eq!(rejected.status, RecoveryStatus::Failed, "§4.3 rule 2");
    }

    #[test]
    fn inconsistent_ir_and_ssa_are_refused() {
        // §4.2 bullet 2: "CFG 与 IR 是否一致".
        let (mut input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        if let Some(ir) = input.ir.as_mut() {
            ir.blocks.remove(0);
        }
        assert_eq!(
            StatementInputStatus::classify(&input, &graph),
            StatementInputStatus::Invalid
        );
        let outcome = outcome(
            &input,
            &graph,
            StatementRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        assert_eq!(outcome.status, RecoveryStatus::Failed);
    }

    // -- Determinism and the validator (§22.3, §19) -----------------------

    #[test]
    fn the_same_input_yields_the_same_structure() {
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0x3D, 0x1C, 0xAC], "(I)I");
        let first = recovered(&input, &graph);
        let second = recovered(&input, &graph);
        assert_eq!(first, second, "frozen plan decision 5");
        let ids: Vec<String> = first
            .statements
            .iter()
            .map(|statement| statement.statement_id.to_string())
            .collect();
        assert_eq!(
            ids,
            vec![
                format!("stmt:{}:@0#0", input.method_context),
                format!("stmt:{}:@0#1", input.method_context),
                format!("stmt:{}:@0#2", input.method_context),
            ]
        );
        assert_eq!(
            first.order.len(),
            first.statements.len(),
            "the order table covers exactly the published statements"
        );
    }

    #[test]
    fn statistics_count_the_published_structure() {
        let (input, graph) = body_case(|_| vec![0x10, 0x0A, 0x3C, 0x1B, 0x3D, 0x1C, 0xAC], "(I)I");
        let outcome = outcome(
            &input,
            &graph,
            StatementRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        assert_eq!(outcome.statistics.statements, 3, "{:?}", outcome.statistics);
        assert!(outcome.statistics.charged_bytes > 0);
        assert!(outcome.statistics.expressions > 0);
    }

    #[test]
    fn validator_reports_broken_artifacts_without_repairing() {
        // §19.3: a dangling reference must be reported, never fixed.
        let (input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        let mut result = recovered(&input, &graph);
        result.statements[0]
            .expressions
            .push(JavaExpressionId("expr:missing:v999".to_string()));
        let validation = validate(&result, &graph, &input);
        assert_eq!(validation.status, StatementValidationStatus::Invalid);
        assert!(
            has_category(&validation, StatementValidationCode::ExpressionReference),
            "{:?}",
            validation.errors
        );
        // The validator does not touch the artifact it checks.
        assert_eq!(result.statements[0].expressions.len(), 2);
    }

    #[test]
    fn validator_refuses_invented_control_and_scope_structures() {
        let (input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        let mut result = recovered(&input, &graph);
        result.statements[0].statement_kind = JavaStatementKind::Continue;
        if let Some(body) = result.body.as_mut() {
            body.scope_id = Some(SemanticIdBuilder::scope_id(
                &input.method_context,
                "block",
                "@0",
            ));
        }
        let validation = validate(&result, &graph, &input);
        assert!(
            has_category(&validation, StatementValidationCode::ControlTransfer),
            "ADR-034: {:?}",
            validation.errors
        );
        assert!(
            has_category(&validation, StatementValidationCode::Scope),
            "ADR-037: {:?}",
            validation.errors
        );
    }

    #[test]
    fn validator_catches_dropped_effects_and_duplicate_anchors() {
        let (input, graph) = body_case(
            |builder| {
                let cls = builder.class("Foo");
                let bar = builder.name_and_type("bar", "()V");
                let bar_ref = builder.methodref(cls, bar);
                let [hi, lo] = cp2(bar_ref);
                vec![0xB8, hi, lo, 0xB8, hi, lo, 0xB1]
            },
            "()V",
        );
        // Dropping a call statement loses an effect (§3.7, ADR-033).
        let mut result = recovered(&input, &graph);
        let dropped = result.statements.remove(0);
        result.order.remove(&dropped.statement_id);
        result.body = None;
        let validation = validate(&result, &graph, &input);
        assert!(
            has_category(&validation, StatementValidationCode::SideEffect),
            "{:?}",
            validation.errors
        );
        // Publishing one expression twice would evaluate it twice (§7.5).
        let mut result = recovered(&input, &graph);
        let repeated = result.statements[0].expressions.clone();
        result.statements[1].expressions.extend(repeated);
        let validation = validate(&result, &graph, &input);
        assert!(
            has_category(&validation, StatementValidationCode::ExpressionReference),
            "{:?}",
            validation.errors
        );
    }

    #[test]
    fn validator_checks_return_form_and_order_consistency() {
        let (input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        let mut result = recovered(&input, &graph);
        result.statements[0].statement_kind = JavaStatementKind::Return {
            carries_value: false,
        };
        let validation = validate(&result, &graph, &input);
        assert!(
            has_category(&validation, StatementValidationCode::Return),
            "§12.3: {:?}",
            validation.errors
        );

        // §6.3: an order record that disagrees with the identity anchor.
        let (input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        let mut result = recovered(&input, &graph);
        let id = result.statements[0].statement_id.clone();
        let mut order = result.order.remove(&id).expect("order record");
        order.block_ordinal = 7;
        result.order.insert(id, order);
        let validation = validate(&result, &graph, &input);
        assert!(
            has_category(&validation, StatementValidationCode::Identity),
            "§6.1: {:?}",
            validation.errors
        );
    }

    #[test]
    fn validator_reports_incomplete_statements_as_partial() {
        let (input, graph) = body_case(|_| vec![0x1A, 0xAC], "(I)I");
        let mut result = recovered(&input, &graph);
        result.statements[0].status = SemanticNodeStatus::Partial;
        let validation = validate(&result, &graph, &input);
        assert_eq!(validation.status, StatementValidationStatus::Partial);
        assert_eq!(
            validation.incomplete_statements,
            vec![result.statements[0].statement_id.clone()]
        );
        assert!(!validation.is_clean());
    }

    #[test]
    fn status_and_tag_helpers_match_the_expression_stage() {
        assert_eq!(
            StatementRecoveryStatus::worst(
                StatementRecoveryStatus::Complete,
                StatementRecoveryStatus::Approximate
            ),
            StatementRecoveryStatus::Approximate
        );
        assert_eq!(
            StatementRecoveryStatus::worst(
                StatementRecoveryStatus::Partial,
                StatementRecoveryStatus::Approximate
            ),
            StatementRecoveryStatus::Partial
        );
        assert_eq!(
            StatementRecoveryStatus::from_node_status(SemanticNodeStatus::Invalid),
            StatementRecoveryStatus::Failed
        );
        assert_eq!(
            StatementRecoveryStatus::Unsupported.to_recovery_status(),
            RecoveryStatus::Unsupported
        );
        assert_eq!(
            StatementRecoveryStatus::default(),
            StatementRecoveryStatus::Complete
        );
        assert_eq!(StatementRecoveryStatus::Failed.tag(), "failed");
        assert_eq!(
            StatementValidationStatus::ValidWithWarnings.tag(),
            "valid-with-warnings"
        );
        assert_eq!(ClaimRole::SwitchSelector.tag(), "switch-selector");
        assert_eq!(TransferHint::Unknown.tag(), "unknown");
        assert!(!StatementCandidateKind::ControlTransfer.is_emitted());
        assert!(!StatementCandidateKind::Synchronized.is_emitted());
        assert!(!StatementCandidateKind::Assert.is_emitted());
        assert!(StatementCandidateKind::Return.is_emitted());
        assert_eq!(StatementCandidateKind::Empty.tag(), "empty");
        assert_eq!(
            DeclarationEvidence::DebugRangeStart.tag(),
            "debug-range-start"
        );
        assert_eq!(DeclarationPlacement::Deferred.tag(), "deferred");
    }

    #[test]
    fn helper_rules_are_documented_and_deterministic() {
        assert_eq!(
            DeclarationEvidence::DebugRangeStart.confidence(),
            SemanticConfidence::High
        );
        assert_eq!(
            DeclarationEvidence::FirstWriteInMethod.confidence(),
            SemanticConfidence::Medium
        );
        assert_eq!(
            evidence_inference(DeclarationEvidence::SyntheticBinding),
            InferenceKind::DerivedFromAnalysis
        );
        assert_eq!(
            evidence_inference(DeclarationEvidence::DebugRangeStart),
            InferenceKind::DirectMetadata
        );
        assert_eq!(
            compound_form(JavaOperator::UnsignedRightShift),
            Some(JavaOperator::UnsignedRightShiftAssign)
        );
        assert_eq!(compound_form(JavaOperator::Equal), None);
        assert_eq!(compound_form(JavaOperator::LogicalAnd), None);
        assert!(!operation_has_effects(&IrOperation::LocalLoad { index: 1 }));
        assert!(operation_has_effects(&IrOperation::LocalStore {
            index: 1,
            value: ValueId(0)
        }));
        assert!(operation_has_effects(&IrOperation::Algebraic {
            opcode: MONITOR_EXIT,
            mnemonic: "monitorexit",
            inputs: Vec::new(),
            outputs: Vec::new()
        }));
        assert!(!is_captured_field("value"));
        assert!(is_captured_field("this$0"));
        assert!(is_captured_field("val$age"));
        assert_eq!(descriptor_returns_value("()V"), Some(false));
        assert_eq!(descriptor_returns_value("(I)I"), Some(true));
        assert_eq!(descriptor_returns_value("not a descriptor"), None);
    }
}
