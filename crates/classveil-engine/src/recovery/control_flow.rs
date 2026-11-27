//! Structured control-flow recovery (JRX-M4-005).
//!
//! This stage turns the CFG, the dominance and post-dominance results, the
//! M3 loop forest and the M4-004 statement sequence into a Java control
//! structure tree. It re-reads no bytecode, re-solves no data flow,
//! discovers no natural loop and rebuilds no statement or expression:
//! §2.2 and §11.1 forbid a second authoritative implementation of anything
//! M3 already computed, and §15.4 forbids copying expressions or ordinary
//! statements. The tree therefore references the *existing*
//! [`JavaStatementId`] and [`JavaExpressionId`] values (§15.4, ADR-050),
//! and it never emits Java text (§17.1).
//!
//! ## Deviation recorded up front
//!
//! §6.1, §11.2 and §15.1 name three identifier types
//! (`ControlFlowRegionId`, `LoopRegionId`, `StructuredRegionId`). JRX-M4-002
//! §9 already defines one control-structure identity for exactly this
//! purpose, and every region this stage publishes *is* a control structure,
//! so all three are the model's [`JavaControlId`], built through
//! [`SemanticIdBuilder::control_id`] from a semantic anchor (the entry
//! block's bytecode offset plus a kind tag). Splitting one namespace into
//! three would have made cross-model references ambiguous without adding
//! any guarantee. The deviation is registered in the M4 acceptance report.
//!
//! ## Discovery algorithm (S1-S8)
//!
//! The walk is a top-down structured walk over the **normal** graph view
//! (§4.3 fixes that view for loops and conditions, and exceptional edges
//! stay with JRX-M4-006):
//!
//! 1. Sequence: a block whose normal successor has exactly this one
//!    predecessor continues the sequence (§7.2's merge conditions are
//!    checked by that predecessor count, by the external-entry test and by
//!    the scope's stop boundary).
//! 2. Conditional: a `Branch` terminator yields two arms; their join is
//!    their nearest common post-dominator (§8.3), never "an arbitrary
//!    common successor". If one arm *is* the join the structure is a
//!    single-branch `if` (§8.5); otherwise it is `if`-`else` (§8.4). An arm
//!    that has to be entered through the opposite side records a negated
//!    condition (§8.6) without touching evaluation counts, call counts,
//!    short-circuit structure, null checks or NaN comparisons.
//! 3. Short circuit: two branches that share one join, where the second is
//!    only reached through the first's non-exit side, are published as one
//!    `&&`/`||` condition over the claimed condition expressions (§9). The
//!    judgement is made on the CFG shape and the branch relation only, so
//!    §9.3's five conditions are properties of the structure, not
//!    assumptions.
//! 4. Switch: a `Switch` terminator yields case regions grouped by target
//!    with the integer keys M3 already ordered (§10.2, §10.4), the default
//!    region, the shared exit, and an explicit `FallThrough` relation
//!    between adjacent case blocks (§10.5, ADR-044). A group of labels that
//!    shares one block is never duplicated into two statement lists.
//! 5. Loop: every natural loop comes from M3's [`LoopInfo`] — header,
//!    latches, exits, nesting, preheader, entry count, reducibility
//!    (§11.1, ADR-041). The shape is classified as `while`, `do-while` or
//!    `for` (§11.3-§11.5); `for` needs the initialization, condition,
//!    update and body *and* the verified execution order, otherwise the
//!    loop is published as `while` with the update inside (§11.6).
//!    Enhanced `for` is only published when the complete compiler pattern
//!    is present (§11.7, ADR-046).
//! 6. Break/continue: resolved against the region stack (§12.3). A target
//!    that is the exit of the innermost loop or switch is a `break`, a
//!    target that is the header/condition/update position of a loop is a
//!    `continue` (§12.2 — for a `for` loop the update is part of the
//!    continue path). A target that plain `break`/`continue` cannot express
//!    gets a label; labels are never invented for form (§12.4, ADR-047).
//! 7. Irreducible control flow: with the default `PreserveWithLabels`
//!    policy a multi-entry loop is published as a labelled `while (true)`
//!    with breaks only when the label structure provably reproduces the
//!    CFG entries; otherwise the region is `Unstructured`, the CFG
//!    provenance is kept, a diagnostic is published and the method degrades
//!    to `Partial` without losing the regions that were recovered (§14.3,
//!    ADR-048).
//!
//! Every normal edge is attributed (§16.2) and the twelve validator
//! categories of §16.1 check the published tree; like every other stage in
//! this subsystem the validator never rewrites what it finds (§19.3 of
//! JRX-M4-004, §16.3 here).
//!
//! Determinism, bounded work and checked arithmetic hold here too: the walk
//! order is reverse post order, region recursion is gated by
//! [`RecoveryLimits::max_region_depth`], the region count by
//! [`RecoveryLimits::max_region_count`], every set is a `BTreeMap` or
//! `BTreeSet`, and no HashMap iteration reaches the output.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::analysis::cfg::EdgeId;
use crate::analysis::dominance::{DominatorTree, PostDominatorTree, compute_post_dominance};
use crate::analysis::loop_::LoopInfo;

use super::adapter::{BasicBlockId, IrTerminator, MethodIR, MethodSemanticInput};
use super::expression::ExpressionGraph;
use super::limits::CancellationToken;
use super::model::identity::{
    JavaControlId, JavaExpressionId, JavaMethodId, JavaStatementId, SemanticIdBuilder,
};
use super::model::provenance::{
    SemanticNodeStatus, SemanticOrigin, SemanticUncertainty, SourceOrigin,
};
use super::model::semantics::{JavaOperator, JavaStatementKind, JavaStatementSemantic};
use super::statement::{StatementRecoveryResult, StatementRecoveryStatus};
use super::{
    RecoveryBudget, RecoveryDiagnostic, RecoveryLimits, RecoveryOutcome, RecoveryStage,
    RecoveryStatistics, RecoveryStatus, codes,
};

/// Approximate cost charged per published region, mirroring the
/// expression and statement stages' per-item charge.
const REGION_COST_BYTES: u64 = 256;

/// Blocks the shared-continuation search may look at for one branch (§8.4).
/// A branch whose arms never reconverge is decided by a walk over the arm, so
/// the walk needs a bound of its own rather than the region budget's.
const REJOIN_SCAN_LIMIT: usize = 64;

/// Identity of a control-flow region: the model's control-structure
/// identity (§6.1, see the module doc for the recorded deviation).
pub type RegionId = JavaControlId;

/// The working map of edge attributions built during §16.2: one class and
/// owning region per normal CFG edge, keyed by its endpoints.
type EdgeClasses = BTreeMap<(BasicBlockId, BasicBlockId), (Option<EdgeClass>, Option<RegionId>)>;

// ---------------------------------------------------------------------------
// Input completeness and status (§4.2, §15.2, §15.3)
// ---------------------------------------------------------------------------

/// How complete the adapted input is for control-flow recovery (§4.2).
///
/// The six verifications §4.2 lists are answered here rather than by a
/// single "is some field None" test: the two graph views, the dominator
/// tree, the post-dominator tree, the loop forest's view, the SSA phi edge
/// identities and the statement/expression provenance are each checked
/// against the CFG they claim to describe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ControlFlowInputStatus {
    /// Every input is present and consistent.
    Complete,
    /// Recovery can run, but at least one input is partial (§4.2, §14.4).
    Partial,
    /// No structure may be recovered for this method.
    Unsupported,
    /// The inputs contradict each other and must not be consumed (§4.3).
    Invalid,
}

impl ControlFlowInputStatus {
    /// Classifies one adapted method together with the statement structure
    /// M4-004 published for it.
    pub fn classify(
        input: &MethodSemanticInput,
        statements: &StatementRecoveryResult,
        graph: &ExpressionGraph,
    ) -> Self {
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
        if graph.status == super::expression::ExpressionRecoveryStatus::Failed
            || statements.status == StatementRecoveryStatus::Failed
        {
            // §4.2 rule 6: a structure whose upstream failed cannot be
            // consumed here.
            return Self::Invalid;
        }
        // §4.2 bullet 1: CFG and IR must describe the same blocks.
        let cfg_blocks = ir.cfg.blocks().len();
        let ir_blocks = ir.blocks.len();
        if ir_blocks != cfg_blocks.saturating_sub(1) {
            // The virtual exit block carries no IR block.
            return Self::Invalid;
        }
        for ir_block in &ir.blocks {
            if ir.cfg.block(ir_block.id).is_none() {
                return Self::Invalid;
            }
        }
        if input.ssa.is_none() || input.def_use.is_none() || input.dominance.is_none() {
            return Self::Invalid;
        }
        if !ir.fully_lifted() || input.loops.is_none() || input.types.is_none() {
            return Self::Partial;
        }
        if statements.status != StatementRecoveryStatus::Complete
            || graph.status != super::expression::ExpressionRecoveryStatus::Complete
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

/// Which graph the structural walk reads (§4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum ControlFlowGraphView {
    /// Normal edges only: the default for loops and conditions (§4.3).
    #[default]
    Normal,
    /// Normal edges plus the exceptional edges M3 recorded. Exception
    /// *structure* is still JRX-M4-006's conclusion; this view only widens
    /// reachability, and mixing it with normal-view dominance results is
    /// what §4.3 forbids, so the validator keeps the views apart.
    NormalWithExceptional,
}

impl ControlFlowGraphView {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::NormalWithExceptional => "normal-plus-exceptional",
        }
    }
}

/// Status of the control-flow stage (§15.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum ControlFlowRecoveryStatus {
    /// Every structure was recovered inside the support scope.
    #[default]
    Complete,
    /// Some structure could not be recovered.
    Partial,
    /// Part of the result relies on inference.
    Approximate,
    /// An unsupported control shape was hit.
    Unsupported,
    /// Recovery itself failed.
    Failed,
}

impl ControlFlowRecoveryStatus {
    /// Aggregation rank, identical to the other M4 stages so a pipeline
    /// aggregation never has to know which stage produced a status.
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

/// Per-region recovery state (§15.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RegionStatus {
    /// The structure is fully explained by the CFG.
    Valid,
    /// The structure is right but a part of it was left to another stage.
    Partial,
    /// The region contains an irreducible component.
    Irreducible,
    /// No Java structure expresses this region reliably.
    Unstructured,
    /// A language or JVM shape this version does not support.
    Unsupported,
    /// The published structure contradicts the input.
    Invalid,
}

impl RegionStatus {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::Partial => "partial",
            Self::Irreducible => "irreducible",
            Self::Unstructured => "unstructured",
            Self::Unsupported => "unsupported",
            Self::Invalid => "invalid",
        }
    }

    /// Whether a parent may treat this child as finished.
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Valid | Self::Partial)
    }
}

/// How irreducible control flow is treated (§14.2, frozen plan decision 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum IrreducibleRecoveryPolicy {
    /// Keep the region as unsupported structure.
    PreserveUnsupported,
    /// Try to structure it anyway.
    AttemptStructuring,
    /// Structure it with labels, but only where the result provably
    /// reproduces the CFG behaviour (the V1 default).
    #[default]
    PreserveWithLabels,
}

impl IrreducibleRecoveryPolicy {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::PreserveUnsupported => "preserve-unsupported",
            Self::AttemptStructuring => "attempt-structuring",
            Self::PreserveWithLabels => "preserve-with-labels",
        }
    }

    /// Whether labels may be created by this policy (§12.4, §14.3).
    pub fn allows_labels(self) -> bool {
        matches!(self, Self::PreserveWithLabels)
    }

    /// Whether the policy ever structures an irreducible region (§14.4).
    ///
    /// `AttemptStructuring` is honest about its name: V1 does not
    /// implement the node-splitting transformation it would need, and
    /// §14.3 forbids fabricating a structure that is not provable, so this
    /// policy degrades to the same verified-labelled path.
    pub fn structures_in_v1(self) -> bool {
        matches!(self, Self::PreserveWithLabels | Self::AttemptStructuring)
    }
}

// ---------------------------------------------------------------------------
// Region model (§6, §10.3, §11.2)
// ---------------------------------------------------------------------------

/// Region classification (§6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RegionKind {
    /// A conditional structure with one arm.
    Conditional,
    /// A conditional structure with both arms.
    IfElse,
    /// A `switch` statement or expression.
    Switch,
    /// A loop of any shape.
    Loop,
    /// A linear statement sequence (§7.1).
    Sequence,
    /// An exception-structured region, owned by JRX-M4-006.
    Exception,
    /// A region containing an irreducible component (§14).
    Irreducible,
    /// A region no Java structure expresses (§14.3).
    Unstructured,
    /// A region the inputs do not explain (§6.4 rule 7).
    Unknown,
}

impl RegionKind {
    /// Stable tag for reports, and the identity tag of a region.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Conditional => "conditional",
            Self::IfElse => "if-else",
            Self::Switch => "switch",
            Self::Loop => "loop",
            Self::Sequence => "sequence",
            Self::Exception => "exception",
            Self::Irreducible => "irreducible",
            Self::Unstructured => "unstructured",
            Self::Unknown => "unknown",
        }
    }
}

/// One exit boundary of a region (§6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RegionExit {
    /// Block whose terminator reaches the boundary.
    pub source: BasicBlockId,
    /// Block the boundary leads to, when there is one.
    pub target: Option<BasicBlockId>,
    /// The CFG edge that produced it, when a normal edge did (§16.2).
    pub edge_id: Option<EdgeId>,
    /// Classification.
    pub exit_kind: RegionExitKind,
}

/// Exit classification (§6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RegionExitKind {
    /// Reaches the region's join or the next block in sequence.
    FallThrough,
    /// A method return.
    Return,
    /// An `athrow`.
    Throw,
    /// A jump out of a loop or switch: the `break` candidate.
    BreakCandidate,
    /// A jump to a loop's continue position.
    ContinueCandidate,
    /// A transfer this region does not own.
    ExternalTransfer,
    /// Unknown boundary (§6.4 rule 7).
    Unknown,
}

impl RegionExitKind {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::FallThrough => "fall-through",
            Self::Return => "return",
            Self::Throw => "throw",
            Self::BreakCandidate => "break-candidate",
            Self::ContinueCandidate => "continue-candidate",
            Self::ExternalTransfer => "external-transfer",
            Self::Unknown => "unknown",
        }
    }

    /// Whether the exit is still only a candidate (§12.1, §14).
    pub fn is_candidate(self) -> bool {
        matches!(self, Self::BreakCandidate | Self::ContinueCandidate)
    }
}

/// Loop shape (§11.3-§11.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LoopShape {
    /// Condition at the header, body may run zero times (§11.3).
    While,
    /// Body first, condition after it, body runs at least once (§11.4).
    DoWhile,
    /// Initialization, condition and update verified as a `for` (§11.5).
    For,
    /// The complete compiler pattern of an enhanced `for` (§11.7).
    EnhancedFor,
    /// A loop whose shape the inputs do not decide (§11.6).
    Indeterminate,
}

impl LoopShape {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::While => "while",
            Self::DoWhile => "do-while",
            Self::For => "for",
            Self::EnhancedFor => "enhanced-for",
            Self::Indeterminate => "indeterminate",
        }
    }
}

/// The condition of a structure, as a reference to the expressions the
/// expression stage published (§9, §15.4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum ControlCondition {
    /// One branch block's claimed condition expressions.
    Simple {
        /// Block whose terminator owns the condition.
        block: BasicBlockId,
        /// Condition expression nodes, in evaluation order.
        nodes: Vec<JavaExpressionId>,
        /// Whether the structure needs the negation of those expressions
        /// (§8.6).
        negated: bool,
    },
    /// A short-circuit combination of two conditions (§9.1, §9.2).
    ShortCircuit {
        /// `LogicalAnd` or `LogicalOr`, never a guess (§9.3).
        operator: JavaOperator,
        /// Left operand: the condition that is evaluated first.
        left: Box<ControlCondition>,
        /// Right operand: the condition evaluated only when needed.
        right: Box<ControlCondition>,
        /// Blocks whose branches were folded into this expression.
        blocks: Vec<BasicBlockId>,
    },
    /// A condition this stage could not express as a structure.
    Unknown {
        /// Block whose terminator should own it.
        block: BasicBlockId,
        /// Why (§4.3 rule 4).
        reason: String,
    },
}

/// One integer switch label (§10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SwitchLabel {
    /// A `case` with its JVM constant.
    Case {
        /// Case key from the jump table.
        key: i32,
    },
    /// The `default` label.
    Default,
    /// A label the jump table names but the inputs cannot map to a Java
    /// `case`: recorded, never dropped (§10.4, §16.3 rule 7).
    Unknown {
        /// Index into the switch operand list.
        index: u32,
    },
}

/// One case group of a switch (§10.3).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SwitchCaseRegion {
    /// Labels that reach this group, in table order (§10.4).
    pub labels: Vec<SwitchLabel>,
    /// Entry block of the shared execution region.
    pub entry: BasicBlockId,
    /// Statements of the group in sequence order (§10.5: shared groups are
    /// referenced, never copied).
    pub statements: Vec<JavaStatementId>,
    /// The group this one falls through to, when it does (§10.5, ADR-044).
    pub next_case: Option<usize>,
    /// Whether the group leaves the switch on its own, so no `break` is
    /// needed (§10.6).
    pub terminates: bool,
    /// Region status of the group.
    pub status: RegionStatus,
}

/// A recovered switch (§10.3).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SwitchRegion {
    /// Selector expression (§10.2).
    pub selector: JavaExpressionId,
    /// Case groups in table order.
    pub cases: Vec<SwitchCaseRegion>,
    /// The default group, when the table has one.
    pub default_region: Option<Box<SwitchCaseRegion>>,
    /// Shared exit block, when the switch has one (§10.6).
    pub exit: Option<BasicBlockId>,
    /// Block carrying the switch terminator (§10.3).
    pub source_terminator: BasicBlockId,
    /// Whether the pattern is a `String` switch (§10.7).
    pub string_switch: bool,
    /// Whether the pattern is an `enum` switch (§10.8).
    pub enum_switch: bool,
    /// Whether this is a switch *expression* (§10.9).
    pub is_expression: bool,
    /// Why a `String`/`enum` pattern was or was not collapsed (§10.7).
    pub pattern_reason: Option<String>,
}

/// A recovered loop (§11.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoopRegion {
    /// M3's loop identity, reused rather than re-derived (§11.1, ADR-041).
    pub loop_id: u32,
    /// Loop header block.
    pub header: BasicBlockId,
    /// Body blocks including the header, in M3's order.
    pub body: Vec<BasicBlockId>,
    /// Back-edge tails.
    pub latches: Vec<BasicBlockId>,
    /// Boundary exits.
    pub exits: Vec<RegionExit>,
    /// Enclosing loop, when nested (§13.1).
    pub parent_loop: Option<u32>,
    /// Nested loops inside this one.
    pub children: Vec<u32>,
    /// Whether the loop is reducible (§14).
    pub reducible: bool,
    /// The recovered shape.
    pub shape: LoopShape,
    /// Initialization statements, for the `for` shape (§11.5).
    pub init_statements: Vec<JavaStatementId>,
    /// Condition of the loop, if any.
    pub condition: Option<ControlCondition>,
    /// Update statements, for the `for` shape (§11.5).
    pub update_statements: Vec<JavaStatementId>,
    /// Region status.
    pub status: RegionStatus,
    /// Why the shape was chosen or degraded (§11.6).
    pub reason: Option<String>,
}

/// A node of the structured statement tree (§15.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StructuredRegion {
    /// Region identity (§6.1).
    pub region_id: RegionId,
    /// Classification (§6.2).
    pub kind: RegionKind,
    /// Entry block (§6.4 rule 1).
    pub entry: BasicBlockId,
    /// Blocks owned by the region (§6.4 rule 3).
    pub blocks: Vec<BasicBlockId>,
    /// Statements of the region in execution order (§15.1).
    pub statements: Vec<JavaStatementId>,
    /// Child regions (§13.2).
    pub children: Vec<RegionId>,
    /// Enclosing region (§6.1).
    pub parent: Option<RegionId>,
    /// Boundary exits (§6.4 rule 2).
    pub exits: Vec<RegionExit>,
    /// Condition, for conditional regions (§8).
    pub condition: Option<ControlCondition>,
    /// Loop facts, for loop regions (§11.2).
    pub loop_region: Option<LoopRegion>,
    /// Switch facts, for switch regions (§10.3).
    pub switch_region: Option<SwitchRegion>,
    /// Label attached to this region (§12.4).
    pub label: Option<String>,
    /// Evidence (§16.1 `ProvenanceValidator`).
    pub provenance: SemanticOrigin,
    /// Region status (§15.3).
    pub status: RegionStatus,
    /// Local uncertainties (§12 of JRX-M4-002).
    pub uncertainty: Vec<SemanticUncertainty>,
}

/// A resolved control transfer (§12.3, ADR-047).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TransferResolution {
    /// Block whose terminator performed the jump.
    pub source: BasicBlockId,
    /// Offset of that terminator.
    pub bytecode_offset: u32,
    /// Jump target block.
    pub target: BasicBlockId,
    /// What it turned out to mean (§12.1, §12.2).
    pub resolution: TransferResolutionKind,
    /// Region the transfer belongs to.
    pub owner: Option<RegionId>,
    /// Label when the plain form could not express the target (§12.4).
    pub label: Option<String>,
    /// Statement published for it, when one was.
    pub statement: Option<JavaStatementId>,
    /// Evidence for the decision (§16.3 rule 5).
    pub reason: String,
}

/// Control transfer classification (§12, §14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TransferResolutionKind {
    /// Leaves the innermost loop or switch (§12.1).
    Break,
    /// Reaches a loop's continue position (§12.2).
    Continue,
    /// Leaves an enclosing labelled structure (§12.4).
    LabelledBreak,
    /// Continues an enclosing labelled loop (§12.4).
    LabelledContinue,
    /// A fall-through into the next block of the same sequence.
    SequenceEdge,
    /// The end of a structure's arm, reaching its join.
    JoinEdge,
    /// A transfer no structure in the stack owns (§14.3).
    ExternalTransfer,
    /// Target not explained by the recovered structure.
    Unknown,
}

impl TransferResolutionKind {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Break => "break",
            Self::Continue => "continue",
            Self::LabelledBreak => "labelled-break",
            Self::LabelledContinue => "labelled-continue",
            Self::SequenceEdge => "sequence",
            Self::JoinEdge => "join",
            Self::ExternalTransfer => "external-transfer",
            Self::Unknown => "unknown",
        }
    }

    /// Whether the resolution produced a Java transfer statement.
    pub fn is_transfer(self) -> bool {
        matches!(
            self,
            Self::Break | Self::Continue | Self::LabelledBreak | Self::LabelledContinue
        )
    }
}

/// Attribution of one normal CFG edge (§16.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EdgeClass {
    /// Inside one region.
    RegionInternal,
    /// The taken or not-taken side of a condition (§8.2).
    Branch,
    /// A back edge into a loop header (§11.1).
    LoopBack,
    /// An edge leaving a loop body (§11.3).
    LoopExit,
    /// A `switch` case edge (§10.2).
    SwitchCase,
    /// A `switch` default edge (§10.2).
    SwitchDefault,
    /// The edge a `break` was resolved from (§12.1).
    Break,
    /// The edge a `continue` was resolved from (§12.2).
    Continue,
    /// A method return edge (§6.3).
    Return,
    /// An `athrow` edge (§6.3).
    Throw,
    /// A case fall-through (§10.5).
    FallThroughEdge,
}

impl EdgeClass {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::RegionInternal => "region-internal",
            Self::Branch => "branch",
            Self::LoopBack => "loop-back",
            Self::LoopExit => "loop-exit",
            Self::SwitchCase => "switch-case",
            Self::SwitchDefault => "switch-default",
            Self::Break => "break",
            Self::Continue => "continue",
            Self::Return => "return",
            Self::Throw => "throw",
            Self::FallThroughEdge => "fall-through",
        }
    }
}

/// One attributed edge (§16.2 "无法归属的边必须显式记录").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EdgeAttribution {
    /// The CFG edge.
    pub edge: EdgeId,
    /// Source block.
    pub source: BasicBlockId,
    /// Target block.
    pub target: BasicBlockId,
    /// Classification, `None` when the walk could not attribute it.
    pub class: Option<EdgeClass>,
    /// Region the attribution belongs to.
    pub owner: Option<RegionId>,
}

/// The published structure tree (§15.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StructuredControlFlow {
    /// Method the structure belongs to.
    pub method_id: JavaMethodId,
    /// Root region identity.
    pub root: RegionId,
    /// All regions, in discovery order.
    pub regions: Vec<StructuredRegion>,
    /// Region index by entry block, outermost first (§13.3 rule 1).
    pub region_of_block: BTreeMap<BasicBlockId, RegionId>,
    /// Loop index by M3 loop id (§11.1).
    pub loops: BTreeMap<u32, RegionId>,
    /// Resolved control transfers (§12.3).
    pub transfers: Vec<TransferResolution>,
    /// Edge attributions (§16.2).
    pub edges: Vec<EdgeAttribution>,
    /// Statements this stage published (break, continue, label) (§12.3
    /// step 8). Ordinary statements and expressions are never re-created
    /// here (§15.4).
    pub structure_statements: Vec<JavaStatementSemantic>,
    /// Stage status (§15.2).
    pub status: ControlFlowRecoveryStatus,
    /// Findings of this stage.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// One item of a region's program order: a block whose statements belong
/// here, or a nested region (§15.4, §13.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SequenceItem {
    /// The statements of one owned block, in the block's own order.
    Block(BasicBlockId),
    /// A nested region, at the position its entry occupies.
    Child(RegionId),
}

// ---------------------------------------------------------------------------
// Stage contract (§17)
// ---------------------------------------------------------------------------

/// Tuning knobs (§17).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ControlFlowRecoveryOptions {
    /// Which graph view the walk reads (§4.3).
    pub graph_view: ControlFlowGraphView,
    /// How irreducible control flow is treated (§14.2).
    pub irreducible_policy: IrreducibleRecoveryPolicy,
    /// Fold `&&`/`||` shapes into one condition (§9).
    pub enable_short_circuit_recovery: bool,
    /// Recognise the `String` switch pattern (§10.7).
    pub enable_string_switch_recovery: bool,
    /// Recognise the `enum` switch pattern (§10.8).
    pub enable_enum_switch_recovery: bool,
    /// Recognise switch expressions (§10.9).
    pub enable_switch_expression_recovery: bool,
    /// Recognise enhanced `for` loops (§11.7).
    pub enable_enhanced_for_recovery: bool,
    /// Region depth ceiling, narrowed by [`RecoveryLimits`].
    pub max_region_depth: usize,
    /// Region count ceiling, narrowed by [`RecoveryLimits`].
    pub max_region_count: usize,
}

impl Default for ControlFlowRecoveryOptions {
    fn default() -> Self {
        Self {
            // §4.3: normal edges are the primary view for loops and
            // conditions.
            graph_view: ControlFlowGraphView::default(),
            // Frozen plan decision 8.
            irreducible_policy: IrreducibleRecoveryPolicy::default(),
            // §9 is decidable from the CFG shape alone, so it is on.
            enable_short_circuit_recovery: true,
            // P2 capabilities (frozen plan decision 13): the framework is
            // present, the recognition is off until its evidence is
            // complete, and an unrecognised pattern keeps the structure
            // the bytecode shows (§10.7, §10.8).
            enable_string_switch_recovery: false,
            enable_enum_switch_recovery: false,
            enable_switch_expression_recovery: false,
            // §11.7 requires the complete compiler pattern.
            enable_enhanced_for_recovery: false,
            max_region_depth: 32,
            max_region_count: 4096,
        }
    }
}

impl ControlFlowRecoveryOptions {
    /// The depth ceiling in force: the narrower of request and subsystem
    /// limit (§18, frozen plan decision 5).
    pub fn effective_region_depth(&self, limits: &RecoveryLimits) -> usize {
        usize::try_from(limits.max_region_depth)
            .unwrap_or(usize::MAX)
            .min(self.max_region_depth)
    }

    /// The region-count ceiling in force (§18).
    pub fn effective_region_count(&self, limits: &RecoveryLimits) -> usize {
        usize::try_from(limits.max_region_count)
            .unwrap_or(usize::MAX)
            .min(self.max_region_count)
    }
}

/// One stage request (§17).
///
/// §17 lists `cfg`, `dominators`, `post_dominators`, `loops`, `ssa`,
/// `statements` and `expressions` as separate references. The engine's
/// frozen input record (frozen plan decision 1) already carries the M3
/// artifacts through [`MethodSemanticInput`], the post-dominator tree is
/// the one fact M3 does not retain and is therefore recomputed from M3's
/// own [`compute_post_dominance`] on M3's own CFG — never re-derived by a
/// second algorithm — and `statements` is M4-004's published artifact.
#[derive(Debug)]
pub struct ControlFlowRecoveryRequest<'a> {
    /// Adapted M3 artifacts for one method (§4.1).
    pub input: &'a MethodSemanticInput,
    /// M4-004's statement structure (§15.4).
    pub statements: &'a StatementRecoveryResult,
    /// Expression graph the conditions refer to (§9, §15.4).
    pub graph: &'a ExpressionGraph,
    /// Tuning knobs.
    pub options: ControlFlowRecoveryOptions,
    /// Resource limits (frozen plan decision 5).
    pub limits: RecoveryLimits,
    /// Allocation accounting.
    pub budget: &'a mut RecoveryBudget,
    /// Cooperative cancellation (§17.1, §18).
    pub cancellation: CancellationToken,
}

/// Result of the stage (§17).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StructuredControlFlowRecoveryResult {
    /// Method the structure belongs to.
    pub method_id: JavaMethodId,
    /// The structure, absent when nothing consistent remains.
    pub structure: Option<StructuredControlFlow>,
    /// Stage status (§15.2).
    pub status: ControlFlowRecoveryStatus,
    /// Findings of this stage.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// Stage entry point (§17).
///
/// §17 sketches `Result<_, ControlFlowRecoveryError>`; the subsystem's
/// frozen outcome shape (frozen plan decision 2) carries the same three
/// facts — status, artifact, findings — and additionally keeps a degraded
/// structure publishable, which a `Result` would force either to discard
/// or to launder. `RecoveryError` stays the channel for internal
/// inconsistency.
pub trait ControlFlowRecoveryEngine {
    /// Recovers the structure of one method.
    fn recover(
        &self,
        request: ControlFlowRecoveryRequest<'_>,
    ) -> RecoveryOutcome<StructuredControlFlowRecoveryResult>;
}

/// The V1 engine.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultControlFlowRecovery;

impl ControlFlowRecoveryEngine for DefaultControlFlowRecovery {
    fn recover(
        &self,
        request: ControlFlowRecoveryRequest<'_>,
    ) -> RecoveryOutcome<StructuredControlFlowRecoveryResult> {
        recover_control_flow(request)
    }
}

// ---------------------------------------------------------------------------
// The recovery run (§5.1 components, §5.3 stages S0-S10)
// ---------------------------------------------------------------------------

/// Bookkeeping of the builder, before publication (§15.1).
#[derive(Default)]
pub(crate) struct Built {
    regions: Vec<StructuredRegion>,
    region_of_block: BTreeMap<BasicBlockId, RegionId>,
    loops: BTreeMap<u32, RegionId>,
    transfers: Vec<TransferResolution>,
    edges: Vec<EdgeAttribution>,
    structure_statements: Vec<JavaStatementSemantic>,
    root: Option<RegionId>,
    status: ControlFlowRecoveryStatus,
    stop: Option<String>,
    cancelled: bool,
    diagnostics: Vec<RecoveryDiagnostic>,
    labels: u32,
}

impl Built {
    /// Degradation is cumulative and never improves (§15.2, frozen plan
    /// decision 2).
    fn degrade(&mut self, status: ControlFlowRecoveryStatus) {
        self.status = ControlFlowRecoveryStatus::worst(self.status, status);
    }

    /// Records a finding in the stage's own track.
    fn finding(&mut self, severity: FindingSeverity, code: &'static str, message: String) {
        let diagnostic = match severity {
            FindingSeverity::Warning => {
                RecoveryDiagnostic::warning(RecoveryStage::ControlFlow, code, message)
            }
            FindingSeverity::Info => {
                RecoveryDiagnostic::info(RecoveryStage::ControlFlow, code, message)
            }
        };
        self.diagnostics.push(diagnostic);
    }
}

/// Severity vocabulary used while building; like the statement stage, the
/// builder has no error level, because an integrity violation belongs to
/// the validator (§16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindingSeverity {
    Warning,
    Info,
}

/// The control-flow recovery run for one method.
struct ControlFlowRun<'a> {
    input: &'a MethodSemanticInput,
    ir: &'a MethodIR,
    options: &'a ControlFlowRecoveryOptions,
    limits: &'a RecoveryLimits,
    cancellation: CancellationToken,
    /// Dominance, reused from M3 rather than re-derived (§4.1, ADR-040).
    dominators: Option<&'a DominatorTree>,
    /// Post-dominance, from M3's own pass (§4.1, ADR-040).
    post: Option<PostDominatorTree>,
    /// Normal edge ids per (source, target), in edge order (§16.2).
    edge_ids: BTreeMap<(BasicBlockId, BasicBlockId), Vec<EdgeId>>,
    /// M3 loops by header, ascending by loop id (§11.1).
    loops_by_head: BTreeMap<BasicBlockId, Vec<&'a LoopInfo>>,
    /// Statements of one block, in the block's own ordinal order.
    block_statements: BTreeMap<BasicBlockId, Vec<JavaStatementId>>,
    /// Condition expressions claimed for one branch block (§7.2).
    conditions: BTreeMap<BasicBlockId, Vec<JavaExpressionId>>,
    /// Switch selector claimed for one switch block (§10.2).
    selectors: BTreeMap<BasicBlockId, JavaExpressionId>,
    /// Branch head → the blocks its `&&`/`||` header carries (§9.1, condition
    /// position), which this stage must not structure as nested conditionals.
    chains: BTreeMap<BasicBlockId, Vec<BasicBlockId>>,
}

impl<'a> ControlFlowRun<'a> {
    /// Prepares one method: every derived view is computed once, so no
    /// per-region decision rescans the CFG (§18 memoization).
    fn new(
        input: &'a MethodSemanticInput,
        statements: &'a StatementRecoveryResult,
        ir: &'a MethodIR,
        graph: &'a ExpressionGraph,
        options: &'a ControlFlowRecoveryOptions,
        limits: &'a RecoveryLimits,
        cancellation: CancellationToken,
    ) -> Self {
        let post = compute_post_dominance(&ir.cfg).result;
        let mut edge_ids: BTreeMap<(BasicBlockId, BasicBlockId), Vec<EdgeId>> = BTreeMap::new();
        for edge in ir.cfg.edges() {
            // §4.3: the normal view is the primary structure view; the
            // exceptional edges stay with JRX-M4-006 and are never mixed
            // into dominance decisions here.
            if !matches!(edge.kind, crate::analysis::cfg::EdgeKind::Normal(_)) {
                continue;
            }
            edge_ids
                .entry((edge.source, edge.target))
                .or_default()
                .push(edge.id);
        }
        let mut loops_by_head: BTreeMap<BasicBlockId, Vec<&'a LoopInfo>> = BTreeMap::new();
        if let Some(forest) = input.loops.as_ref() {
            for info in &forest.loops {
                loops_by_head.entry(info.head).or_default().push(info);
            }
        }
        // Statements per CFG block, rebuilt from the order M4-004
        // published: its block anchor is the block's leader offset, which
        // is unique inside one method (§6.1, §6.3).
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
        let mut conditions: BTreeMap<BasicBlockId, Vec<JavaExpressionId>> = BTreeMap::new();
        let mut selectors: BTreeMap<BasicBlockId, JavaExpressionId> = BTreeMap::new();
        for claim in &statements.claims {
            match claim.role {
                super::statement::ClaimRole::IfCondition => {
                    conditions.insert(claim.block, claim.nodes.clone());
                }
                super::statement::ClaimRole::SwitchSelector => {
                    if let Some(first) = claim.nodes.first() {
                        selectors.insert(claim.block, first.clone());
                    }
                }
                _ => {}
            }
        }
        Self {
            input,
            ir,
            options,
            limits,
            cancellation,
            dominators: input.dominance.as_ref().map(|d| &d.dominators),
            post,
            edge_ids,
            loops_by_head,
            block_statements,
            conditions,
            selectors,
            chains: graph
                .condition_chains
                .iter()
                .map(|(head, members)| {
                    (
                        BasicBlockId(*head),
                        members.iter().copied().map(BasicBlockId).collect(),
                    )
                })
                .collect(),
        }
    }

    // ---------------------------------------------------------------------
    // Read-only views over the adapted input (§5.1 components)
    // ---------------------------------------------------------------------

    /// Normal successors of a block, in CFG edge order (§4.3).
    fn succs(&self, b: BasicBlockId) -> Vec<BasicBlockId> {
        self.ir.cfg.normal_successors(b)
    }

    /// The lifted terminator of a block, copied out so it never borrows
    /// `self` across a mutable walk (§5.3).
    fn term(&self, b: BasicBlockId) -> Option<IrTerminator> {
        self.ir.block(b).map(|block| block.terminator.clone())
    }

    /// Leader offset of a block, the anchor every region identity uses.
    fn offset(&self, b: BasicBlockId) -> u32 {
        self.ir
            .cfg
            .block(b)
            .map(|block| block.start_offset)
            .unwrap_or(0)
    }

    /// Immediate post-dominator, reused from M3's pass (§4.1, ADR-040).
    /// `None` means the block is the (virtual) exit boundary.
    fn ipdom(&self, b: BasicBlockId) -> Option<BasicBlockId> {
        self.post.as_ref().and_then(|p| p.ipdom(b).flatten())
    }

    /// Whether `a` dominates `b`, from M3's dominator tree (§3.4, ADR-040).
    fn dominates(&self, a: BasicBlockId, b: BasicBlockId) -> bool {
        self.dominators.is_some_and(|d| d.dominates(a, b))
    }

    /// Whether a block has already been claimed by a region (§6.4 rule 3).
    fn assigned(&self, built: &Built, b: BasicBlockId) -> bool {
        built.region_of_block.contains_key(&b)
    }

    /// The innermost loop M3 found whose header is this block, if any
    /// (§11.1, ADR-041).
    fn loop_at(&self, b: BasicBlockId) -> Option<&'a LoopInfo> {
        self.loops_by_head.get(&b).and_then(|v| v.first().copied())
    }

    // ---------------------------------------------------------------------
    // Region construction helpers (§6, §13, §18)
    // ---------------------------------------------------------------------

    /// Creates one region and returns its identity, or `None` when the
    /// region-count or memory budget is exhausted (§18: the run stops
    /// publishing rather than over-committing).
    fn new_region(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        kind: RegionKind,
        entry: BasicBlockId,
        parent: Option<RegionId>,
    ) -> Option<RegionId> {
        if built.regions.len() >= self.options.effective_region_count(self.limits) {
            self.note_region_limit(built);
            return None;
        }
        if let Err(error) = budget.charge(REGION_COST_BYTES) {
            if built.stop.is_none() {
                built.stop = Some(error.to_string());
                built.degrade(ControlFlowRecoveryStatus::Partial);
                built.finding(
                    FindingSeverity::Warning,
                    codes::RCV_CTRL_011,
                    "the control-flow memory budget was reached; deeper structures are left unpublished".to_string(),
                );
            }
            return None;
        }
        let ctx = context_of(self.input);
        let id = SemanticIdBuilder::control_id(ctx, kind.tag(), self.offset(entry));
        let provenance =
            SemanticOrigin::from_analysis(vec![SourceOrigin::block(ctx, self.offset(entry))]);
        built.regions.push(StructuredRegion {
            region_id: id.clone(),
            kind,
            entry,
            blocks: Vec::new(),
            statements: Vec::new(),
            children: Vec::new(),
            parent,
            exits: Vec::new(),
            condition: None,
            loop_region: None,
            switch_region: None,
            label: None,
            provenance,
            status: RegionStatus::Valid,
            uncertainty: Vec::new(),
        });
        Some(id)
    }

    /// Borrow the mutable region record, if it is still published.
    fn region_mut<'r>(
        &self,
        built: &'r mut Built,
        id: &RegionId,
    ) -> Option<&'r mut StructuredRegion> {
        built
            .regions
            .iter_mut()
            .find(|region| &region.region_id == id)
    }

    /// Records the region-count ceiling once, keeping the aggregate honest
    /// (§18: reaching a limit may not be reported as a finished run).
    fn note_region_limit(&self, built: &mut Built) {
        if built.stop.is_some() {
            return;
        }
        built.stop = Some("region count budget exhausted".to_string());
        built.degrade(ControlFlowRecoveryStatus::Partial);
        built.finding(
            FindingSeverity::Warning,
            codes::RCV_CTRL_011,
            "the region-count budget was reached; some control structures are left unpublished"
                .to_string(),
        );
    }

    /// Applies a per-region degradation to both the region and the stage.
    fn degrade_region(&self, built: &mut Built, id: &RegionId, status: RegionStatus) {
        if let Some(region) = self.region_mut(built, id) {
            region.status = match (region.status, status) {
                (RegionStatus::Valid, other) => other,
                (current, _) => current,
            };
        }
        match status {
            RegionStatus::Valid | RegionStatus::Partial => {
                built.degrade(ControlFlowRecoveryStatus::Partial)
            }
            RegionStatus::Irreducible | RegionStatus::Unstructured | RegionStatus::Unsupported => {
                built.degrade(ControlFlowRecoveryStatus::Partial);
            }
            RegionStatus::Invalid => built.degrade(ControlFlowRecoveryStatus::Failed),
        }
    }

    // ---------------------------------------------------------------------
    // The structural walk (§5.3 S1-S8, ADR-039 region-based)
    // ---------------------------------------------------------------------

    /// Runs the whole structurization for one method (§5.1).
    fn build(&self, budget: &mut RecoveryBudget) -> Built {
        let mut built = Built::default();
        let entry = self.ir.cfg.entry();
        let exit = self.ir.cfg.exit();
        let mut stops = BTreeSet::new();
        stops.insert(exit);
        built.root = self.structure_region(&mut built, budget, entry, &stops, 0, None);
        self.attribute_and_resolve(&mut built, exit);
        built
    }

    /// Structures one region: a linear sequence whose blocks are claimed
    /// here, delegating every branch, switch and loop to its own region
    /// builder (§7.1, §13.2). Returns `None` for an empty region.
    fn structure_region(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        entry: BasicBlockId,
        stops: &BTreeSet<BasicBlockId>,
        depth: usize,
        parent: Option<RegionId>,
    ) -> Option<RegionId> {
        if stops.contains(&entry) || self.assigned(built, entry) {
            return None;
        }
        // A region rooted at a loop header is that loop, not a sequence
        // that contains it (§11.1).
        if self.loop_at(entry).is_some() {
            return self
                .make_loop(built, budget, entry, stops, depth, parent)
                .map(|looped| looped.region);
        }
        let rid = self.new_region(built, budget, RegionKind::Sequence, entry, parent.clone())?;
        let mut items: Vec<SequenceItem> = Vec::new();
        let mut owned: Vec<BasicBlockId> = Vec::new();
        let mut cur = entry;
        loop {
            if stops.contains(&cur) || self.cancellation.is_cancelled() {
                if self.cancellation.is_cancelled() {
                    built.cancelled = true;
                }
                break;
            }
            if self.assigned(built, cur) {
                // Reached a block an enclosing structure already owns: a
                // back edge or an early exit. The post pass attributes it.
                break;
            }
            if depth >= self.options.effective_region_depth(self.limits) {
                if built.stop.is_none() {
                    built.stop = Some("region depth budget exhausted".to_string());
                    built.degrade(ControlFlowRecoveryStatus::Partial);
                    built.finding(
                        FindingSeverity::Warning,
                        codes::RCV_CTRL_010,
                        format!(
                            "control-flow nesting exceeded the depth budget at @{}; deeper structures are left unpublished",
                            self.offset(cur)
                        ),
                    );
                }
                break;
            }
            if self.loop_at(cur).is_some() {
                // `cur` heads a loop: it is a nested structure, not an
                // ordinary sequence step (§11.1). The loop region claims
                // the header and its body; the walk resumes at the loop's
                // join.
                let Some(looped) =
                    self.make_loop(built, budget, cur, stops, depth, Some(rid.clone()))
                else {
                    break;
                };
                items.push(SequenceItem::Child(looped.region));
                match looped.cont {
                    Some(next) if !stops.contains(&next) && !self.assigned(built, next) => {
                        cur = next
                    }
                    _ => break,
                }
                continue;
            }
            built.region_of_block.insert(cur, rid.clone());
            owned.push(cur);
            items.push(SequenceItem::Block(cur));
            let term = match self.term(cur) {
                Some(term) => term,
                None => break,
            };
            match term {
                IrTerminator::Return { .. } | IrTerminator::Throw { .. } => {
                    break;
                }
                IrTerminator::Unlifted => {
                    // A block with no explicit terminator falls through to
                    // its single normal successor (§7.1). Only a block that
                    // is genuinely un-liftable (no successor to follow) is
                    // left unsupported.
                    let successors = self.succs(cur);
                    match successors.first() {
                        Some(&next) if successors.len() == 1 => {
                            if next == cur || stops.contains(&next) || self.assigned(built, next) {
                                break;
                            }
                            cur = next;
                        }
                        _ => {
                            self.degrade_region(built, &rid, RegionStatus::Unsupported);
                            break;
                        }
                    }
                }
                IrTerminator::Branch {
                    target,
                    fall_through,
                    ..
                } => {
                    let join = self.branch_join(built, cur, target, fall_through, stops);
                    let arm = self.make_conditional(built, budget, cur, join, &rid, depth);
                    if let Some(child) = arm {
                        items.push(SequenceItem::Child(child));
                    }
                    if join == cur || self.assigned(built, join) || stops.contains(&join) {
                        break;
                    }
                    cur = join;
                }
                IrTerminator::Switch { .. } => {
                    let default = match self.term(cur) {
                        Some(IrTerminator::Switch { default, .. }) => default,
                        _ => cur,
                    };
                    let join = self.ipdom(cur).unwrap_or(default);
                    let child = self.make_switch(built, budget, cur, join, &rid, depth);
                    if let Some(child) = child {
                        items.push(SequenceItem::Child(child));
                    }
                    if join == cur || self.assigned(built, join) || stops.contains(&join) {
                        break;
                    }
                    cur = join;
                }
                IrTerminator::Jump { target } => {
                    if target == cur || stops.contains(&target) || self.assigned(built, target) {
                        break;
                    }
                    cur = target;
                }
            }
        }
        // Expand the program order into the region's statement and child
        // lists (§15.1, §15.4).
        let mut statements: Vec<JavaStatementId> = Vec::new();
        let mut children: Vec<RegionId> = Vec::new();
        for item in items {
            match item {
                SequenceItem::Block(b) => {
                    if let Some(list) = self.block_statements.get(&b) {
                        statements.extend(list.iter().cloned());
                    }
                }
                SequenceItem::Child(child) => children.push(child),
            }
        }
        if let Some(region) = self.region_mut(built, &rid) {
            region.blocks = owned;
            region.statements = statements;
            region.children = children;
            if region.blocks.is_empty() && region.children.is_empty() {
                region.status = RegionStatus::Partial;
            }
        }
        Some(rid)
    }

    /// The block a branch rejoins: its immediate post-dominator, the edge both
    /// arms reach when post-dominance only runs to the end of the method,
    /// falling back to the enclosing stop when the paths never reconverge
    /// (§8.3, §8.4).
    fn branch_join(
        &self,
        built: &Built,
        cur: BasicBlockId,
        target: BasicBlockId,
        fall_through: BasicBlockId,
        stops: &BTreeSet<BasicBlockId>,
    ) -> BasicBlockId {
        let exit = self.ir.cfg.exit();
        // The end of the method is not a place the two arms meet; it only
        // says one of them leaves. Asking the post-dominator alone there
        // makes the edge the branch fell through to the `else` arm, and where
        // the other arm reaches that same block as well - an arm that returns
        // on some paths only - the block ends up inside the arm it was
        // supposed to follow, so the path into it has nothing to run.
        if let Some(join) = self.ipdom(cur).filter(|join| *join != exit) {
            return join;
        }
        // No reconvergence: the region ends at the enclosing stop, so each
        // arm runs to the stop of the parent (§8.3 rule 3). An arm that can
        // only leave the method is not such a place either: it is the side the
        // branch takes, and making it the join buries it (§12.1 reads it as a
        // transfer, which is right for `break` and wrong for `return`).
        if stops.contains(&target) && !self.leaves_method(target) {
            return target;
        }
        if stops.contains(&fall_through) && !self.leaves_method(fall_through) {
            return fall_through;
        }
        // Neither edge is the stop and the arms part ways for good as far as
        // post-dominance goes. Still, an arm that runs into the edge the
        // branch jumped to means that edge is shared, not an alternative: the
        // structure is `if (guard) { arm }` and the shared block follows it in
        // the parent sequence (§8.4). The javac spelling of
        // `if (a) { if (b) return true; } return x;` is exactly this, and an
        // `else` there is source that never runs `x` after the arm.
        //
        // Only that direction is asked, because it is the only one the guard
        // can be spelled for: the condition a branch carries reads the
        // fall-through edge (§8.6), so a body reached by the jump would be
        // printed with the opposite test.
        //
        // A chain head is left alone entirely. The condition a `&&`/`||` chain
        // carries selects whichever edge the chain walk found first, and that
        // is not the same reading as the head's own branch (§9.1): moving the
        // join under a `||` head hands the body to a condition that describes
        // the path it skips, which is source that runs the opposite branch.
        let stop = stops.iter().next().copied().unwrap_or(cur);
        if self
            .chains
            .get(&cur)
            .is_some_and(|members| !members.is_empty())
        {
            return stop;
        }
        if self.arm_flows_into(built, cur, fall_through, target, stops) {
            return target;
        }
        stop
    }

    /// Whether a block's terminator can only leave the method (§8.3). Nothing
    /// runs after it, so it cannot be where two arms meet again.
    fn leaves_method(&self, block: BasicBlockId) -> bool {
        matches!(
            self.term(block),
            Some(IrTerminator::Return { .. }) | Some(IrTerminator::Throw { .. })
        )
    }

    /// Whether ordinary control leads from `from` to `to` without leaving the
    /// branch's own scope (§8.4, read with §6.4 rule 3).
    ///
    /// The walk stays narrow on purpose. It crosses only blocks the branch
    /// dominates that no region has claimed, never passes a loop header or an
    /// enclosing stop, follows normal successors alone (an exception edge does
    /// not reconverge a condition), and gives up past `REJOIN_SCAN_LIMIT`
    /// blocks. Where any of that is unclear the answer is `false`, which leaves
    /// the branch to the stop fallback it has always used.
    fn arm_flows_into(
        &self,
        built: &Built,
        cur: BasicBlockId,
        from: BasicBlockId,
        to: BasicBlockId,
        stops: &BTreeSet<BasicBlockId>,
    ) -> bool {
        if from == to || to == cur {
            return false;
        }
        if !self.dominates(cur, to) || self.loop_at(to).is_some() || stops.contains(&to) {
            return false;
        }
        let mut seen: BTreeSet<BasicBlockId> = BTreeSet::new();
        let mut stack = vec![from];
        while let Some(id) = stack.pop() {
            if id == to {
                return true;
            }
            if !seen.insert(id) || seen.len() > REJOIN_SCAN_LIMIT {
                return false;
            }
            if id != from && (stops.contains(&id) || self.assigned(built, id)) {
                continue;
            }
            if !self.dominates(cur, id) || (id != from && self.loop_at(id).is_some()) {
                continue;
            }
            stack.extend(
                self.succs(id)
                    .into_iter()
                    .filter(|next| *next != id && *next != cur),
            );
        }
        false
    }

    /// Structures an `if` / `if-else` (§8.4). The branch block stays owned
    /// by the parent sequence; the arms become child regions bounded by the
    /// join.
    fn make_conditional(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        cur: BasicBlockId,
        join: BasicBlockId,
        parent: &RegionId,
        depth: usize,
    ) -> Option<RegionId> {
        let (target, fall_through) = match self.term(cur) {
            Some(IrTerminator::Branch {
                target,
                fall_through,
                ..
            }) => (target, fall_through),
            _ => return None,
        };
        // The join must not be the region's own stop unless it is genuinely
        // where both arms reconverge; if it equals `cur` nothing is safe.
        if join == cur {
            return None;
        }
        // §9.1: when the head carries a joined `&&`/`||` condition, the
        // intermediate test blocks are not structures of their own - their
        // guards live inside the head's condition node - so the arms are the
        // places those tests lead: the body and the skip target, in the order
        // the head's own edges list them.
        let members = self.chains.get(&cur).cloned().unwrap_or_default();
        let mut arm_entries = vec![target, fall_through];
        if !members.is_empty() {
            arm_entries = Vec::new();
            for member in std::iter::once(&cur).chain(members.iter()) {
                let (member_target, member_fall) = match self.term(*member) {
                    Some(IrTerminator::Branch {
                        target,
                        fall_through,
                        ..
                    }) => (target, fall_through),
                    _ => continue,
                };
                for edge in [member_target, member_fall] {
                    if members.contains(&edge) || arm_entries.contains(&edge) {
                        continue;
                    }
                    arm_entries.push(edge);
                }
            }
            for member in &members {
                built.region_of_block.insert(*member, parent.clone());
            }
        }
        let then_present = arm_entries.first().is_some_and(|arm| *arm != join);
        let else_present = arm_entries.get(1).is_some_and(|arm| *arm != join);
        let kind = if then_present && else_present {
            RegionKind::IfElse
        } else {
            RegionKind::Conditional
        };
        // §8.6 消费侧：expression 阶段按 fall-through 读法 mint 守卫节点
        // (§8.3)，而本函数的臂序把 branch target 排在首位。单臂落在 target
        // 侧（then 跑、fall 就是 join）时，渲染必须把节点读法取反；臂落在
        // fall 侧或双臂时，节点读法原样成立。循环形状仍只记录不消费（§11）。
        let negated = then_present && !else_present;
        let cid = self.new_region(built, budget, kind, cur, Some(parent.clone()))?;
        let mut arm_stops = BTreeSet::new();
        arm_stops.insert(join);
        // Each arm is structured against the join; an arm that already is
        // the join contributes nothing (§8.4).
        let mut children: Vec<RegionId> = Vec::new();
        for &arm_entry in &arm_entries {
            if let Some(arm) = self.structure_region(
                built,
                budget,
                arm_entry,
                &arm_stops,
                depth + 1,
                Some(cid.clone()),
            ) {
                children.push(arm);
            }
        }
        let condition = match self.conditions.get(&cur) {
            Some(nodes) => ControlCondition::Simple {
                block: cur,
                nodes: nodes.clone(),
                negated,
            },
            None => ControlCondition::Unknown {
                block: cur,
                reason: "no condition expression was claimed for this branch (§9, §15.4)"
                    .to_string(),
            },
        };
        if let Some(region) = self.region_mut(built, &cid) {
            region.children = children;
            region.condition = Some(condition);
        }
        Some(cid)
    }

    /// Structures a `switch` (§10.3-§10.6). The switch block stays owned by
    /// the parent sequence; each case group becomes a child region bounded
    /// by the switch join. Fall-through and shared groups are recorded as
    /// references, never copied (§10.5, ADR-044).
    fn make_switch(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        cur: BasicBlockId,
        join: BasicBlockId,
        parent: &RegionId,
        depth: usize,
    ) -> Option<RegionId> {
        // §10.2: the selector is an expression the statement stage claimed;
        // without it the switch cannot be spelled, so this is left as an
        // un-reconstructed grouping rather than a guessed one.
        let selector = self.selectors.get(&cur).cloned()?;
        let (default_block, case_targets) = match self.term(cur)? {
            IrTerminator::Switch { default, cases, .. } => (default, cases),
            _ => return None,
        };
        // The keys ride on the switch instruction itself, which ends the
        // block; the block's start offset is wherever its first instruction
        // sits, and a block that only loads the selector starts earlier still.
        let switch_offset = self
            .ir
            .blocks
            .iter()
            .find(|block| block.id == cur)
            .and_then(|block| block.terminator_source.as_ref())
            .map_or_else(|| self.offset(cur), |source| source.bytecode_offset);
        let keys: Vec<i32> = self
            .input
            .instruction_at(switch_offset)
            .map(|fact| fact.switch_keys.clone())
            .unwrap_or_default();
        let sid = self.new_region(built, budget, RegionKind::Switch, cur, Some(parent.clone()))?;
        let mut arm_stops = BTreeSet::new();
        arm_stops.insert(join);
        // Distinct case targets in jump-table order, each carrying the
        // labels that reach it (§10.4).
        let mut order: Vec<BasicBlockId> = Vec::new();
        let mut labels: BTreeMap<BasicBlockId, Vec<SwitchLabel>> = BTreeMap::new();
        for (index, target) in case_targets.iter().enumerate() {
            let Some(target) = target else {
                // A case whose target the decode could not resolve is
                // recorded as Unknown by index, never dropped (§16.3 rule 7).
                continue;
            };
            let label = match keys.get(index) {
                Some(key) => SwitchLabel::Case { key: *key },
                None => SwitchLabel::Unknown {
                    index: index as u32,
                },
            };
            labels.entry(*target).or_default().push(label);
            if !order.contains(target) {
                order.push(*target);
            }
        }
        let mut children: Vec<RegionId> = Vec::new();
        let mut cases: Vec<SwitchCaseRegion> = Vec::new();
        for target in &order {
            let body = self.structure_region(
                built,
                budget,
                *target,
                &arm_stops,
                depth + 1,
                Some(sid.clone()),
            );
            cases.push(SwitchCaseRegion {
                labels: labels.remove(target).unwrap_or_default(),
                entry: *target,
                statements: self
                    .block_statements
                    .get(target)
                    .cloned()
                    .unwrap_or_default(),
                next_case: None,
                terminates: true,
                status: if body.is_some() {
                    RegionStatus::Valid
                } else {
                    RegionStatus::Partial
                },
            });
            if let Some(body) = body {
                children.push(body);
            }
        }
        // The default group is a case in its own right (§10.4). When it is
        // the join the switch has an empty default and none is published.
        let mut default_region = None;
        if default_block != join && !order.contains(&default_block) {
            let body = self.structure_region(
                built,
                budget,
                default_block,
                &arm_stops,
                depth + 1,
                Some(sid.clone()),
            );
            if let Some(body) = body {
                children.push(body);
                default_region = Some(Box::new(SwitchCaseRegion {
                    labels: vec![SwitchLabel::Default],
                    entry: default_block,
                    statements: self
                        .block_statements
                        .get(&default_block)
                        .cloned()
                        .unwrap_or_default(),
                    next_case: None,
                    terminates: true,
                    status: RegionStatus::Valid,
                }));
            }
        }
        // §10.6: every arm that leaves by a plain jump to the exit ends in
        // `break;`, except the arm laid out last, which falls off the switch
        // exactly where javac placed the exit block.
        self.record_switch_breaks(built, join, &sid);
        let region = self.region_mut(built, &sid)?;
        region.children = children;
        // The selector is the switch's condition as far as the statement tree
        // is concerned: the orchestration publishes a structure's condition
        // as the statement's first expression, which is where the AST reads
        // `switch (...)` from.
        region.condition = Some(ControlCondition::Simple {
            block: cur,
            nodes: vec![selector.clone()],
            negated: false,
        });
        region.switch_region = Some(SwitchRegion {
            selector,
            cases,
            default_region,
            exit: if join == cur { None } else { Some(join) },
            source_terminator: cur,
            string_switch: false,
            enum_switch: false,
            is_expression: false,
            pattern_reason: Some(
                "V1 recovers the plain integer switch; String/enum/switch-expression recognition is disabled (§10.7, §10.8, §10.9)"
                    .to_string(),
            ),
        });
        Some(sid)
    }

    /// Emits the `break;` each switch arm ends with (§10.6).
    ///
    /// javac spells an arm's `break` as a `goto` to the switch's exit block. An
    /// arm whose last block is followed *in address order* by that exit block
    /// needs no jump at all - that is where javac falls off the switch, and the
    /// source may or may not have written a `break` there - so only a jump with
    /// somewhere else in between is one the source certainly wrote.
    fn record_switch_breaks(&self, built: &mut Built, exit: BasicBlockId, owner: &RegionId) {
        let ctx = context_of(self.input);
        let mut sources: Vec<(BasicBlockId, RegionId)> = Vec::new();
        for (block, region_id) in &built.region_of_block {
            // Only blocks inside this switch's own arms, never a nested
            // switch's or the enclosing region's.
            let mut cursor = Some(region_id.clone());
            let mut inside = false;
            while let Some(current) = cursor.take() {
                if current == *owner {
                    inside = true;
                    break;
                }
                cursor = built
                    .regions
                    .iter()
                    .find(|region| region.region_id == current)
                    .and_then(|region| region.parent.clone());
            }
            if !inside
                || !matches!(self.term(*block), Some(IrTerminator::Jump { target }) if target == exit)
            {
                continue;
            }
            let offset = self.offset(*block);
            let next_in_address = self
                .ir
                .blocks
                .iter()
                .map(|block| block.id)
                .filter(|other| self.offset(*other) > offset)
                .min_by_key(|other| self.offset(*other));
            if next_in_address == Some(exit) {
                continue;
            }
            sources.push((*block, region_id.clone()));
        }
        sources.sort_by_key(|(block, _)| self.offset(*block));
        for (source, region_id) in sources {
            let bytecode_offset = self.offset(source);
            let index = built.structure_statements.len() as u32;
            let statement_id = SemanticIdBuilder::transfer_id(ctx, bytecode_offset, index);
            let mut statement = JavaStatementSemantic::new(
                statement_id.clone(),
                JavaStatementKind::Break,
                SemanticOrigin::from_analysis(vec![SourceOrigin::block(ctx, bytecode_offset)]),
                SemanticNodeStatus::Complete,
            );
            statement.control = Some(owner.clone());
            built.structure_statements.push(statement);
            built.transfers.push(TransferResolution {
                source,
                bytecode_offset,
                target: exit,
                resolution: TransferResolutionKind::Break,
                owner: Some(owner.clone()),
                label: None,
                statement: Some(statement_id.clone()),
                reason: format!(
                    "transfer bound to the switch whose exit is @{} (§10.6)",
                    self.offset(exit)
                ),
            });
            if let Some(region) = self.region_mut(built, &region_id) {
                region.statements.push(statement_id);
            }
        }
    }

    /// Structures one loop (§11.2-§11.6). The header belongs to the loop
    /// region; the body is structured inside it, bounded by the loop's
    /// exits and the header itself (the back-edge boundary). Loop facts are
    /// reused from M3, never re-derived (§11.1, ADR-041).
    fn make_loop(
        &self,
        built: &mut Built,
        budget: &mut RecoveryBudget,
        header: BasicBlockId,
        _stops: &BTreeSet<BasicBlockId>,
        depth: usize,
        parent: Option<RegionId>,
    ) -> Option<LoopResult> {
        let loop_info = self.loop_at(header)?.clone();
        let rid = self.new_region(built, budget, RegionKind::Loop, header, parent.clone())?;
        built.region_of_block.insert(header, rid.clone());
        let reducible = !self
            .input
            .loops
            .as_ref()
            .map(|forest| forest.irreducible_entries.contains(&header))
            .unwrap_or(false);
        let body_set: BTreeSet<BasicBlockId> = loop_info.blocks.iter().copied().collect();
        let exit_set: BTreeSet<BasicBlockId> = loop_info.exits.iter().copied().collect();
        // The block the parent sequence resumes at after the loop (§11.2). A
        // body that can also leave the method (a `return` inside the loop)
        // has no post-dominator inside the method - the virtual exit answers
        // there, and taking it as the continuation drops every block laid out
        // after the loop. The header's own exit edge is where the structured
        // loop ends, so that block is the fallback.
        let exit_block = self.ir.cfg.exit();
        let join = self
            .ipdom(header)
            .filter(|j| *j != header && *j != exit_block)
            .or_else(|| {
                self.succs(header)
                    .into_iter()
                    .find(|s| *s != header && *s != exit_block && !body_set.contains(s))
            });
        // Shape from the header's own decision (§11.3-§11.6).
        let successors = self.succs(header);
        let (shape, cond_block, negated) = match self.term(header) {
            Some(IrTerminator::Branch {
                target,
                fall_through,
                ..
            }) => {
                let taken_in = target != header && body_set.contains(&target);
                let fall_in = fall_through != header && body_set.contains(&fall_through);
                if taken_in && !fall_in {
                    (LoopShape::While, Some(header), false)
                } else if fall_in && !taken_in {
                    (LoopShape::While, Some(header), true)
                } else if !taken_in && !fall_in {
                    (LoopShape::While, Some(header), false)
                } else {
                    (LoopShape::DoWhile, loop_info.latches.last().copied(), false)
                }
            }
            Some(IrTerminator::Jump { .. }) => {
                (LoopShape::DoWhile, loop_info.latches.last().copied(), false)
            }
            _ => (LoopShape::Indeterminate, None, false),
        };
        // For requires an init in the preheader and a verified update order
        // in the latch (§11.5, ADR-045). Without variable recovery (JRX-M4-007)
        // that order cannot be checked here, so a `while`-shaped loop stays
        // `while` and the reason is recorded (§11.6).
        let reason = if matches!(shape, LoopShape::While)
            && loop_info.preheader.is_some()
            && !loop_info.latches.is_empty()
        {
            Some(
                "for-vs-while not decided: the update order needs variable recovery (JRX-M4-007) (§11.5, §11.6)"
                    .to_string(),
            )
        } else {
            None
        };
        let mut arm_stops: BTreeSet<BasicBlockId> = exit_set.clone();
        arm_stops.insert(header);
        let mut children: Vec<RegionId> = Vec::new();
        let body_entries: Vec<BasicBlockId> = successors
            .iter()
            .copied()
            .filter(|s| *s != header && body_set.contains(s))
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        if reducible || self.options.irreducible_policy.structures_in_v1() {
            for entry in &body_entries {
                if !seen.insert(*entry) {
                    continue;
                }
                if let Some(body) = self.structure_region(
                    built,
                    budget,
                    *entry,
                    &arm_stops,
                    depth + 1,
                    Some(rid.clone()),
                ) {
                    children.push(body);
                }
            }
        }
        if !reducible {
            match self.options.irreducible_policy {
                IrreducibleRecoveryPolicy::PreserveUnsupported => {
                    built.finding(
                        FindingSeverity::Warning,
                        codes::RCV_CTRL_003,
                        format!(
                            "the loop at @{} is irreducible and was left unsupported (§14.2, §14.3)",
                            self.offset(header)
                        ),
                    );
                }
                _ => {
                    built.finding(
                        FindingSeverity::Warning,
                        codes::RCV_CTRL_002,
                        format!(
                            "the loop at @{} is irreducible; it was structured with labels where the CFG proves the transfer (§14.2)",
                            self.offset(header)
                        ),
                    );
                }
            }
        }
        // Boundary exits (§6.3, §11.2): every edge leaving the body, with
        // the header's own exit kept as the natural fall-through out.
        let mut exits: Vec<RegionExit> = Vec::new();
        for src in &loop_info.blocks {
            for dst in self.succs(*src) {
                if body_set.contains(&dst) {
                    continue;
                }
                exits.push(RegionExit {
                    source: *src,
                    target: Some(dst),
                    edge_id: self.edge_between(*src, dst).first().copied(),
                    exit_kind: if *src == header {
                        RegionExitKind::FallThrough
                    } else {
                        RegionExitKind::BreakCandidate
                    },
                });
            }
        }
        let condition = match cond_block {
            Some(block) => match self.conditions.get(&block) {
                Some(nodes) => Some(ControlCondition::Simple {
                    block,
                    nodes: nodes.clone(),
                    negated,
                }),
                None => Some(ControlCondition::Unknown {
                    block,
                    reason: "the loop test has no claimed condition expression (§11.3)".to_string(),
                }),
            },
            None => None,
        };
        let parent_loop = self.enclosing_loop_id(built, &rid);
        if let Some(region) = self.region_mut(built, &rid) {
            region.children = children;
            region.exits = exits;
            region.condition = condition;
            region.status = if reducible {
                region.status
            } else {
                RegionStatus::Irreducible
            };
            region.loop_region = Some(LoopRegion {
                loop_id: loop_info.loop_id,
                header,
                body: loop_info.blocks.clone(),
                latches: loop_info.latches.clone(),
                exits: region.exits.clone(),
                parent_loop,
                children: Vec::new(),
                reducible,
                shape,
                init_statements: Vec::new(),
                condition: region.condition.clone(),
                update_statements: Vec::new(),
                status: if reducible {
                    RegionStatus::Valid
                } else {
                    RegionStatus::Irreducible
                },
                reason,
            });
        }
        built.loops.insert(loop_info.loop_id, rid.clone());
        Some(LoopResult {
            region: rid,
            cont: join,
        })
    }

    // ---------------------------------------------------------------------
    // Edge attribution and control-transfer resolution (§12.3, §16.2)
    // ---------------------------------------------------------------------

    /// The CFG edge ids between two blocks, in edge order.
    fn edge_between(&self, src: BasicBlockId, dst: BasicBlockId) -> Vec<EdgeId> {
        self.edge_ids.get(&(src, dst)).cloned().unwrap_or_default()
    }

    /// Immutable region lookup by identity.
    fn region_ref<'r>(&self, built: &'r Built, id: &RegionId) -> Option<&'r StructuredRegion> {
        built.regions.iter().find(|region| &region.region_id == id)
    }

    /// The enclosing loop id of a region, climbing its parent chain (§13.1).
    fn enclosing_loop_id(&self, built: &Built, rid: &RegionId) -> Option<u32> {
        let mut cur = self
            .region_ref(built, rid)
            .and_then(|region| region.parent.clone());
        while let Some(id) = cur {
            let Some(region) = self.region_ref(built, &id) else {
                break;
            };
            if let Some(looped) = &region.loop_region {
                return Some(looped.loop_id);
            }
            cur = region.parent.clone();
        }
        None
    }

    /// Every region in the subtree rooted at `rid`, inclusive.
    fn subtree_regions(&self, built: &Built, rid: &RegionId) -> BTreeSet<RegionId> {
        let mut out = BTreeSet::new();
        let mut stack = vec![rid.clone()];
        while let Some(id) = stack.pop() {
            if !out.insert(id.clone()) {
                continue;
            }
            if let Some(region) = self.region_ref(built, &id) {
                for child in &region.children {
                    stack.push(child.clone());
                }
            }
        }
        out
    }

    /// Every block owned directly by a region in the set.
    fn blocks_in(&self, built: &Built, set: &BTreeSet<RegionId>) -> BTreeSet<BasicBlockId> {
        built
            .region_of_block
            .iter()
            .filter(|(_, region)| set.contains(*region))
            .map(|(block, _)| *block)
            .collect()
    }

    /// The innermost enclosing loop region of a block, if any.
    fn innermost_loop_of(&self, built: &Built, block: BasicBlockId) -> Option<RegionId> {
        let mut cur = built.region_of_block.get(&block).cloned()?;
        loop {
            let region = self.region_ref(built, &cur)?;
            if region.loop_region.is_some() {
                return Some(cur);
            }
            cur = region.parent.clone()?;
        }
    }

    /// The `switch` whose terminator is this block, if any (§10.3).
    fn switch_by_terminator<'r>(
        &self,
        built: &'r Built,
        block: BasicBlockId,
    ) -> Option<&'r SwitchRegion> {
        built
            .regions
            .iter()
            .find_map(|region| region.switch_region.as_ref())
            .filter(|sw| sw.source_terminator == block)
            .or_else(|| {
                built.regions.iter().find_map(|region| {
                    region
                        .switch_region
                        .as_ref()
                        .filter(|sw| sw.source_terminator == block)
                })
            })
    }

    /// A first-pass classification of one normal edge (§16.2). Breaks and
    /// continues are refined by [`Self::resolve_transfers`].
    fn classify_edge(
        &self,
        built: &Built,
        src: BasicBlockId,
        dst: BasicBlockId,
        exit: BasicBlockId,
    ) -> EdgeClass {
        if dst == exit {
            return match self.term(src) {
                Some(IrTerminator::Throw { .. }) => EdgeClass::Throw,
                _ => EdgeClass::Return,
            };
        }
        if self.switch_by_terminator(built, src).is_some() {
            let is_default = match self.term(src) {
                Some(IrTerminator::Switch { default, .. }) => default == dst,
                _ => false,
            };
            return if is_default {
                EdgeClass::SwitchDefault
            } else {
                EdgeClass::SwitchCase
            };
        }
        if self.loop_at(dst).is_some() && self.dominates(dst, src) {
            return EdgeClass::LoopBack;
        }
        if matches!(self.term(src), Some(IrTerminator::Branch { .. })) {
            return EdgeClass::Branch;
        }
        EdgeClass::RegionInternal
    }

    /// Attributes every normal edge and resolves the control transfers
    /// (§12.3, §16.2). The pass is deliberately conservative: it never
    /// invents a structure, so a transfer it cannot bind to an enclosing
    /// loop is left recorded as external and degrades the stage.
    fn attribute_and_resolve(&self, built: &mut Built, exit: BasicBlockId) {
        let mut classes: EdgeClasses = BTreeMap::new();
        let assigned_srcs: Vec<BasicBlockId> = built.region_of_block.keys().copied().collect();
        for src in assigned_srcs {
            let owner = built.region_of_block.get(&src).cloned();
            for dst in self.succs(src) {
                if !self.edge_ids.contains_key(&(src, dst)) {
                    continue;
                }
                let class = self.classify_edge(built, src, dst, exit);
                classes.insert((src, dst), (Some(class), owner.clone()));
            }
        }
        self.resolve_transfers(built, &mut classes);
        for ((src, dst), (class, owner)) in classes {
            for edge in self.edge_between(src, dst) {
                built.edges.push(EdgeAttribution {
                    edge,
                    source: src,
                    target: dst,
                    class,
                    owner: owner.clone(),
                });
            }
        }
        if built.edges.iter().any(|edge| edge.class.is_none()) {
            built.degrade(ControlFlowRecoveryStatus::Partial);
            built.finding(
                FindingSeverity::Warning,
                codes::RCV_CTRL_009,
                "some CFG edges could not be attributed to a control structure (§16.2)".to_string(),
            );
        }
    }

    /// Refines back edges into continues and premature exits into breaks
    /// (§12.1, §12.2, ADR-047). Plain forms bind to the innermost enclosing
    /// loop; anything reaching an outer structure needs a label (§12.4).
    fn resolve_transfers(&self, built: &mut Built, classes: &mut EdgeClasses) {
        let loop_regions: Vec<(RegionId, LoopRegion)> = built
            .regions
            .iter()
            .filter_map(|region| {
                region
                    .loop_region
                    .clone()
                    .map(|lr| (region.region_id.clone(), lr))
            })
            .collect();
        for (lrid, lr) in loop_regions {
            if !lr.reducible {
                continue;
            }
            let lset = self.subtree_regions(built, &lrid);
            let lblocks = self.blocks_in(built, &lset);
            let header = lr.header;
            let latches: BTreeSet<BasicBlockId> = lr.latches.iter().copied().collect();
            let join = self.ipdom(header).filter(|j| *j != header);
            for src in &lblocks {
                for dst in self.succs(*src) {
                    if lblocks.contains(&dst) {
                        continue;
                    }
                    if dst == header {
                        // Back edge into the header.
                        if !latches.contains(src) {
                            // A jump to the header that is not the latch is
                            // an explicit `continue` (§12.2).
                            self.record_transfer(
                                built,
                                classes,
                                *src,
                                dst,
                                TransferResolutionKind::Continue,
                                EdgeClass::Continue,
                                &lrid,
                                header,
                            );
                        }
                        continue;
                    }
                    // The edge leaves this loop's subtree.
                    let natural = *src == header
                        || latches.contains(src)
                        // A block that returns or throws has already left the
                        // method; the statement carries that, and minting a
                        // transfer beside it adds a jump the source never had
                        // (§12.1, §12.3).
                        || self.leaves_method(*src);
                    if natural {
                        if let Some(entry) = classes.get_mut(&(*src, dst)) {
                            entry.0 = Some(EdgeClass::LoopExit);
                        }
                        continue;
                    }
                    // A premature exit is a `break`. It binds to the
                    // innermost enclosing loop of the source; if that is not
                    // this loop, a label is required (§12.4, §14.3).
                    let inner = self.innermost_loop_of(built, *src);
                    let direct = inner.as_ref() == Some(&lrid);
                    let kind = if direct {
                        TransferResolutionKind::Break
                    } else {
                        TransferResolutionKind::LabelledBreak
                    };
                    self.record_transfer(
                        built,
                        classes,
                        *src,
                        dst,
                        kind,
                        EdgeClass::Break,
                        &lrid,
                        header,
                    );
                    let _ = join;
                }
            }
        }
    }

    /// Emits one transfer statement, records its resolution and attributes
    /// the edge that produced it (§12.3 step 8, ADR-049).
    #[allow(clippy::too_many_arguments)]
    fn record_transfer(
        &self,
        built: &mut Built,
        classes: &mut EdgeClasses,
        src: BasicBlockId,
        dst: BasicBlockId,
        kind: TransferResolutionKind,
        edge_class: EdgeClass,
        owner: &RegionId,
        target_header: BasicBlockId,
    ) {
        let ctx = context_of(self.input);
        let source_offset = self.offset(src);
        let index = built.structure_statements.len() as u32;
        let statement_id = SemanticIdBuilder::transfer_id(ctx, source_offset, index);
        let needs_label = matches!(
            kind,
            TransferResolutionKind::LabelledBreak | TransferResolutionKind::LabelledContinue
        );
        let label = if needs_label && self.options.irreducible_policy.allows_labels() {
            built.labels += 1;
            Some(format!("outer{}", built.labels))
        } else {
            None
        };
        let statement_kind = match kind {
            TransferResolutionKind::Break | TransferResolutionKind::LabelledBreak => {
                JavaStatementKind::Break
            }
            TransferResolutionKind::Continue | TransferResolutionKind::LabelledContinue => {
                JavaStatementKind::Continue
            }
            _ => JavaStatementKind::Labeled,
        };
        let origin = SemanticOrigin::from_analysis(vec![SourceOrigin::block(ctx, source_offset)]);
        let status = if label.is_some() {
            SemanticNodeStatus::Approximate
        } else {
            SemanticNodeStatus::Complete
        };
        let mut statement =
            JavaStatementSemantic::new(statement_id.clone(), statement_kind, origin, status);
        statement.control = Some(owner.clone());
        built.structure_statements.push(statement);
        built.transfers.push(TransferResolution {
            source: src,
            bytecode_offset: source_offset,
            target: dst,
            resolution: kind,
            owner: Some(owner.clone()),
            label: label.clone(),
            statement: Some(statement_id.clone()),
            reason: if needs_label {
                format!(
                    "transfer bound to the loop headed at @{}; a label was required (§12.4)",
                    self.offset(target_header)
                )
            } else {
                format!(
                    "transfer bound to the innermost enclosing loop headed at @{} (§12.1, §12.2)",
                    self.offset(target_header)
                )
            },
        });
        if let Some(region) = self.region_mut(built, owner) {
            region.statements.push(statement_id.clone());
        }
        if needs_label {
            if let Some(region) = self.region_mut(built, owner) {
                region.label = region.label.clone().or_else(|| label.clone());
            }
            built.finding(
                FindingSeverity::Info,
                codes::RCV_CTRL_006,
                format!(
                    "a control transfer required a label on the loop at @{} (§12.4)",
                    self.offset(target_header)
                ),
            );
            built.degrade(ControlFlowRecoveryStatus::Approximate);
        }
        if let Some(entry) = classes.get_mut(&(src, dst)) {
            entry.0 = Some(edge_class);
        }
    }
}

/// Identity context of this method.
fn context_of(input: &MethodSemanticInput) -> &str {
    &input.method_context
}

/// The result of building one loop region: its identity plus the block the
/// enclosing sequence resumes at (§11.2).
struct LoopResult {
    region: RegionId,
    cont: Option<BasicBlockId>,
}

// ---------------------------------------------------------------------------
// Structure validator (§16)
// ---------------------------------------------------------------------------

/// A validation finding category (§16.1 dimensions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlFlowValidationCode {
    /// Region identities collide or are malformed.
    RegionIdentity,
    /// The region tree is not a single well-formed tree.
    RegionTree,
    /// A reachable block is owned twice or by a non-dominator.
    BlockOwnership,
    /// A normal CFG edge has no attribution (§16.2).
    EdgeCoverage,
    /// A break/continue is not bound to an enclosing structure (§16.1).
    TransferBinding,
    /// An irreducible region was presented as a proven structure (§14.3).
    IrreducibleFabrication,
    /// A region claims a handler block, breaking an exception boundary.
    ExceptionBoundary,
    /// A referenced statement does not exist.
    StatementReference,
    /// A referenced expression does not exist.
    ExpressionReference,
}

impl ControlFlowValidationCode {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::RegionIdentity => "region-identity",
            Self::RegionTree => "region-tree",
            Self::BlockOwnership => "block-ownership",
            Self::EdgeCoverage => "edge-coverage",
            Self::TransferBinding => "transfer-binding",
            Self::IrreducibleFabrication => "irreducible-fabrication",
            Self::ExceptionBoundary => "exception-boundary",
            Self::StatementReference => "statement-reference",
            Self::ExpressionReference => "expression-reference",
        }
    }

    /// The diagnostic code the finding surfaces under.
    pub fn diagnostic_code(self) -> &'static str {
        match self {
            Self::RegionIdentity
            | Self::RegionTree
            | Self::BlockOwnership
            | Self::ExceptionBoundary => codes::RCV_CTRL_001,
            Self::EdgeCoverage => codes::RCV_CTRL_009,
            Self::TransferBinding => codes::RCV_CTRL_007,
            Self::IrreducibleFabrication => codes::RCV_CTRL_003,
            Self::StatementReference | Self::ExpressionReference => codes::RCV_CTRL_001,
        }
    }
}

/// One validator finding (§16.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlFlowValidationIssue {
    /// Finding category.
    pub category: ControlFlowValidationCode,
    /// Human-readable detail.
    pub message: String,
}

/// The aggregate validation report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ControlFlowValidation {
    /// Integrity violations that fail the stage.
    pub errors: Vec<ControlFlowValidationIssue>,
    /// Non-fatal observations.
    pub warnings: Vec<ControlFlowValidationIssue>,
}

/// Verifies the structural and semantic constraints of §16.
pub(crate) struct ControlFlowValidator<'a> {
    built: &'a Built,
    input: &'a MethodSemanticInput,
    statements: &'a StatementRecoveryResult,
    graph: &'a ExpressionGraph,
}

impl<'a> ControlFlowValidator<'a> {
    /// Builds a validator over one finished run.
    pub(crate) fn new(
        built: &'a Built,
        _method_id: &JavaMethodId,
        input: &'a MethodSemanticInput,
        statements: &'a StatementRecoveryResult,
        graph: &'a ExpressionGraph,
    ) -> Self {
        Self {
            built,
            input,
            statements,
            graph,
        }
    }

    /// Runs every dimension, collecting errors and warnings.
    pub(crate) fn validate(&self) -> ControlFlowValidation {
        let mut report = ControlFlowValidation::default();
        let ids: BTreeSet<RegionId> = self
            .built
            .regions
            .iter()
            .map(|r| r.region_id.clone())
            .collect();
        if ids.len() != self.built.regions.len() {
            report.errors.push(ControlFlowValidationIssue {
                category: ControlFlowValidationCode::RegionIdentity,
                message: "two regions share one identity (§6.1)".to_string(),
            });
        }
        for region in &self.built.regions {
            if !region.region_id.is_well_formed() {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::RegionIdentity,
                    message: format!("region identity {} is malformed", region.region_id),
                });
            }
            if region
                .parent
                .as_ref()
                .is_some_and(|parent| !ids.contains(parent))
            {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::RegionTree,
                    message: format!(
                        "region {} names a parent that was never published",
                        region.region_id
                    ),
                });
            }
            for child in &region.children {
                if !ids.contains(child) {
                    report.errors.push(ControlFlowValidationIssue {
                        category: ControlFlowValidationCode::RegionTree,
                        message: format!(
                            "region {} names a child that was never published",
                            region.region_id
                        ),
                    });
                }
            }
            // §14.3: an irreducible loop may never be published as a proven
            // structure.
            let irreducible_claimed = region
                .loop_region
                .as_ref()
                .filter(|looped| !looped.reducible && matches!(region.status, RegionStatus::Valid));
            if let Some(looped) = irreducible_claimed {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::IrreducibleFabrication,
                    message: format!(
                        "the loop headed at @{} is irreducible but was published as valid",
                        self.offset_of(looped.header)
                    ),
                });
            }
            self.check_statement_refs(region, &mut report);
        }
        // Root uniqueness.
        let roots = self
            .built
            .regions
            .iter()
            .filter(|r| r.parent.is_none())
            .count();
        if roots > 1 {
            report.errors.push(ControlFlowValidationIssue {
                category: ControlFlowValidationCode::RegionTree,
                message: format!(
                    "the region forest has {roots} roots; exactly one is allowed (§13.2)"
                ),
            });
        }
        self.check_ownership(&mut report, &ids);
        self.check_edge_coverage(&mut report);
        self.check_transfers(&mut report, &ids);
        report
    }

    /// Offset of a block, for readable findings.
    fn offset_of(&self, block: BasicBlockId) -> u32 {
        self.input
            .ir
            .as_ref()
            .and_then(|ir| ir.cfg.block(block))
            .map(|b| b.start_offset)
            .unwrap_or(0)
    }

    /// Region statement and expression references resolve (§16.1).
    fn check_statement_refs(&self, region: &StructuredRegion, report: &mut ControlFlowValidation) {
        let allowed: BTreeSet<String> = self
            .statements
            .statements
            .iter()
            .map(|s| s.statement_id.as_str().to_string())
            .chain(
                self.built
                    .structure_statements
                    .iter()
                    .map(|s| s.statement_id.as_str().to_string()),
            )
            .collect();
        for id in &region.statements {
            if !allowed.contains(id.as_str()) {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::StatementReference,
                    message: format!(
                        "region {} references an unknown statement {}",
                        region.region_id, id
                    ),
                });
            }
        }
        let exprs: BTreeSet<String> = self
            .graph
            .nodes
            .iter()
            .map(|n| n.id.as_str().to_string())
            .collect();
        for expression in collect_condition_expressions(region) {
            if !exprs.contains(expression.as_str()) {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::ExpressionReference,
                    message: format!(
                        "region {} references an unknown condition expression {}",
                        region.region_id, expression
                    ),
                });
            }
        }
        if let Some(switch) = region
            .switch_region
            .as_ref()
            .filter(|sw| !exprs.contains(sw.selector.as_str()))
        {
            report.errors.push(ControlFlowValidationIssue {
                category: ControlFlowValidationCode::ExpressionReference,
                message: format!("switch references an unknown selector {}", switch.selector),
            });
        }
    }

    /// Every reachable normal block is claimed once, and no handler is
    /// folded into a normal region (§6.4 rule 3, AC-018).
    fn check_ownership(&self, built_errors: &mut ControlFlowValidation, ids: &BTreeSet<RegionId>) {
        let Some(ir) = self.input.ir.as_ref() else {
            return;
        };
        for (block, region) in &self.built.region_of_block {
            if !ids.contains(region) {
                built_errors.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::BlockOwnership,
                    message: format!(
                        "block @{} is owned by an unpublished region",
                        self.offset_of(*block)
                    ),
                });
            }
            if let Some(cfg_block) = ir
                .cfg
                .block(*block)
                .filter(|b| matches!(b.kind, crate::analysis::cfg::BlockKind::Handler))
            {
                built_errors.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::ExceptionBoundary,
                    message: format!(
                        "an exception handler @{} was claimed by a normal region (AC-018)",
                        cfg_block.start_offset
                    ),
                });
            }
        }
        // A block reachable through normal edges but not owned by any region
        // contradicts a run that claims to be complete (§16.2).
        if self.built.status == ControlFlowRecoveryStatus::Complete && self.built.root.is_some() {
            for block in ir.cfg.reachable_blocks() {
                let Some(cfg_block) = ir.cfg.block(block) else {
                    continue;
                };
                if matches!(cfg_block.kind, crate::analysis::cfg::BlockKind::Handler)
                    || matches!(cfg_block.kind, crate::analysis::cfg::BlockKind::Exit)
                {
                    continue;
                }
                if !self.built.region_of_block.contains_key(&block) {
                    built_errors.errors.push(ControlFlowValidationIssue {
                        category: ControlFlowValidationCode::BlockOwnership,
                        message: format!(
                            "reachable block @{} was not claimed by any region, yet the stage reports complete (§16.2)",
                            cfg_block.start_offset
                        ),
                    });
                }
            }
        }
    }

    /// Every attributed edge names a real region (§16.2).
    fn check_edge_coverage(&self, report: &mut ControlFlowValidation) {
        let unattributed = self
            .built
            .edges
            .iter()
            .filter(|e| e.class.is_none())
            .count();
        if unattributed > 0 {
            report.warnings.push(ControlFlowValidationIssue {
                category: ControlFlowValidationCode::EdgeCoverage,
                message: format!("{unattributed} CFG edges were left unattributed (§16.2)"),
            });
        }
    }

    /// Every break/continue binds to an enclosing loop or switch (ADR-047).
    fn check_transfers(&self, report: &mut ControlFlowValidation, ids: &BTreeSet<RegionId>) {
        let by_id: BTreeMap<&RegionId, &StructuredRegion> = self
            .built
            .regions
            .iter()
            .map(|r| (&r.region_id, r))
            .collect();
        for transfer in &self.built.transfers {
            if !transfer.resolution.is_transfer() {
                continue;
            }
            let Some(owner) = &transfer.owner else {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::TransferBinding,
                    message: format!(
                        "the transfer at @{} was not bound to a structure (§12.3)",
                        transfer.bytecode_offset
                    ),
                });
                continue;
            };
            if !ids.contains(owner) {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::TransferBinding,
                    message: format!("the transfer binds to an unpublished region {owner}"),
                });
                continue;
            }
            if by_id.get(owner).is_some_and(|region| {
                region.loop_region.is_none() && region.switch_region.is_none()
            }) {
                report.errors.push(ControlFlowValidationIssue {
                    category: ControlFlowValidationCode::TransferBinding,
                    message: format!(
                        "the transfer binds to {owner}, which is neither a loop nor a switch"
                    ),
                });
            }
        }
    }
}

/// Every expression a region's conditions reference (§9, §11.2, §15.4).
fn collect_condition_expressions(region: &StructuredRegion) -> Vec<JavaExpressionId> {
    let mut out = Vec::new();
    if let Some(condition) = &region.condition {
        collect_control_condition(condition, &mut out);
    }
    if let Some(condition) = region
        .loop_region
        .as_ref()
        .and_then(|looped| looped.condition.as_ref())
    {
        collect_control_condition(condition, &mut out);
    }
    out
}

fn collect_control_condition(condition: &ControlCondition, out: &mut Vec<JavaExpressionId>) {
    match condition {
        ControlCondition::Simple { nodes, .. } => out.extend(nodes.iter().cloned()),
        ControlCondition::ShortCircuit { left, right, .. } => {
            collect_control_condition(left, out);
            collect_control_condition(right, out);
        }
        ControlCondition::Unknown { .. } => {}
    }
}

// ---------------------------------------------------------------------------
// Stage entry point (§17)
// ---------------------------------------------------------------------------

/// Recovers the structured control flow of one method (§5.1, §5.3).
pub fn recover_control_flow(
    request: ControlFlowRecoveryRequest<'_>,
) -> RecoveryOutcome<StructuredControlFlowRecoveryResult> {
    let input = request.input;
    let statements = request.statements;
    let graph = request.graph;
    let empty = RecoveryStatistics::default();
    let input_status = ControlFlowInputStatus::classify(input, statements, graph);
    if input_status == ControlFlowInputStatus::Unsupported {
        return RecoveryOutcome::unsupported(
            RecoveryDiagnostic::new(
                RecoveryStage::ControlFlow,
                codes::RCV_CTRL_001,
                format!(
                    "control-flow recovery needs a lifted method body; {} does not provide one",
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
                RecoveryStage::ControlFlow,
                codes::RCV_CTRL_001,
                format!(
                    "{} lacks the IR control-flow recovery needs (§4.2)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    };
    if input_status == ControlFlowInputStatus::Invalid || !input_status.is_usable() {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::ControlFlow,
                codes::RCV_CTRL_001,
                format!(
                    "the input of {} is inconsistent or incomplete for control-flow recovery (§4.2, §4.3)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }

    let charged_before = request.budget.used();
    let run = ControlFlowRun::new(
        input,
        statements,
        ir,
        graph,
        &request.options,
        &request.limits,
        request.cancellation.clone(),
    );
    let mut built = run.build(request.budget);
    if input_status == ControlFlowInputStatus::Partial {
        built.degrade(ControlFlowRecoveryStatus::Partial);
    }
    if built.cancelled {
        built.degrade(ControlFlowRecoveryStatus::Partial);
    }
    if built.stop.is_some() {
        built.degrade(ControlFlowRecoveryStatus::Partial);
    }
    let charged_bytes = request.budget.used().saturating_sub(charged_before);
    let cancelled = built.cancelled;
    let stage_status = built.status;
    let method_id = SemanticIdBuilder::method_id(
        &input.owner_class,
        &input.method_name,
        &input.method_descriptor,
    );

    let validation =
        ControlFlowValidator::new(&built, &method_id, input, statements, graph).validate();
    let label = input.method_label.clone();
    let mut diagnostics: Vec<RecoveryDiagnostic> = built
        .diagnostics
        .into_iter()
        .map(|item| item.with_method(label.clone()))
        .collect();
    for issue in &validation.errors {
        diagnostics.push(control_issue(input, issue));
    }
    for issue in &validation.warnings {
        diagnostics.push(
            RecoveryDiagnostic::info(
                RecoveryStage::ControlFlow,
                issue.category.diagnostic_code(),
                format!("[{}] {}", issue.category.tag(), issue.message),
            )
            .with_method(input.method_label.clone()),
        );
    }

    let structure = built.root.map(|root| StructuredControlFlow {
        method_id: method_id.clone(),
        root,
        regions: built.regions,
        region_of_block: built.region_of_block,
        loops: built.loops,
        transfers: built.transfers,
        edges: built.edges,
        structure_statements: built.structure_statements,
        status: stage_status,
        diagnostics: Vec::new(),
    });

    let region_count = structure.as_ref().map(|s| s.regions.len()).unwrap_or(0);
    let transfer_count = structure
        .as_ref()
        .map(|s| s.structure_statements.len())
        .unwrap_or(0);
    let statistics = RecoveryStatistics {
        expressions: u32::try_from(graph.nodes.len()).unwrap_or(u32::MAX),
        statements: u32::try_from(transfer_count).unwrap_or(u32::MAX),
        regions: u32::try_from(region_count).unwrap_or(u32::MAX),
        charged_bytes,
        ..RecoveryStatistics::default()
    };

    if cancelled {
        diagnostics.push(
            RecoveryDiagnostic::informational(
                RecoveryStatus::Cancelled,
                RecoveryStage::Cancellation,
                codes::RCV_CAN_001,
                "control-flow recovery stopped at a cancellation boundary; partial structure preserved",
            )
            .with_method(input.method_label.clone()),
        );
    }

    let result = StructuredControlFlowRecoveryResult {
        method_id,
        structure,
        status: stage_status,
        diagnostics: diagnostics.clone(),
    };
    if !validation.errors.is_empty() && !cancelled {
        // §16.3: an internal inconsistency fails the stage rather than
        // being quietly rewritten away; the structure is not published.
        return RecoveryOutcome::with_status(RecoveryStatus::Failed, None, diagnostics, statistics);
    }
    let run_status = if cancelled {
        RecoveryStatus::Cancelled
    } else {
        stage_status.to_recovery_status()
    };
    RecoveryOutcome::with_status(run_status, Some(result), diagnostics, statistics)
}

/// One validator error as a located diagnostic (§16.3).
fn control_issue(
    input: &MethodSemanticInput,
    issue: &ControlFlowValidationIssue,
) -> RecoveryDiagnostic {
    RecoveryDiagnostic::new(
        RecoveryStage::ControlFlow,
        issue.category.diagnostic_code(),
        format!("[{}] {}", issue.category.tag(), issue.message),
    )
    .with_method(input.method_label.clone())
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

    /// The two frame forms the control-flow fixtures need.
    #[derive(Clone, Copy)]
    enum DeclaredFrame {
        /// `same_frame`: locals unchanged, empty stack.
        Same(u16),
        /// `append_frame` adding one int local.
        AppendIntLocal(u16),
    }

    /// Encodes a `StackMapTable` (JVMS 4.7.1).
    fn stack_map_table(frames: &[DeclaredFrame]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(frames.len() as u16).to_be_bytes());
        let mut previous = -1i64;
        for frame in frames {
            let target = match *frame {
                DeclaredFrame::Same(t) | DeclaredFrame::AppendIntLocal(t) => i64::from(t),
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

    /// Runs the full M1 -> M3 -> expression -> statement chain, so no test
    /// hands this stage a hand-made CFG (§19.1 items 1 and 2).
    fn prepared(
        body: &[u8],
        handlers: &[(u16, u16, u16, u16)],
        frames: Option<&[DeclaredFrame]>,
        descriptor: &str,
    ) -> (
        MethodSemanticInput,
        ExpressionGraph,
        crate::recovery::statement::StatementRecoveryResult,
    ) {
        let mut builder = ClassBuilder::minimal();
        let attributes = if let Some(frames) = frames {
            builder.major = 51;
            let name = builder.utf8("StackMapTable");
            let payload = stack_map_table(frames);
            vec![(
                "Code".to_string(),
                code_payload(8, 8, body, handlers, &[(name, payload)]),
            )]
        } else {
            vec![("Code".to_string(), code_payload(8, 8, body, handlers, &[]))]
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
        let mut types = JavaTypeTable::default();
        let mut budget = RecoveryBudget::new(u64::from(u32::MAX));
        let expression = recover_expressions(ExpressionRecoveryRequest {
            input: &input,
            types: &mut types,
            options: Default::default(),
            limits: RecoveryLimits::default(),
            budget: &mut budget,
            cancellation: CancellationToken::default(),
        })
        .result
        .expect("expression stage");
        let graph = expression.graph.expect("expression graph");
        let mut sb = RecoveryBudget::new(u64::from(u32::MAX));
        let statements = recover_statements(StatementRecoveryRequest {
            input: &input,
            graph: &graph,
            options: Default::default(),
            limits: RecoveryLimits::default(),
            budget: &mut sb,
            cancellation: CancellationToken::default(),
        })
        .result
        .expect("statement stage");
        (input, graph, statements)
    }

    /// Runs control-flow recovery over a prepared chain.
    fn structured(
        input: &MethodSemanticInput,
        graph: &ExpressionGraph,
        statements: &StatementRecoveryResult,
    ) -> StructuredControlFlowRecoveryResult {
        let mut cb = RecoveryBudget::new(u64::from(u32::MAX));
        recover_control_flow(ControlFlowRecoveryRequest {
            input,
            statements,
            graph,
            options: Default::default(),
            limits: RecoveryLimits::default(),
            budget: &mut cb,
            cancellation: CancellationToken::default(),
        })
        .result
        .expect("control-flow stage must produce a result")
    }

    fn structure_of(
        body: &[u8],
        descriptor: &str,
        frames: Option<&[DeclaredFrame]>,
    ) -> StructuredControlFlowRecoveryResult {
        let (input, graph, statements) = prepared(body, &[], frames, descriptor);
        structured(&input, &graph, &statements)
    }

    fn region_kinds(result: &StructuredControlFlowRecoveryResult) -> Vec<RegionKind> {
        result
            .structure
            .as_ref()
            .expect("structure")
            .regions
            .iter()
            .map(|region| region.kind)
            .collect()
    }

    #[test]
    fn linear_body_is_a_single_sequence_region() {
        // `return p;`
        let result = structure_of(&[0x1A, 0xAC], "(I)I", None);
        assert_eq!(
            result.status,
            ControlFlowRecoveryStatus::Complete,
            "diagnostics={:?}",
            result.diagnostics
        );
        let structure = result.structure.expect("structure");
        assert_eq!(structure.regions.len(), 1, "one region for one block");
        assert_eq!(structure.regions[0].kind, RegionKind::Sequence);
        assert_eq!(structure.root, structure.regions[0].region_id);
    }

    #[test]
    fn if_else_becomes_a_two_arm_conditional() {
        // `if (p <= 0) { return 2; } return 1;` — both arms return, so they
        // reconverge only at the method exit (§8.4).
        let body = [0x1A, 0x9E, 0x00, 0x05, 0x04, 0xAC, 0x05, 0xAC];
        let frames = [DeclaredFrame::Same(6)];
        let result = structure_of(&body, "(I)I", Some(&frames));
        let kinds = region_kinds(&result);
        assert!(
            kinds.contains(&RegionKind::IfElse),
            "expected an if-else, got {kinds:?} diag={:?}",
            result.diagnostics
        );
    }

    #[test]
    fn single_branch_becomes_a_conditional() {
        // `if (p > 0) { p + 1; } return;` — the not-taken arm is empty, so
        // only one arm is non-empty (§8.5).
        let body = [0x1A, 0x9E, 0x00, 0x05, 0x04, 0x57, 0xB1];
        let frames = [DeclaredFrame::Same(6)];
        let result = structure_of(&body, "(I)V", Some(&frames));
        let kinds = region_kinds(&result);
        assert!(
            kinds.contains(&RegionKind::Conditional),
            "expected a single-armed conditional, got {kinds:?} diag={:?}",
            result.diagnostics
        );
    }

    #[test]
    fn while_loop_becomes_a_loop_region() {
        // `int i = 0; while (i < 10) { i++; }`
        let body = [
            0x03, 0x3B, 0x1A, 0x10, 0x0A, 0xA0, 0x00, 0x04, 0xB1, 0x84, 0x00, 0x01, 0xA7, 0xFF,
            0xF6,
        ];
        let frames = [DeclaredFrame::AppendIntLocal(2), DeclaredFrame::Same(9)];
        let result = structure_of(&body, "()V", Some(&frames));
        let kinds = region_kinds(&result);
        assert!(
            kinds.contains(&RegionKind::Loop),
            "a loop region must be recovered, got {kinds:?} diag={:?}",
            result.diagnostics
        );
        let structure = result.structure.as_ref().expect("structure");
        let looped = structure
            .regions
            .iter()
            .find(|region| region.kind == RegionKind::Loop)
            .expect("a loop region must be recovered");
        let facts = looped.loop_region.as_ref().expect("loop facts");
        assert!(facts.reducible, "the while loop is reducible");
        assert!(
            matches!(facts.shape, LoopShape::While | LoopShape::For),
            "expected a while-shaped loop, got {:?}",
            facts.shape
        );
    }

    #[test]
    fn do_while_becomes_a_loop_region() {
        // `int i = 0; do { i++; } while (i < 10);` — the latch jumps back to
        // the body head, so the header is also the latch (§11.4).
        let body = [
            0x03, 0x3B, 0x84, 0x00, 0x01, 0x1A, 0x10, 0x0A, 0xA1, 0xFF, 0xFA, 0xB1,
        ];
        let frames = [DeclaredFrame::AppendIntLocal(2), DeclaredFrame::Same(11)];
        let result = structure_of(&body, "()V", Some(&frames));
        let kinds = region_kinds(&result);
        assert!(
            kinds.contains(&RegionKind::Loop),
            "a do-while loop region must be recovered, got {kinds:?} diag={:?}",
            result.diagnostics
        );
    }

    #[test]
    fn nested_if_produces_a_child_conditional() {
        // `if (p > 0) { if (p > 1) { return 1; } return 4; } return 2;` — the
        // inner test leaves somewhere else than the outer one, so it stays a
        // child of the outer arm (§8.7).
        let body = [
            0x1A, 0x9E, 0x00, 0x0B, 0x1A, 0x10, 0x01, 0xA2, 0x00, 0x07, 0x04, 0xAC, 0x05, 0xAC,
            0x10, 0x04, 0xAC,
        ];
        let frames = [DeclaredFrame::Same(12), DeclaredFrame::Same(14)];
        let result = structure_of(&body, "(I)I", Some(&frames));
        let structure = result.structure.as_ref().expect("structure");
        let conditionals = conditional_regions(structure);
        assert!(
            conditionals >= 2,
            "two nested conditionals expected, got {conditionals} diag={:?}",
            result.diagnostics
        );
    }

    #[test]
    fn two_tests_leaving_to_one_block_become_one_conditional() {
        // `if (p > 0 && p > 1) { return 1; } return 2;` — both jumps land on the
        // same block, which is what makes one `&&` header rather than a nested
        // `if` (§9.1). The expression stage absorbs the inner test, so this stage
        // must not also structure it.
        let body = [
            0x1A, 0x9E, 0x00, 0x0B, 0x1A, 0x10, 0x01, 0xA2, 0x00, 0x05, 0x04, 0xAC, 0x05, 0xAC,
        ];
        let frames = [DeclaredFrame::Same(12)];
        let result = structure_of(&body, "(I)I", Some(&frames));
        let structure = result.structure.as_ref().expect("structure");
        assert_eq!(
            conditional_regions(structure),
            1,
            "a joined chain is one structure, diag={:?}",
            result.diagnostics
        );
    }

    /// How many `if` structures the run recovered.
    fn conditional_regions(structure: &StructuredControlFlow) -> usize {
        structure
            .regions
            .iter()
            .filter(|region| matches!(region.kind, RegionKind::Conditional | RegionKind::IfElse))
            .count()
    }

    #[test]
    fn status_and_kind_tags_are_stable() {
        // Cheap deterministic checks that do not depend on a fixture.
        assert_eq!(
            ControlFlowRecoveryStatus::Partial,
            ControlFlowRecoveryStatus::worst(
                ControlFlowRecoveryStatus::Complete,
                ControlFlowRecoveryStatus::Partial
            )
        );
        assert_eq!(
            ControlFlowRecoveryStatus::Failed,
            ControlFlowRecoveryStatus::worst(
                ControlFlowRecoveryStatus::Unsupported,
                ControlFlowRecoveryStatus::Failed
            )
        );
        assert_eq!(RegionKind::IfElse.tag(), "if-else");
        assert_eq!(LoopShape::DoWhile.tag(), "do-while");
        assert_eq!(EdgeClass::SwitchCase.tag(), "switch-case");
        assert!(RegionStatus::Partial.is_settled());
        assert!(!RegionStatus::Irreducible.is_settled());
    }

    #[test]
    fn edge_attribution_covers_every_normal_edge() {
        // §16.2 / AC-019: every normal edge of the if-else fixture must
        // carry a class; none may be silently dropped.
        let body = [0x1A, 0x9E, 0x00, 0x05, 0x04, 0xAC, 0x05, 0xAC];
        let frames = [DeclaredFrame::Same(6)];
        let result = structure_of(&body, "(I)I", Some(&frames));
        let structure = result.structure.expect("structure");
        assert!(
            !structure.edges.is_empty(),
            "edges must be attributed: diag={:?}",
            result.diagnostics
        );
        assert!(
            structure.edges.iter().all(|edge| edge.class.is_some()),
            "every attributed normal edge needs a class (§16.2): {:?}",
            structure.edges
        );
    }
}
