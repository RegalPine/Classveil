//! Expression recovery (JRX-M4-003).
//!
//! Turns the SSA graph M3 published into a Java *expression graph*: a DAG
//! of [`JavaExpressionKind`] nodes that statement recovery (M4-C) later
//! sequences into statements. The design follows the specification step by
//! step:
//!
//! * SSA-driven (§3.1): every node is produced from a definition, and the
//!   def-use chains decide whether a value may be shared or inlined;
//! * two-stage construction (§5.3): the graph is built first, the
//!   graph→tree decision (inline / share / keep a temporary) is published
//!   as [`InliningDecision`] for the downstream stages instead of being
//!   baked in here;
//! * evaluation order and side effects dominate brevity (§11.4, ADR-022,
//!   ADR-023): a value with more than one use is never duplicated when
//! * `is_pure_shape()` does not prove it free of effects — `getValue() +
//!   getValue()` is a semantic change, not a formatting choice;
//! * nothing is fabricated (§1.11, ADR-027): operations whose Java shape
//!   is not decidable from the input (`Phi` merges, `lcmp` results whose
//!   comparison operator belongs to the branch, `instanceof` whose tested
//!   type the IR does not carry) become explicit residual nodes carrying
//!   their operands, an uncertainty and the stage status that says so.
//!
//! Hard rules enforced here: no recursion without a depth gate (§19), no
//! unbounded expansion (memoization plus the node budget), bootstrap
//! methods are read and never executed (§13.2, §14.6), the same input
//! always yields the same node order (frozen plan decision 5), and an
//! `Approximate`/`Partial` result is never laundered into `Complete`
//! (frozen plan decision 2).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Serialize;

use crate::analysis::dominance::DominanceInfo;
use crate::classfile::descriptor::{BaseType, FieldType, parse_method_descriptor};

use super::adapter::{
    ArrayOpKind, BasicBlockId, BlockParamSource, DefUseInfo, DynamicArgumentFact, DynamicSiteFact,
    FieldAccess, FieldAccessKind, InvokeKind, IrConstant, IrOperation, IrTerminator, IrValue,
    MethodInvocation, MethodSemanticInput, ReferenceClassType, SsaBlock, SsaFunction, SsaKey,
    UseSite, ValueId, VerificationType, method_descriptor_text, register_class_or_array_ref,
    register_descriptor_ref, register_internal_name, register_kind, type_ref_from_state,
    verification_type_ref,
};
use super::limits::CancellationToken;
use super::model::identity::{JavaExpressionId, JavaMethodId, SemanticIdBuilder};
use super::model::provenance::{
    InferenceKind, SemanticNodeStatus, SemanticOrigin, SemanticUncertainty, SourceOrigin,
    UncertaintyReason,
};
use super::model::semantics::{
    EvaluationOrder, InvocationKind, InvocationSurface, JavaConstantSemantic, JavaExpressionKind,
    JavaExpressionProperties, JavaExpressionSemantic, JavaInvocationSemantic, JavaMethodReference,
    JavaOperator, ValueCategory,
};
use super::model::types::{
    JavaArrayType, JavaTypeKind, JavaTypeRef, JavaTypeTable, PrimitiveType, TypeOrigin,
};
use super::{
    RecoveryBudget, RecoveryDiagnostic, RecoveryLimits, RecoveryOutcome, RecoveryStage,
    RecoveryStatistics, RecoveryStatus, codes,
};

/// Constant pool entries are addressed by a `u16` index in M1 and by
/// `u32` in the adapted fact tables; one alias keeps both sides honest.
const STRING_BUILDER: &str = "java/lang/StringBuilder";
/// `StringBuffer` spells the same Java source (`s + t`) but is a
/// different runtime type, so it is recognized separately.
const STRING_BUFFER: &str = "java/lang/StringBuffer";

// ---------------------------------------------------------------------------
// Input completeness and stage status (§4.2, §16)
// ---------------------------------------------------------------------------

/// How complete the adapted input is for expression recovery (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExpressionInputStatus {
    /// IR, SSA and def-use are all present.
    Complete,
    /// Recovery can run, but at least one input is partial (§4.3 rule 2).
    Partial,
    /// The method body may not be recovered at all.
    Unsupported,
    /// The input contradicts itself and must not be consumed (§4.3).
    Invalid,
}

impl ExpressionInputStatus {
    /// Classifies one adapted method input.
    ///
    /// Deliberately *not* a copy of [`super::adapter::InputConsumption`]:
    /// §4.3 forbids consuming an unlifted IR or treating a partial SSA as
    /// a complete one, which is a stricter question than "may a body be
    /// produced".
    pub fn classify(input: &MethodSemanticInput) -> Self {
        if !input.body_allowed() {
            return if input.consumption.accepts_body() {
                Self::Invalid
            } else {
                Self::Unsupported
            };
        }
        if input.ssa.is_none() || input.def_use.is_none() {
            return Self::Invalid;
        }
        let blocks_lifted = input.ir.as_ref().is_some_and(|ir| ir.fully_lifted());
        if !blocks_lifted || input.types.is_none() {
            return Self::Partial;
        }
        Self::Complete
    }

    /// Whether the stage may run at all.
    pub fn is_usable(self) -> bool {
        matches!(self, Self::Complete | Self::Partial)
    }
}

/// Status of the expression stage (§16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExpressionRecoveryStatus {
    /// Every target expression was recovered inside the support scope.
    Complete,
    /// Some expressions could not be recovered.
    Partial,
    /// Part of the result relies on inference.
    Approximate,
    /// An unsupported operation semantics was hit.
    Unsupported,
    /// Recovery itself failed.
    Failed,
}

impl ExpressionRecoveryStatus {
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

    /// The worse of two statuses (used to accumulate per-node findings).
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

// ---------------------------------------------------------------------------
// Side effects (§11.2, §11.3)
// ---------------------------------------------------------------------------

/// Side-effect classification (§11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SideEffectKind {
    /// A method is invoked.
    MethodInvocation,
    /// A field is written.
    FieldWrite,
    /// An array element is written.
    ArrayWrite,
    /// A volatile field access (observable ordering).
    VolatileAccess,
    /// An object is allocated.
    ObjectAllocation,
    /// An array is allocated.
    ArrayAllocation,
    /// A monitor is entered or exited.
    MonitorOperation,
    /// The expression can be observed by an exception.
    ExceptionObservable,
    /// Effects are not established.
    Unknown,
}

impl SideEffectKind {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::MethodInvocation => "invoke",
            Self::FieldWrite => "field-write",
            Self::ArrayWrite => "array-write",
            Self::VolatileAccess => "volatile-access",
            Self::ObjectAllocation => "object-allocation",
            Self::ArrayAllocation => "array-allocation",
            Self::MonitorOperation => "monitor",
            Self::ExceptionObservable => "exception-observable",
            Self::Unknown => "unknown",
        }
    }
}

/// Side-effect attributes of one expression (§11.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SideEffectSummary {
    /// Distinct effect kinds, sorted for determinism.
    pub effects: Vec<SideEffectKind>,
    /// Whether the expression is proven pure.
    pub is_pure: Option<bool>,
    /// Whether evaluation may throw.
    pub may_throw: Option<bool>,
    /// Whether the evaluation order must be preserved (§11.1).
    pub observable_order_required: bool,
}

impl SideEffectSummary {
    /// A proven pure, total expression.
    pub fn pure() -> Self {
        Self {
            effects: Vec::new(),
            is_pure: Some(true),
            may_throw: Some(false),
            observable_order_required: false,
        }
    }

    /// The conservative assumption: nothing is known.
    pub fn unknown() -> Self {
        Self {
            effects: Vec::new(),
            is_pure: None,
            may_throw: None,
            observable_order_required: true,
        }
    }

    /// One effect kind, throwing not assumed.
    pub fn of(effect: SideEffectKind) -> Self {
        Self {
            effects: vec![effect],
            is_pure: Some(false),
            may_throw: Some(false),
            observable_order_required: true,
        }
    }

    /// An arithmetic-like operation: pure, but it can trap
    /// (division by zero, `ArrayIndexOutOfBounds`, `NullPointerException`).
    pub fn total_or_throws() -> Self {
        Self {
            effects: vec![SideEffectKind::ExceptionObservable],
            is_pure: Some(true),
            may_throw: Some(true),
            observable_order_required: true,
        }
    }

    /// Whether purity is *proven*, not merely unrefuted.
    pub fn is_pure(&self) -> bool {
        self.is_pure == Some(true) && self.effects.is_empty()
    }

    /// Combines two summaries: effects union, and `None` (unknown) wins
    /// over any definite claim, so combining never strengthens a proof.
    pub fn merge(&self, other: &Self) -> Self {
        let mut effects = self.effects.clone();
        effects.extend(other.effects.iter().copied());
        effects.sort();
        effects.dedup();
        Self {
            effects,
            is_pure: pick(self.is_pure, other.is_pure),
            may_throw: match (self.may_throw, other.may_throw) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), Some(false)) => Some(false),
                _ => None,
            },
            observable_order_required: self.observable_order_required
                || other.observable_order_required,
        }
    }
}

/// `None` (unknown) dominates a definite claim.
fn pick(left: Option<bool>, right: Option<bool>) -> Option<bool> {
    match (left, right) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Operator precedence, associability and parentheses (§10, ADR-025)
// ---------------------------------------------------------------------------

/// Java precedence levels, high (tight) to low, per §10.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Precedence {
    /// Level 1: postfix `expr++`, `expr--`.
    Postfix = 1,
    /// Level 2: prefix unary and cast.
    Unary = 2,
    /// Level 3: `*` `/` `%`.
    Multiplicative = 3,
    /// Level 4: `+` `-`.
    Additive = 4,
    /// Level 5: `<<` `>>` `>>>`.
    Shift = 5,
    /// Level 6: relational and `instanceof`.
    Relational = 6,
    /// Level 7: `==` `!=`.
    Equality = 7,
    /// Level 8: `&`.
    BitAnd = 8,
    /// Level 9: `^`.
    BitXor = 9,
    /// Level 10: `|`.
    BitOr = 10,
    /// Level 11: `&&`.
    LogicalAnd = 11,
    /// Level 12: `||`.
    LogicalOr = 12,
    /// Level 13: `?:`.
    Conditional = 13,
    /// Level 14: `=` and compound assignment.
    Assignment = 14,
}

/// Associativity of an operator (§10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Associativity {
    /// Left-associative.
    Left,
    /// Right-associative.
    Right,
    /// Not associative: the operand form must be preserved.
    NonAssociative,
}

/// Centralized operator table (ADR-025: precedence is owned by exactly
/// one component so no renderer can drift).
pub struct OperatorTable;

impl OperatorTable {
    /// Precedence level of one operator.
    pub fn precedence(operator: JavaOperator) -> Precedence {
        use JavaOperator as O;
        match operator {
            O::Multiply | O::Divide | O::Remainder => Precedence::Multiplicative,
            O::Add | O::Subtract => Precedence::Additive,
            O::LeftShift | O::RightShift | O::UnsignedRightShift => Precedence::Shift,
            O::LessThan | O::LessThanOrEqual | O::GreaterThan | O::GreaterThanOrEqual => {
                Precedence::Relational
            }
            O::Equal | O::NotEqual => Precedence::Equality,
            O::BitAnd => Precedence::BitAnd,
            O::BitXor => Precedence::BitXor,
            O::BitOr => Precedence::BitOr,
            O::LogicalAnd => Precedence::LogicalAnd,
            O::LogicalOr => Precedence::LogicalOr,
            O::Assign
            | O::AddAssign
            | O::SubtractAssign
            | O::MultiplyAssign
            | O::DivideAssign
            | O::RemainderAssign
            | O::BitAndAssign
            | O::BitOrAssign
            | O::BitXorAssign
            | O::LeftShiftAssign
            | O::RightShiftAssign
            | O::UnsignedRightShiftAssign => Precedence::Assignment,
            O::UnaryPlus
            | O::UnaryMinus
            | O::LogicalNot
            | O::BitwiseNot
            | O::PreIncrement
            | O::PreDecrement => Precedence::Unary,
            O::PostIncrement | O::PostDecrement => Precedence::Postfix,
        }
    }

    /// Associativity of one operator (§10.2).
    pub fn associativity(operator: JavaOperator) -> Associativity {
        if operator.is_assignment() {
            Associativity::Right
        } else if operator.is_unary() {
            Associativity::NonAssociative
        } else {
            Associativity::Left
        }
    }

    /// Precedence and associativity implied by an expression shape.
    ///
    /// `None` for shapes with no operator precedence (literals, variable
    /// references, calls, selections) and for the residual `Unknown`
    /// shape, whose precedence is *not* known — §10.4 then keeps the
    /// parentheses.
    pub fn of(kind: &JavaExpressionKind) -> Option<(Precedence, Associativity)> {
        match kind {
            JavaExpressionKind::Binary { operator } => {
                Some((Self::precedence(*operator), Self::associativity(*operator)))
            }
            JavaExpressionKind::Unary { operator } => Some((
                Self::precedence(*operator),
                // Prefix and postfix increments alike: a unary operator
                // never re-associates (`a - b++` must not be re-read as
                // `a - (++b)`), §10.2.
                Self::associativity(*operator),
            )),
            JavaExpressionKind::Assignment => Some((Precedence::Assignment, Associativity::Right)),
            JavaExpressionKind::CompoundAssignment { .. } => {
                Some((Precedence::Assignment, Associativity::Right))
            }
            JavaExpressionKind::Conditional => {
                Some((Precedence::Conditional, Associativity::Right))
            }
            JavaExpressionKind::Cast { .. } => {
                Some((Precedence::Unary, Associativity::NonAssociative))
            }
            JavaExpressionKind::InstanceOf { .. } => {
                Some((Precedence::Relational, Associativity::NonAssociative))
            }
            JavaExpressionKind::Literal(_)
            | JavaExpressionKind::VariableReference { .. }
            | JavaExpressionKind::ThisReference
            | JavaExpressionKind::SuperReference
            | JavaExpressionKind::FieldAccess { .. }
            | JavaExpressionKind::ArrayAccess
            | JavaExpressionKind::MethodInvocation(_)
            | JavaExpressionKind::ConstructorInvocation(_)
            | JavaExpressionKind::NewObject { .. }
            | JavaExpressionKind::NewArray { .. }
            | JavaExpressionKind::ClassLiteral { .. }
            | JavaExpressionKind::ArrayInitializer
            | JavaExpressionKind::Lambda { .. }
            | JavaExpressionKind::MethodReference { .. } => None,
            // Unknown shape: precedence not established (§10.4).
            JavaExpressionKind::Unknown => Some((Precedence::Assignment, Associativity::Right)),
            // An explicitly parenthesized node is a primary form: it
            // never needs another pair around it.
            JavaExpressionKind::Parenthesized => None,
        }
    }

    /// Whether a child node must be wrapped in parentheses inside a
    /// parent operator at operand position `on_left` (§10.3, §10.4).
    ///
    /// The rule is the standard precedence/associativity comparison plus
    /// §10.4's conservative clause: when a child's precedence cannot be
    /// established the parentheses stay, recorded as
    /// [`ParenthesesDecision::Conservative`] so the finding is visible
    /// instead of looking like a proven requirement.
    pub fn needs_parentheses(
        parent: &PrecedenceProfile,
        child: &PrecedenceProfile,
        on_left: bool,
    ) -> ParenthesesDecision {
        if child.unproven {
            return ParenthesesDecision::Conservative;
        }
        let (Some(parent_prec), Some(child_prec)) = (parent.precedence, child.precedence) else {
            // A primary form (literal, name, call, selection) is fully
            // parenthesized by its own syntax, and a parent without an
            // operator puts its children in their own context.
            return ParenthesesDecision::NotNeeded;
        };
        match child_prec.cmp(&parent_prec) {
            // Tighter than the parent: re-association is impossible.
            std::cmp::Ordering::Less => ParenthesesDecision::NotNeeded,
            // Looser: the child would be evaluated after a parent
            // operand otherwise, so the pair is required (§10.3).
            std::cmp::Ordering::Greater => ParenthesesDecision::Required,
            std::cmp::Ordering::Equal => match parent.associativity {
                // `a - (b - c)`: a left-associative parent may only drop
                // the pair on its left spine (§10.3 counter-example).
                Associativity::Left if !on_left => ParenthesesDecision::Required,
                Associativity::Left => ParenthesesDecision::NotNeeded,
                Associativity::Right if on_left => ParenthesesDecision::Required,
                Associativity::Right => ParenthesesDecision::NotNeeded,
                Associativity::NonAssociative => ParenthesesDecision::Required,
            },
        }
    }
}

/// A node's precedence profile for the parenthesis decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrecedenceProfile {
    /// Precedence level, `None` when the shape has no operator.
    pub precedence: Option<Precedence>,
    /// Associativity at that level.
    pub associativity: Associativity,
    /// Whether the precedence could not be established (§10.4).
    pub unproven: bool,
}

impl PrecedenceProfile {
    /// Profiles one expression shape.
    pub fn of(kind: &JavaExpressionKind) -> Self {
        match OperatorTable::of(kind) {
            Some((precedence, associativity)) => Self {
                precedence: Some(precedence),
                associativity,
                unproven: matches!(kind, JavaExpressionKind::Unknown),
            },
            None => Self {
                precedence: None,
                associativity: Associativity::Left,
                unproven: false,
            },
        }
    }
}

/// Parenthesis decision for one child operand (§10.3, §10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ParenthesesDecision {
    /// No parentheses needed; the reading is proven equivalent.
    NotNeeded,
    /// Required by a proven precedence or associativity difference.
    Required,
    /// Kept because the child's precedence is not established (§10.4);
    /// this is the conservative clause and earns `CV-RCV-EXPR-005`.
    Conservative,
}

impl ParenthesesDecision {
    /// Whether the source must carry parentheses.
    pub fn is_required(self) -> bool {
        !matches!(self, Self::NotNeeded)
    }

    /// Whether the requirement came from §10.4 rather than a proven
    /// difference (diagnostic `CV-RCV-EXPR-005`).
    pub fn is_conservative(self) -> bool {
        matches!(self, Self::Conservative)
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::NotNeeded => "not-needed",
            Self::Required => "required",
            Self::Conservative => "conservative",
        }
    }
}

// ---------------------------------------------------------------------------
// Type conversions (§9)
// ---------------------------------------------------------------------------

/// Conversion classification (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConversionKind {
    /// Primitive widening: implicit where the surrounding expression asks
    /// for the wider type on its own, and the source's own cast where an
    /// operation takes its type from its operands (§9.4).
    PrimitiveWidening,
    /// Primitive narrowing: `l2i` and friends, an explicit Java cast.
    PrimitiveNarrowing,
    /// `i2b`/`i2c`/`i2s`: narrowing the *assignment context* performs
    /// implicitly (§9.3), so it must not be spelled as a cast there.
    ImplicitNarrowing,
    /// Reference down-cast (`checkcast`).
    ReferenceCast,
    /// Primitive → wrapper.
    Boxing,
    /// Wrapper → primitive.
    Unboxing,
    /// Numeric promotion inside a binary operation (§8.2).
    NumericPromotion,
    /// Conversion implied by an assignment target type.
    AssignmentConversion,
    /// Conversion implied by a parameter type or string conversion.
    InvocationConversion,
    /// Conversion not classified.
    Unknown,
}

impl ConversionKind {
    /// Whether the conversion must be written as a Java cast.
    pub fn requires_explicit_cast(self) -> bool {
        matches!(
            self,
            Self::PrimitiveNarrowing | Self::ReferenceCast | Self::Unknown
        )
    }

    /// Whether the conversion is spelled by the compiler implicitly, so
    /// the recovery may drop it without changing semantics (§9.4 row 2).
    pub fn is_implicit(self) -> bool {
        matches!(
            self,
            Self::PrimitiveWidening
                | Self::ImplicitNarrowing
                | Self::NumericPromotion
                | Self::AssignmentConversion
                | Self::InvocationConversion
        )
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::PrimitiveWidening => "widening",
            Self::PrimitiveNarrowing => "narrowing",
            Self::ImplicitNarrowing => "implicit-narrowing",
            Self::ReferenceCast => "reference-cast",
            Self::Boxing => "boxing",
            Self::Unboxing => "unboxing",
            Self::NumericPromotion => "numeric-promotion",
            Self::AssignmentConversion => "assignment-conversion",
            Self::InvocationConversion => "invocation-conversion",
            Self::Unknown => "unknown",
        }
    }
}

/// Numeric rank used by the conversion and promotion rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum NumericRank {
    Bool,
    Byte,
    Char,
    Short,
    Int,
    Long,
    Float,
    Double,
}

impl NumericRank {
    fn from_primitive(primitive: PrimitiveType) -> Option<Self> {
        Some(match primitive {
            PrimitiveType::Boolean => Self::Bool,
            PrimitiveType::Byte => Self::Byte,
            PrimitiveType::Char => Self::Char,
            PrimitiveType::Short => Self::Short,
            PrimitiveType::Int => Self::Int,
            PrimitiveType::Long => Self::Long,
            PrimitiveType::Float => Self::Float,
            PrimitiveType::Double => Self::Double,
        })
    }

    /// The `int`-level sub-range types that Java promotes before arithmetic.
    fn is_int_sub_range(self) -> bool {
        matches!(self, Self::Bool | Self::Byte | Self::Char | Self::Short)
    }
}

/// Classifies one primitive conversion between two known types (§9.4).
pub fn classify_conversion(
    from: Option<PrimitiveType>,
    to: Option<PrimitiveType>,
) -> ConversionKind {
    let (Some(from), Some(to)) = (from, to) else {
        return ConversionKind::Unknown;
    };
    if from == to {
        return ConversionKind::NumericPromotion;
    }
    let (Some(from_rank), Some(to_rank)) = (
        NumericRank::from_primitive(from),
        NumericRank::from_primitive(to),
    ) else {
        return ConversionKind::Unknown;
    };
    // `i2b`/`i2c`/`i2s` narrow only relative to `int`; Java performs them
    // implicitly in assignment and compound-assignment context.
    if matches!(
        (from, to),
        (
            PrimitiveType::Int,
            PrimitiveType::Byte | PrimitiveType::Char | PrimitiveType::Short
        )
    ) {
        return ConversionKind::ImplicitNarrowing;
    }
    let widening = from_rank < to_rank && !from_rank.is_int_sub_range() || is_promoting(from, to);
    if widening {
        ConversionKind::PrimitiveWidening
    } else {
        ConversionKind::PrimitiveNarrowing
    }
}

/// `byte`/`short`/`char` → `int` is a promotion, not a narrowing.
fn is_promoting(from: PrimitiveType, to: PrimitiveType) -> bool {
    let rank = |p| NumericRank::from_primitive(p);
    matches!(
        (rank(from), rank(to)),
        (Some(left), Some(right)) if left.is_int_sub_range() && right >= NumericRank::Int
    )
}

// ---------------------------------------------------------------------------
// Inlining decisions (§7.5, §11.4)
// ---------------------------------------------------------------------------

/// Whether an expression may be duplicated into several use sites.
///
/// The graph always shares the node (§5.3, §7.3); this decision is what
/// the *source text* may do with it, and it is published so statement and
/// source generation cannot re-derive it differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InliningDecision {
    /// Single use, or a constant: the expression can be written at the
    /// use site directly.
    Inline,
    /// Proven pure computation: inline when the cost/length context
    /// allows (§7.5 row 2, §11.4 "允许内联").
    CostDependentInline,
    /// Inlining would change the observable number of evaluations: the
    /// value must stay a shared intermediate (§7.5 rows 3–6, §11.4
    /// "禁止").
    Prohibited,
    /// Effects are not established, so nothing may be duplicated.
    NotEstablished,
}

impl InliningDecision {
    /// Whether the expression text may appear at more than one use site.
    pub fn may_duplicate(self) -> bool {
        matches!(self, Self::Inline)
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Inline => "inline",
            Self::CostDependentInline => "cost-dependent",
            Self::Prohibited => "prohibited",
            Self::NotEstablished => "not-established",
        }
    }
}

/// Decides the inlining policy for one node given its SSA use count
/// (§7.5 decision table).
pub fn inlining_decision(
    node: &ExpressionNode,
    options: &ExpressionRecoveryOptions,
) -> InliningDecision {
    if node.use_count <= 1 {
        return InliningDecision::Inline;
    }
    match node.expression_kind {
        JavaExpressionKind::Literal(ref constant)
            if !matches!(constant, JavaConstantSemantic::Unknown) =>
        {
            return InliningDecision::Inline;
        }
        JavaExpressionKind::VariableReference { .. }
        | JavaExpressionKind::ThisReference
        | JavaExpressionKind::SuperReference => return InliningDecision::Inline,
        _ => {}
    }
    if !node.side_effects.is_pure() || !node.expression_kind.is_pure_shape() {
        // Method calls, field reads, array reads, allocations and
        // assignments: duplication changes evaluation counts (§7.5).
        return if node.side_effects.is_pure.is_none() {
            InliningDecision::NotEstablished
        } else {
            InliningDecision::Prohibited
        };
    }
    if options.allow_pure_expression_inline {
        InliningDecision::CostDependentInline
    } else {
        InliningDecision::Prohibited
    }
}

// ---------------------------------------------------------------------------
// Expression graph (§6)
// ---------------------------------------------------------------------------

/// One node of the expression graph (§6.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpressionNode {
    /// Stable identity (§6.3: never the bare SSA id).
    pub id: JavaExpressionId,
    /// Classification.
    pub expression_kind: JavaExpressionKind,
    /// Result type.
    pub expression_type: JavaTypeRef,
    /// The synthesized signature a collection view's result type was spelled
    /// from (`Iterator<E>` off `List<E>.iterator()`), when one was proven: the
    /// synthetic iterator's declaration reads it to type the slot the source
    /// never named, and the import plan reads the names it mentions (§4.6).
    pub generic_signature: Option<String>,
    /// Operand expressions in source order (§11.1).
    pub operands: Vec<JavaExpressionId>,
    /// Value semantics.
    pub properties: JavaExpressionProperties,
    /// Evidence.
    pub provenance: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
    /// Local uncertainties (§12 propagation of M4-002).
    pub uncertainty: Vec<SemanticUncertainty>,
    /// Side-effect attributes (§11.3).
    pub side_effects: SideEffectSummary,
    /// Bytecode offsets this node was derived from (traceability, §4.3
    /// rule 3: never lost).
    pub bytecode_offset: Option<u32>,
    /// SSA value this node explains, when the node is one per value.
    pub ssa_value: Option<u32>,
    /// Uses of the underlying SSA value, recorded for the inlining table.
    pub use_count: u32,
    /// Inlining policy derived from §7.5.
    pub inlining: InliningDecision,
}

impl ExpressionNode {
    /// Whether the node carries a Java shape the generator can render.
    pub fn is_residual(&self) -> bool {
        matches!(self.expression_kind, JavaExpressionKind::Unknown)
    }

    /// Convenience constructor mirroring [`JavaExpressionSemantic`].
    pub fn to_semantic(&self) -> JavaExpressionSemantic {
        JavaExpressionSemantic::new(
            self.id.clone(),
            self.expression_kind.clone(),
            self.expression_type.clone(),
            self.operands.clone(),
            self.provenance.clone(),
            self.status,
        )
    }

    /// Publishes the node as a model expression, adding the stage-only
    /// attributes the model carrier does not have.
    pub fn to_model_expression(&self) -> JavaExpressionSemantic {
        let mut semantic = self.to_semantic();
        semantic.properties = self.properties;
        semantic.uncertainty = self.uncertainty.clone();
        semantic
    }
}

/// A producer→consumer edge of the graph (§6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExpressionDependency {
    /// Shared producer.
    pub producer: JavaExpressionId,
    /// Consumer the producer appears in.
    pub consumer: JavaExpressionId,
    /// Operand index inside the consumer.
    pub operand_position: u16,
}

/// The expression graph of one method (§6.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpressionGraph {
    /// Method the graph belongs to.
    pub method_id: JavaMethodId,
    /// Nodes in deterministic (post-order, then anchor) order.
    pub nodes: Vec<ExpressionNode>,
    /// Nodes statement recovery consumes as expression anchors (§5.3).
    pub roots: Vec<JavaExpressionId>,
    /// Shared-value edges (§7.5).
    pub dependencies: Vec<ExpressionDependency>,
    /// Stage status.
    pub status: ExpressionRecoveryStatus,
    /// SSA value → expression node, including the aliases the two-stage
    /// construction produced (§6.3: one expression may explain several
    /// SSA values).
    pub value_bindings: BTreeMap<u32, JavaExpressionId>,
    /// SSA values with no node of their own: the node their binding names
    /// explains several values at once (§6.3). An IR operation whose result
    /// is aliased is an expression internal (§7.3), so it opens no
    /// statement and may not publish that node a second time (§7.5).
    pub value_aliases: BTreeSet<u32>,
    /// Phi nodes kept unexpanded, with their incoming SSA values (§7.4).
    pub phi_inputs: BTreeMap<JavaExpressionId, Vec<u32>>,
    /// CFG block → the boolean comparison a branch's opcode tests on its
    /// fall-through (`then`) arm (§8.3). Statement recovery claims it as the
    /// `if`/`while` header so the source is real Java, not a bare operand.
    pub branch_conditions: BTreeMap<u32, JavaExpressionId>,
    /// CFG blocks whose test was folded into a value - a ternary condition or a
    /// short-circuit operand (§9.4). The branch still routes the bytecode, but
    /// the expression already carries the test, so a structure over it whose
    /// arms hold nothing renders as nothing.
    pub folded_branches: BTreeSet<u32>,
    /// CFG head block → the branch blocks its `&&`/`||` header carries (§9.1,
    /// condition position). Control-flow recovery absorbs them into the head's
    /// structure instead of nesting one `if` per test.
    pub condition_chains: BTreeMap<u32, Vec<u32>>,
    /// Conditional (ternary) candidates found but not recoverable here,
    /// handed to control-flow recovery (§12.3, JRX-M4-005).
    pub deferred_conditionals: Vec<DeferredConditional>,
    /// Expression node → local slot it reads, for the variable stage
    /// (JRX-M4-007 §7: naming needs the slot, and only the expression
    /// stage sees which node came from which `LocalLoad`).
    pub local_slots: BTreeMap<JavaExpressionId, u16>,
    /// Parentheses the stage decided to keep (§10.4), keyed by the child
    /// expression that needs them inside its parent.
    pub parenthesized: BTreeSet<JavaExpressionId>,
}

impl ExpressionGraph {
    /// Finds one node by identity.
    ///
    /// Linear: node counts are bounded by the expression budget and IDs
    /// are content-derived, so a side index would duplicate data that the
    /// determinism rules already make cheap to scan.
    pub fn node(&self, id: &JavaExpressionId) -> Option<&ExpressionNode> {
        self.nodes.iter().find(|node| node.id == *id)
    }

    /// Node explaining one SSA value.
    pub fn binding(&self, value: u32) -> Option<&JavaExpressionId> {
        self.value_bindings.get(&value)
    }

    /// Whether one SSA value is spelled by another value's node (§6.3).
    pub fn is_alias(&self, value: u32) -> bool {
        self.value_aliases.contains(&value)
    }

    /// Number of residual (unrecovered) nodes.
    pub fn residual_nodes(&self) -> usize {
        self.nodes.iter().filter(|node| node.is_residual()).count()
    }

    /// Nodes whose status is not clean.
    pub fn annotated_nodes(&self) -> Vec<&ExpressionNode> {
        self.nodes
            .iter()
            .filter(|node| !node.status.is_clean())
            .collect()
    }
}

/// A conditional the expression stage could not recover (§12.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeferredConditional {
    /// Block whose terminator owns the condition.
    pub block: u32,
    /// Branch instruction offset.
    pub bytecode_offset: u32,
    /// Condition operand values, in IR order.
    pub condition_values: Vec<u32>,
    /// Why the recovery stopped (§12.1 premises 1–5).
    pub reason: String,
}

// ---------------------------------------------------------------------------
// Public API (§18)
// ---------------------------------------------------------------------------

/// Tuning knobs of the stage (§18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ExpressionRecoveryOptions {
    /// Allow duplicating a proven-pure expression (§11.4).
    pub allow_pure_expression_inline: bool,
    /// Allow ternary recovery where the premises hold (§12.1).
    pub allow_conditional_expression: bool,
    /// Allow lambda / method-reference recovery (P2, §14).
    pub allow_lambda_recovery: bool,
    /// Allow string-concatenation recognition (§13).
    pub allow_string_concat_recovery: bool,
    /// Keep parentheses the recovery inserted conservatively (§10.4).
    pub preserve_parentheses: bool,
    /// Depth ceiling; capped by [`RecoveryLimits::max_expression_depth`].
    pub max_expression_depth: usize,
}

impl Default for ExpressionRecoveryOptions {
    fn default() -> Self {
        Self {
            // §11.4: inlining pure computation is safe and expected.
            allow_pure_expression_inline: true,
            // §12.1 needs control-flow evidence, which this stage does not
            // have by itself; enabling it recovers only the shapes whose
            // premises are locally provable.
            allow_conditional_expression: true,
            // §14.4: method-reference and lambda sites read cleanly off the
            // `BootstrapMethods` table, so the pipeline enables the recovery
            // by default. A site whose implementation handle points at a
            // synthetic method still falls back to the explicit dynamic
            // invocation; only shapes with a real Java spelling expand.
            allow_lambda_recovery: true,
            allow_string_concat_recovery: true,
            preserve_parentheses: true,
            max_expression_depth: 64,
        }
    }
}

/// One stage request (§18).
#[derive(Debug)]
pub struct ExpressionRecoveryRequest<'a> {
    /// Adapted M3 artifacts for one method (§4.1).
    pub input: &'a MethodSemanticInput,
    /// Type entity table the stage registers its conclusions in.
    pub types: &'a mut JavaTypeTable,
    /// Tuning knobs.
    pub options: ExpressionRecoveryOptions,
    /// Resource limits (frozen plan decision 5).
    pub limits: RecoveryLimits,
    /// Allocation accounting, reused from M1 through [`RecoveryBudget`].
    pub budget: &'a mut RecoveryBudget,
    /// Cooperative cancellation flag (JRX-M4-003 §18.1: the recovery
    /// process must be cancellable, and §19.3 keeps what was already
    /// recovered when it stops).
    pub cancellation: CancellationToken,
}

/// Result of the stage (§16).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExpressionRecoveryResult {
    /// The graph, absent only when nothing consistent remains.
    pub graph: Option<ExpressionGraph>,
    /// Model-level expressions, in graph order.
    pub expressions: Vec<JavaExpressionSemantic>,
    /// Stage status.
    pub status: ExpressionRecoveryStatus,
    /// Findings of this stage.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// Stage entry point (§18).
pub trait ExpressionRecoveryEngine {
    /// Recovers the expression graph of one method.
    fn recover(
        &self,
        request: ExpressionRecoveryRequest<'_>,
    ) -> RecoveryOutcome<ExpressionRecoveryResult>;
}

/// The V1 engine.
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultExpressionRecovery;

impl ExpressionRecoveryEngine for DefaultExpressionRecovery {
    fn recover(
        &self,
        request: ExpressionRecoveryRequest<'_>,
    ) -> RecoveryOutcome<ExpressionRecoveryResult> {
        recover_expressions(request)
    }
}

// ---------------------------------------------------------------------------
// Resolution plan (§7, §8)
// ---------------------------------------------------------------------------

/// Operand source of a pending expression node.
#[derive(Debug, Clone)]
enum Child {
    /// Explained by one SSA value.
    Ssa(u32),
    /// A syntax node the JVM has no value for (§6.3: one expression may
    /// explain several SSA values, and Java sometimes spells more nodes
    /// than the IR has).
    Added(AddedSpec),
}

impl Child {
    /// SSA values this child must see resolved before it can be built.
    fn dependencies(&self) -> Vec<u32> {
        match self {
            Self::Ssa(value) => vec![*value],
            Self::Added(spec) => spec.dependencies(),
        }
    }
}

/// One node the recovery adds, keyed by the SSA value it was derived
/// from plus an ordinal inside that derivation.
#[derive(Debug, Clone)]
enum AddedSpec {
    /// The variable a local store writes (`x` in `x = 1`).
    LocalTarget {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Slot the variable lives in.
        slot: u16,
        /// Bytecode offset of the store, used to reach the debug range that
        /// starts just after it (§8.10).
        offset: u32,
    },
    /// `receiver.name`, the target of a `putfield`.
    FieldTarget {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Receiver SSA value.
        receiver: u32,
        /// Field name.
        name: String,
        /// Declaring type.
        owner: Option<JavaTypeRef>,
    },
    /// `Owner.name`, the target of a `putstatic`.
    StaticFieldTarget {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Field name.
        name: String,
        /// Declaring type.
        owner: Option<JavaTypeRef>,
    },
    /// `array[index]`, the target of an element store.
    ArrayTarget {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Array SSA value.
        array: u32,
        /// Index SSA value.
        index: u32,
    },
    /// A text segment of a recognized concatenation recipe (§13).
    TextSegment {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Segment content.
        text: String,
    },
    /// The constant delta of an `iinc` written as a compound
    /// assignment (§15.1).
    NumberSegment {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Delta value.
        value: i64,
    },
    /// The `null` a reference test against an implicit null compares to
    /// (§8.3: `ifnull` pops one value and the second side is not in the
    /// IR).
    NullLiteral {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
    },
    /// The condition of a recovered ternary, rebuilt from the branch
    /// opcode (§8.3: the IR does not carry the relation the source wrote).
    Guard {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Relation the branch tests.
        guard: GuardCondition,
    },
    /// `true`/`false` stored into a `boolean` field (descriptor `Z`).
    /// The JVM folds `boolean` into `int` (JVMS 2.3.6) so `iconst_0`/`iconst_1`
    /// reaches the SSA as `Int(0)`/`Int(1)`; recovery must render `false`/`true`.
    BoolLiteral {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Boolean value.
        value: bool,
    },
    /// An explicit narrowing cast `(byte)`/`(short)`/`(char)` wrapping an SSA
    /// value passed to a method parameter whose descriptor is `B`/`S`/`C`.
    CastArg {
        /// Ordinal inside the owning value's derivation.
        ordinal: u32,
        /// Target primitive type.
        target: JavaTypeRef,
        /// SSA value being cast.
        operand: u32,
    },
}

impl AddedSpec {
    /// SSA values the added node reads.
    fn dependencies(&self) -> Vec<u32> {
        match self {
            Self::FieldTarget { receiver, .. } => vec![*receiver],
            Self::ArrayTarget { array, index, .. } => vec![*array, *index],
            Self::Guard { guard, .. } => guard.values(),
            Self::CastArg { operand, .. } => vec![*operand],
            Self::LocalTarget { .. }
            | Self::StaticFieldTarget { .. }
            | Self::TextSegment { .. }
            | Self::NumberSegment { .. }
            | Self::NullLiteral { .. }
            | Self::BoolLiteral { .. } => Vec::new(),
        }
    }

    /// Ordinal used for the node identity.
    fn ordinal(&self) -> u32 {
        match self {
            Self::LocalTarget { ordinal, .. }
            | Self::FieldTarget { ordinal, .. }
            | Self::StaticFieldTarget { ordinal, .. }
            | Self::ArrayTarget { ordinal, .. }
            | Self::TextSegment { ordinal, .. }
            | Self::NumberSegment { ordinal, .. }
            | Self::NullLiteral { ordinal, .. }
            | Self::BoolLiteral { ordinal, .. }
            | Self::CastArg { ordinal, .. }
            | Self::Guard { ordinal, .. } => *ordinal,
        }
    }
}

/// How a node is spelled once its children are resolved.
#[derive(Debug, Clone)]
enum Spec {
    /// A node whose syntax carries no operand references.
    Plain(JavaExpressionKind),
    /// `left op right` (§8.2, §8.3).
    Binary {
        /// Operator.
        operator: JavaOperator,
        /// Left operand, evaluated first (§11.1).
        left: Child,
        /// Right operand.
        right: Child,
    },
    /// Prefix or postfix unary operator (§8.2, §15.1).
    Unary {
        /// Operator.
        operator: JavaOperator,
        /// Operand.
        operand: Child,
    },
    /// A primitive or reference conversion (§9).
    Cast {
        /// Converted type.
        target: JavaTypeRef,
        /// Whether Java spells the conversion with a cast (§9.4).
        explicit: bool,
        /// Converted operand.
        operand: Child,
    },
    /// `operand instanceof T` (§8.9).
    InstanceOf {
        /// Tested type, from the bytecode operand (JRX-M4-003 §8.9).
        tested: JavaTypeRef,
        /// Tested operand.
        operand: Child,
    },
    /// Field selection (§8.5).
    Field {
        /// Field name.
        name: String,
        /// Declaring type.
        owner: Option<JavaTypeRef>,
        /// Whether the selection is spelled `super.name`.
        is_super: bool,
        /// Receiver, `None` for static accesses and implicit `this`.
        target: Option<Child>,
    },
    /// `array[index]` (§8.6).
    ArrayAccess {
        /// Array operand.
        array: Child,
        /// Index operand.
        index: Child,
    },
    /// A method or constructor call (§8.7, §8.8).
    Invoke(InvokeSpec),
    /// `qualifier::name` (§14.4): the method reference a lambda site names.
    MethodRef {
        /// Referenced method (`new` for a constructor reference).
        method: JavaMethodReference,
        /// Captured receiver of a bound reference; `None` qualifies by owner.
        qualifier: Option<Child>,
    },
    /// `new T(args)` (§8.8): `new` paired with its `<init>`.
    NewObject {
        /// Created type.
        created: JavaTypeRef,
        /// Constructor arguments in descriptor order.
        arguments: Vec<Child>,
    },
    /// Array creation (§8.6, table 8.6 rows).
    NewArray {
        /// Created array type.
        created: JavaTypeRef,
        /// Dimension expressions in source order.
        dimensions: Vec<Child>,
    },
    /// `target = value` (§8.4, §8.5, §8.6 stores).
    Assignment {
        /// Left-hand side.
        target: Child,
        /// Right-hand side, evaluated after the target (§11.1).
        value: Child,
    },
    /// `target op= value` (the `iinc` spelling of §15.1).
    Compound {
        /// Compound operator (`+=`, `-=`).
        operator: JavaOperator,
        /// Left-hand side.
        target: Child,
        /// Increment amount.
        value: Child,
    },
    /// `condition ? then_value : else_value` (§12.2).
    Conditional {
        /// Guard, evaluated first.
        condition: Child,
        /// Value on the true edge.
        then_value: Child,
        /// Value on the false edge.
        else_value: Child,
    },
    /// `a && b && c`, the operands of a proven short-circuit chain (§9).
    /// Committed as a left-nested chain, the shape Java parses it as.
    Chain {
        /// `LogicalAnd` or `LogicalOr`, decided by the constant the chain
        /// leaves to (§9.3).
        operator: JavaOperator,
        /// One child per operand, in evaluation order.
        parts: Vec<Child>,
    },
    /// Recognized string concatenation, parts in evaluation order
    /// (§13.1). Committed as a left-nested `+` chain.
    Concat {
        /// Parts; the first is never an empty builder.
        parts: Vec<Child>,
    },
    /// Residual node: operands kept, Java shape not established (§16.3).
    Residual {
        /// Capability boundary or missing information.
        reason: String,
        /// Operands in IR order.
        operands: Vec<Child>,
    },
}

/// Invocation details of a [`Spec::Invoke`].
#[derive(Debug, Clone)]
struct InvokeSpec {
    /// Resolved target.
    method: JavaMethodReference,
    /// JVM flavour.
    invocation_kind: InvocationKind,
    /// Java surface form decided here (§8.7).
    surface: InvocationSurface,
    /// Receiver, dropped for `super(...)`/`this(...)`/static calls.
    receiver: Option<Child>,
    /// Arguments in descriptor order (§11.1: left to right).
    arguments: Vec<Child>,
    /// Whether this is an `<init>` call not paired with a `new`.
    constructor: bool,
}

/// What one SSA value contributes to the graph.
#[derive(Debug, Clone)]
enum Build {
    /// A node built from this spec. The spec lives behind a pointer so
    /// that the alias case — the common shape for widening conversions
    /// and foldings — stays a machine word instead of a whole plan.
    Node(Box<Spec>),
    /// No node: the value is explained by the node of `target` (§6.3).
    /// Used by widening conversions and by the `new`/`<init>` and builder
    /// foldings of §8.8 and §13.1.
    Alias {
        /// SSA value whose node explains this one.
        target: u32,
    },
}

/// One planned value: what to build plus what it costs the status.
#[derive(Debug, Clone)]
struct Plan {
    /// Node or alias to publish.
    build: Build,
    /// Status of the node (ignored for aliases).
    status: SemanticNodeStatus,
    /// Local uncertainty recorded on the node.
    uncertainty: Option<SemanticUncertainty>,
    /// Finding contributed by this value.
    finding: Option<Finding>,
    /// SSA values the plan must see resolved without becoming operands
    /// of the node itself (§7.4: a `Phi` keeps its inputs unexpanded, yet
    /// the values feeding it still need their own expressions).
    phi_incoming: Vec<u32>,
    /// The node is an intentional hand-off to a later stage (§7.4 merges,
    /// JRX-M4-006 handler parameters), so it does not degrade this
    /// stage's status even though the node itself is only `Partial`.
    /// The hand-off stays visible in the graph, never laundered: the
    /// node keeps its uncertainty and its `Partial` status, and only the
    /// *stage* aggregate ignores it (frozen plan decision 2 forbids
    /// promoting a recovered result, not reporting a designed deferral).
    deferred: bool,
}

/// Severity-tagged stage finding produced while planning a value.
#[derive(Debug, Clone)]
struct Finding {
    /// Diagnostic code (`CV-RCV-EXPR-*`).
    code: &'static str,
    /// Finding message.
    message: String,
    /// Severity ladder of the finding.
    level: FindingLevel,
}

/// Severity of a stage finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindingLevel {
    /// Informational: a policy applied, nothing wrong.
    Info,
    /// Warning: partial or approximate result.
    Warning,
    /// Error: the value could not be represented.
    Error,
}

impl Plan {
    /// SSA values that must be resolved before this plan commits.
    fn dependencies(&self) -> Vec<u32> {
        let mut out = match &self.build {
            Build::Alias { target } => vec![*target],
            Build::Node(spec) => spec.dependencies(),
        };
        out.extend(self.phi_incoming.iter().copied());
        out
    }

    /// A complete node with the given spec.
    fn node(spec: Spec) -> Self {
        Self {
            build: Build::Node(Box::new(spec)),
            status: SemanticNodeStatus::Complete,
            uncertainty: None,
            finding: None,
            phi_incoming: Vec::new(),
            deferred: false,
        }
    }

    /// A node handed to a later stage: `Partial` locally, deferred for
    /// the stage aggregate (§7.4).
    fn deferred_node(
        spec: Spec,
        reason: UncertaintyReason,
        message: String,
        phi_incoming: Vec<u32>,
    ) -> Self {
        Self {
            build: Build::Node(Box::new(spec)),
            status: SemanticNodeStatus::Partial,
            uncertainty: Some(SemanticUncertainty::new(
                reason,
                message.clone(),
                Vec::new(),
            )),
            finding: Some(Finding {
                code: codes::RCV_EXPR_001,
                message,
                level: FindingLevel::Info,
            }),
            phi_incoming,
            deferred: true,
        }
    }

    /// A residual node: `Partial` unless the reason is a capability
    /// boundary, which keeps the node `Unsupported`.
    fn residual(
        spec: Spec,
        reason: UncertaintyReason,
        message: String,
        code: &'static str,
    ) -> Self {
        let status = if reason.is_capability_boundary() {
            SemanticNodeStatus::Unsupported
        } else {
            SemanticNodeStatus::Partial
        };
        Self {
            build: Build::Node(Box::new(spec)),
            status,
            uncertainty: Some(SemanticUncertainty::new(
                reason,
                message.clone(),
                Vec::new(),
            )),
            finding: Some(Finding {
                code,
                message,
                level: FindingLevel::Warning,
            }),
            phi_incoming: Vec::new(),
            deferred: false,
        }
    }

    /// An inference-based but complete node (§16.2 rule 3).
    fn approximate(spec: Spec, reason: UncertaintyReason, message: String) -> Self {
        Self {
            build: Build::Node(Box::new(spec)),
            status: SemanticNodeStatus::Approximate,
            uncertainty: Some(SemanticUncertainty::new(reason, message, Vec::new())),
            finding: None,
            phi_incoming: Vec::new(),
            deferred: false,
        }
    }

    /// An alias binding.
    fn alias(target: u32) -> Self {
        Self {
            build: Build::Alias { target },
            status: SemanticNodeStatus::Complete,
            uncertainty: None,
            finding: None,
            phi_incoming: Vec::new(),
            deferred: false,
        }
    }

    /// An alias justified by inference: the conversion exists in the
    /// bytecode but Java does not spell it (§9.5: boxing and unboxing
    /// are invisible in the source, so the operand alone is the truth).
    fn alias_approximate(target: u32, reason: UncertaintyReason, message: String) -> Self {
        Self {
            build: Build::Alias { target },
            status: SemanticNodeStatus::Approximate,
            uncertainty: Some(SemanticUncertainty::new(
                reason,
                message.clone(),
                Vec::new(),
            )),
            finding: Some(Finding {
                code: codes::RCV_EXPR_006,
                message,
                level: FindingLevel::Info,
            }),
            phi_incoming: Vec::new(),
            deferred: false,
        }
    }

    /// A plan that keeps its node `Approximate` while the *diagnostic*
    /// explains which capability boundary was hit (§14.6).
    fn capability(
        spec: Spec,
        status: SemanticNodeStatus,
        reason: UncertaintyReason,
        message: String,
        code: &'static str,
        level: FindingLevel,
    ) -> Self {
        Self {
            build: Build::Node(Box::new(spec)),
            status,
            uncertainty: Some(SemanticUncertainty::new(
                reason,
                message.clone(),
                Vec::new(),
            )),
            finding: Some(Finding {
                code,
                message,
                level,
            }),
            phi_incoming: Vec::new(),
            deferred: false,
        }
    }
}

impl Spec {
    /// SSA values this spec reads, in dependency order.
    fn dependencies(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut push = |child: &Child| out.extend(child.dependencies());
        match self {
            Self::Plain(_) => {}
            Self::MethodRef { qualifier, .. } => {
                if let Some(qualifier) = qualifier {
                    push(qualifier);
                }
            }
            Self::Binary { left, right, .. }
            | Self::Assignment {
                target: left,
                value: right,
            } => {
                push(left);
                push(right);
            }
            Self::Unary { operand, .. } | Self::InstanceOf { operand, .. } => push(operand),
            Self::Cast { operand, .. } => push(operand),
            Self::Compound { target, value, .. } => {
                push(target);
                push(value);
            }
            Self::Conditional {
                condition,
                then_value,
                else_value,
            } => {
                push(condition);
                push(then_value);
                push(else_value);
            }
            // §9.1: every operand of the chain is a value the branch consumed,
            // so all of them have to be resolved before the chain can build.
            Self::Chain { parts, .. } => {
                for part in parts {
                    push(part);
                }
            }
            Self::ArrayAccess { array, index } => {
                push(array);
                push(index);
            }
            Self::Field { target, .. } => {
                if let Some(target) = target {
                    push(target);
                }
            }
            Self::Invoke(inner) => {
                if let Some(receiver) = &inner.receiver {
                    push(receiver);
                }
                for argument in &inner.arguments {
                    push(argument);
                }
            }
            Self::NewObject { arguments, .. }
            | Self::NewArray {
                dimensions: arguments,
                ..
            } => {
                for argument in arguments {
                    push(argument);
                }
            }
            Self::Concat { parts } => {
                for part in parts {
                    push(part);
                }
            }
            Self::Residual { operands, .. } => {
                for operand in operands {
                    push(operand);
                }
            }
        }
        out
    }
}

// ---------------------------------------------------------------------------
// Folding pre-pass (§8.8, §13.1)
// ---------------------------------------------------------------------------

/// Values folded into another value's node, discovered before resolution.
///
/// Both foldings are *identity* facts, not rewrites of semantics: `new T`
/// followed by its `<init>` is one Java expression (JRX-M4-003 §8.8), and
/// a StringBuilder chain that provably cannot escape is one concatenation
/// (JRX-M4-003 §13.1). The pre-pass runs over the def-use index alone, so
/// a value that is stored, passed or read anywhere else is never folded.
#[derive(Debug, Default)]
struct Folds {
    /// Value → node-owning anchor value.
    aliases: BTreeMap<u32, u32>,
    /// `toString` value → concatenation parts in evaluation order.
    concatenations: BTreeMap<u32, Vec<Child>>,
    /// Concatenation parts whose `append` formal is declared `char`, mapped to
    /// the code point the bytecode loaded as an int (§8.9, §13.1).
    char_arguments: BTreeMap<u32, u32>,
}

/// Builder types whose append/toString chain javac emits for `+`.
const STRING_BUILDERS: [&str; 2] = [STRING_BUILDER, STRING_BUFFER];

impl Folds {
    /// Discovers the foldings available for one method.
    fn discover(
        ssa: &SsaFunction,
        def_use: &DefUseInfo,
        options: &ExpressionRecoveryOptions,
    ) -> Self {
        let mut folds = Self::default();
        // §13.1 runs first: a builder chain claims the `new` and `<init>`
        // values it starts from, so the plain `new T(...)` folding of
        // §8.8 must not hand those values a node of their own afterwards.
        if options.allow_string_concat_recovery {
            for value in &ssa.values {
                let mut chars = BTreeMap::new();
                let Some(parts) = concatenation_parts(ssa, def_use, value, &mut chars) else {
                    continue;
                };
                let Some(members) = chain_members(ssa, def_use, value) else {
                    continue;
                };
                for member in members {
                    if member == value.id.0 {
                        continue;
                    }
                    folds.aliases.insert(member, value.id.0);
                }
                folds.concatenations.insert(value.id.0, parts);
                // Only a chain that folded completely may rename its parts;
                // a chain rejected later keeps its int constants untouched.
                folds.char_arguments.extend(chars);
            }
        }
        // §8.8: `new` paired with the `<init>` that consumes it.
        for value in &ssa.values {
            let IrOperation::Call { kind, site, inputs } = &value.operation else {
                continue;
            };
            if *kind != InvokeKind::Special || site.name != "<init>" || inputs.is_empty() {
                continue;
            }
            let Some(receiver) = ssa.value(inputs[0]) else {
                continue;
            };
            if !matches!(receiver.operation, IrOperation::ObjectCreation { .. }) {
                continue;
            }
            // `<init>` returns void, so its own value is never read: the
            // object reference continues as the receiver value (M3 keeps
            // that identity, which is what makes this pairing decidable).
            // The pairing is therefore anchored on the `<init>` value and
            // `new` becomes an alias of it, never the other way round.
            if def_use.use_count(value.id) != 0 {
                continue;
            }
            folds.aliases.entry(receiver.id.0).or_insert(value.id.0);
        }
        folds
    }

    /// Node-owning anchor of one folded value, when it is folded.
    fn anchor(&self, value: u32) -> Option<u32> {
        self.aliases.get(&value).copied()
    }
}

/// The SSA values a recognized builder chain consumes, so none of them
/// may survive as a separate expression (§13.1 requirement 6).
fn chain_members(ssa: &SsaFunction, def_use: &DefUseInfo, anchor: &IrValue) -> Option<Vec<u32>> {
    let IrOperation::Call { inputs, .. } = &anchor.operation else {
        return None;
    };
    let mut current = inputs.first().copied()?.0;
    let mut members = vec![anchor.id.0];
    loop {
        let value = ssa.value(ValueId(current))?;
        match &value.operation {
            IrOperation::Call { kind, site, inputs } => {
                if *kind != InvokeKind::Virtual
                    || site.name != "append"
                    || !site
                        .owner
                        .as_deref()
                        .is_some_and(|owner| STRING_BUILDERS.contains(&owner))
                {
                    return Some(members);
                }
                members.push(current);
                current = inputs.first().copied()?.0;
            }
            IrOperation::ObjectCreation { .. } => {
                members.push(current);
                // The allocation's own `<init>` belongs to the chain too.
                members.extend(initializer_of(ssa, def_use, current));
                return Some(members);
            }
            _ => return Some(members),
        }
    }
}

/// The `<init>` value initializing one freshly created object.
///
/// `def_use` names every consumer of the creation value and only one of
/// them can be the constructor call, so this is a lookup and not a guess.
fn initializer_of(ssa: &SsaFunction, def_use: &DefUseInfo, created: u32) -> Option<u32> {
    def_use
        .uses_of(ValueId(created))
        .iter()
        .filter_map(|site| {
            let consumer = ssa.value(site.user)?;
            let IrOperation::Call {
                kind, site: method, ..
            } = &consumer.operation
            else {
                return None;
            };
            (*kind == InvokeKind::Special && method.name == "<init>").then_some(consumer.id.0)
        })
        .next()
}

/// Recognizes one `toString()` that closes an escaping-free builder
/// chain and returns the concatenation parts (§13.1 requirements 1–5).
fn concatenation_parts(
    ssa: &SsaFunction,
    def_use: &DefUseInfo,
    value: &IrValue,
    chars: &mut BTreeMap<u32, u32>,
) -> Option<Vec<Child>> {
    let IrOperation::Call { kind, site, inputs } = &value.operation else {
        return None;
    };
    if *kind != InvokeKind::Virtual
        || site.name != "toString"
        || !site.parameters.is_empty()
        || inputs.len() != 1
        || !site
            .owner
            .as_deref()
            .is_some_and(|owner| STRING_BUILDERS.contains(&owner))
    {
        return None;
    }
    let mut parts: Vec<Child> = Vec::new();
    let mut current = inputs[0].0;
    loop {
        let producer = ssa.value(ValueId(current))?;
        match &producer.operation {
            IrOperation::Call { kind, site, inputs } => {
                // Requirement 2: every link is a one-argument `append`
                // whose result feeds straight into the next link. Any
                // other use would make the builder observable. Requirement
                // 3: no link may be shared, hence the use count of one.
                if *kind != InvokeKind::Virtual
                    || site.name != "append"
                    || inputs.len() != 2
                    || !site
                        .owner
                        .as_deref()
                        .is_some_and(|owner| STRING_BUILDERS.contains(&owner))
                    || def_use.use_count(ValueId(current)) != 1
                {
                    return None;
                }
                parts.push(Child::Ssa(inputs[1].0));
                // `append` is overloaded on every primitive, and the verifier
                // type of `char` is `int`, so only the descriptor separates
                // `append('}')` from `append(125)`. Record the code point so the
                // constant can be spelled as the character it was (§8.9).
                if site.descriptor.starts_with("(C)")
                    && let Some(argument) = ssa.value(inputs[1])
                    && let IrOperation::Constant(IrConstant::Int(code)) = &argument.operation
                    && let Some(0..=0x10_FFFF) = u32::try_from(*code).ok()
                {
                    chars.insert(inputs[1].0, *code as u32);
                }
                current = inputs[0].0;
            }
            IrOperation::ObjectCreation { .. } => {
                // Requirement 1: the builder itself must not be
                // observable, so the creation is used exactly twice — by
                // its `<init>` and by the first `append`.
                if def_use.use_count(ValueId(current)) != 2 {
                    return None;
                }
                let anchor = initializer_of(ssa, def_use, current)?;
                let initializer = ssa.value(ValueId(anchor))?;
                let IrOperation::Call {
                    kind, site, inputs, ..
                } = &initializer.operation
                else {
                    return None;
                };
                if *kind != InvokeKind::Special
                    || site.name != "<init>"
                    || inputs.first().copied()?.0 != current
                {
                    return None;
                }
                match site.parameters.len() {
                    0 => {}
                    1 => {
                        // `new StringBuilder(init)` seeds the content;
                        // `new StringBuilder(capacity)` does not, and a
                        // capacity argument must never become a segment.
                        if !is_string_type(&site.parameters[0]) {
                            return None;
                        }
                        parts.push(Child::Ssa(inputs[1].0));
                    }
                    _ => return None,
                }
                break;
            }
            _ => return None,
        }
    }
    parts.reverse();
    if parts.is_empty() {
        // `new StringBuilder().toString()` is already valid Java; there
        // is no shorter equivalent expression to invent (§1.11).
        return None;
    }
    Some(parts)
}

/// Whether one verification type is `java.lang.String`.
fn is_string_type(value: &VerificationType) -> bool {
    matches!(
        value,
        VerificationType::Object(object)
            if matches!(&object.class_type, ReferenceClassType::Class(name)
                if name == "java/lang/String")
    )
}

// ---------------------------------------------------------------------------
// Conditional (ternary) pre-pass (§12)
// ---------------------------------------------------------------------------

/// One proven ternary: the `Phi` value merged at a diamond, plus the
/// three values the Java expression reads (§12.2).
#[derive(Debug, Clone, PartialEq, Eq)]
struct TernaryFact {
    /// Phi value the ternary explains.
    phi: u32,
    /// Guard, rebuilt from the branch opcode (§8.3).
    guard: GuardCondition,
    /// Value produced on the true edge.
    then_value: u32,
    /// Value produced on the false edge.
    else_value: u32,
}

/// One proven short-circuit chain (§9): the merge value of a run of branches
/// that all leave to the *same* `iconst_0`/`iconst_1` block, so the merge has
/// one arm per chain rather than one arm per branch.
///
/// `a && b` compiles to two conditional jumps into one false-block and one
/// shared true-block, so no single branch is a diamond: reading the merge as a
/// ternary sees only the innermost test and loses the outer ones, which is a
/// value that compiles and reads wrong (`return b;`). The chain is what the
/// source wrote, and the branches it explains stop being statements.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChainFact {
    /// Phi value the chain explains.
    phi: u32,
    /// `LogicalAnd` when the chain leaves to the `0` block, `LogicalOr` when it
    /// leaves to the `1` block (§9.3: never a guess).
    operator: JavaOperator,
    /// One guard per chain operand, in evaluation order (§9.1).
    guards: Vec<GuardCondition>,
    /// Blocks whose branch the chain subsumes.
    blocks: Vec<u32>,
}

/// The condition one conditional branch tests, spelled the way Java
/// spells it (§8.3).
///
/// The IR keeps the *values* a branch consumes but not the *relation*
/// (`0x99..=0xa6` all lift into one `Branch` terminator), so the phi's
/// incoming values alone cannot produce a ternary: `flag ? a : b` and
/// `x != 0 ? a : b` are different Java, and the difference survives only
/// in the branch opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardCondition {
    /// `flag`, or `!flag` when `negated`: the tested value is a proven
    /// Java `boolean`, so the JVM's compare-against-zero *is* truth.
    Truth {
        /// The boolean value.
        value: u32,
        /// Whether the branch takes the `false` reading (`ifeq`).
        negated: bool,
    },
    /// `x op 0`: a numeric value tested against an implicit zero.
    AgainstZero {
        /// Relation operator the opcode carries.
        operator: JavaOperator,
        /// The numeric value.
        value: u32,
    },
    /// `ref op null`: the single-operand form of `ifnull`/`ifnonnull`.
    AgainstNull {
        /// Relation operator the opcode carries.
        operator: JavaOperator,
        /// The reference value.
        value: u32,
    },
    /// `left op right`: the two-operand form of `if_icmp*`/`if_acmp*`.
    Relation {
        /// Relation operator the opcode carries.
        operator: JavaOperator,
        /// Left operand, evaluated first: the IR lists the popped values
        /// in push order, so the first is the source's left side.
        left: u32,
        /// Right operand.
        right: u32,
    },
}

impl GuardCondition {
    /// The SSA values the guard reads, in Java evaluation order.
    fn values(&self) -> Vec<u32> {
        match *self {
            Self::Truth { value, .. }
            | Self::AgainstZero { value, .. }
            | Self::AgainstNull { value, .. } => vec![value],
            Self::Relation { left, right, .. } => vec![left, right],
        }
    }
}

/// The relation a branch opcode carries, before the operand count and
/// the value's evidence decide which of the three Java forms it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BranchRelation {
    /// `ifeq`/`ifne`: truth or falsity of the tested value.
    Truth {
        /// Whether the taken edge is the `false` reading (`ifeq`).
        negated: bool,
    },
    /// `iflt`/`ifge`/`ifle`/`ifgt`: an ordering against zero.
    Zero(JavaOperator),
    /// `ifnull`/`ifnonnull`: an equality against `null`.
    Null(JavaOperator),
    /// `if_icmp*`/`if_acmp*`: an ordering between two values.
    Pair(JavaOperator),
}

/// What the input proves about one value being a Java `boolean` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BooleanEvidence {
    /// Proven `boolean`: `ifeq`/`ifne` mean `!flag` / `flag`.
    Boolean,
    /// Proven a numeric value that is not `boolean`: the same opcodes
    /// mean `== 0` / `!= 0`.
    NotBoolean,
    /// The result of a `lcmp`/`fcmp*`/`dcmp*`, whose operands belong to a
    /// comparison the source wrote as one operator; §8.3 defers that
    /// rather than re-deriving it here.
    Comparison,
    /// Nothing decides. Guessing between the two readings can emit
    /// source that does not compile, so the merge goes to control flow.
    Unknown,
}

/// Ternary decisions of the pre-pass (§12.4).
#[derive(Debug, Default)]
struct Ternaries {
    /// Phi value → proven ternary.
    recovered: BTreeMap<u32, TernaryFact>,
    /// Phi value → proven short-circuit chain (§9). Checked before
    /// [`Ternaries::recovered`]: a chain's innermost branch also reads as a
    /// ternary, and the chain is the wider truth.
    chains: BTreeMap<u32, ChainFact>,
    /// Blocks whose branch test became a value, so the structure that tested
    /// it carries no statement any more (§9.4).
    subsumed: BTreeSet<u32>,
    /// Values a minted guard reads (§8.3). The SSA pass copy-propagates the
    /// local read a branch tested into the value stored there, and def-use
    /// cannot see that the test still reads it, so §5.3 would drop the read as
    /// unobservable while the guard is asking for it by name.
    guard_reads: BTreeSet<u32>,
    /// Branches that looked like a ternary but failed a premise, so the
    /// control-flow stage gets them (§12.3).
    deferred: Vec<DeferredConditional>,
}

/// Values one purity scan may visit before it gives up (§12.1 premise 4).
const PURE_SCAN_LIMIT: usize = 64;

impl Ternaries {
    /// Finds the diamonds whose guard and both arms are unobservable.
    ///
    /// The join block comes from the dominance frontier over *normal*
    /// edges, which is exactly the merge an `if`/`else` expression
    /// produces; an exception edge into the join would make the merge a
    /// `try`/`catch` join instead, and that is not a ternary.
    fn discover(input: &MethodSemanticInput, ssa: &SsaFunction) -> Self {
        let mut found = Self::default();
        let Some(dominance) = input.dominance.as_ref() else {
            return found;
        };
        found.discover_chains(input, ssa);
        for block in &ssa.blocks {
            let IrTerminator::Branch {
                condition,
                target,
                fall_through,
            } = &block.terminator
            else {
                continue;
            };
            let (target, fall_through) = (*target, *fall_through);
            // The SSA pass may have stepped over the local read the branch
            // tested, and the guard is spelled from that read when it is
            // still here (§12.1 read with §9.3).
            let values: Vec<u32> = condition
                .iter()
                .map(|value| condition_local_read(ssa, block, value.0).unwrap_or(value.0))
                .collect();
            // Premise 1: the two edges of the branch meet again at
            // exactly one block, and that block is not one of the arms.
            let Some(merge) = ternary_join(dominance, block.id, target, fall_through) else {
                continue;
            };
            let Some(merge_block) = ssa.blocks.iter().find(|b| b.id == merge) else {
                continue;
            };
            let offset = block_offset(input, block).unwrap_or(u32::MAX);
            for phi_id in &merge_block.phis {
                if found.recovered.contains_key(&phi_id.0) || found.chains.contains_key(&phi_id.0) {
                    continue;
                }
                let Some(phi) = ssa.value(*phi_id) else {
                    continue;
                };
                let IrOperation::Phi { incoming } = &phi.operation else {
                    continue;
                };
                // Premise 1 again, at value level: the merge value comes
                // from exactly the two edges of this branch, and from
                // nothing else.
                if incoming.len() != 2 {
                    continue;
                }
                let true_arm = incoming
                    .iter()
                    .find(|(pred, _)| *pred == target)
                    .map(|(_, value)| value.0);
                let false_arm = incoming
                    .iter()
                    .find(|(pred, _)| *pred == fall_through)
                    .map(|(_, value)| value.0);
                let (Some(then_value), Some(else_value)) = (true_arm, false_arm) else {
                    continue;
                };
                // §12.1 premise 3 asked of the arms rather than the guard: the
                // merge carries the definition the SSA pass resolved the arm's
                // read to, and a definition made in a dominating block is a
                // value the fold would copy instead of moving - the statement
                // that produced it stays published and the call is written
                // twice. Where the arm block reads a local back and that read
                // is what the merge carries, the read is the arm the source
                // wrote (§9.3).
                let then_read = arm_local_read(ssa, target, then_value);
                let else_read = arm_local_read(ssa, fall_through, else_value);
                let (then_value, else_value) = (
                    then_read.unwrap_or(then_value),
                    else_read.unwrap_or(else_value),
                );
                // Premise 2: the guard dominates both paths already, so
                // it only has to be free of effects; premise 3: an arm may
                // carry an effect only when the fold moves it instead of
                // copying or dropping anything (§9.2); premise 4: neither arm
                // may itself be a merge (that is control flow, §12.1).
                let pure = arms_and_guard_fold(
                    input,
                    ssa,
                    &values,
                    then_value,
                    else_value,
                    target,
                    fall_through,
                );
                if !pure {
                    found.deferred.push(DeferredConditional {
                        block: offset,
                        bytecode_offset: offset,
                        condition_values: values.clone(),
                        reason: "a ternary arm or the guard is not provably free \
                                  of side effects"
                            .to_string(),
                    });
                    continue;
                }
                // Premise 5 (§8.3): the guard has to be writable as a
                // Java boolean expression. The opcode carries the
                // relation, and `ifeq`/`ifne` additionally need to know
                // whether what they test is a `boolean`.
                let Some((guard, falls_through)) = guard_condition(input, ssa, offset, &values)
                else {
                    found.deferred.push(DeferredConditional {
                        block: offset,
                        bytecode_offset: offset,
                        condition_values: values.clone(),
                        reason: "the branch relation is not spellable as a Java \
                                  condition here (§8.3)"
                            .to_string(),
                    });
                    continue;
                };
                // A guard read along the edge the branch falls through to names
                // the other arm: the branch jumps over the arm its own condition
                // selects, which is why the two belong together (§8.3).
                let (then_value, else_value) = if falls_through {
                    (else_value, then_value)
                } else {
                    (then_value, else_value)
                };
                found.guard_reads.extend(guard.values());
                // A read the fold took over from the definition is consumed by
                // nothing in the SSA graph any more, and §5.3 would drop the
                // node before the ternary could name it.
                for read in then_read.into_iter().chain(else_read) {
                    found.guard_reads.insert(read);
                }
                found.recovered.insert(
                    phi_id.0,
                    TernaryFact {
                        phi: phi_id.0,
                        guard,
                        then_value,
                        else_value,
                    },
                );
                // §9.4: the branch tested the very condition the value now
                // carries, and both of its arms were pure, so the structure
                // that owns this block has no statement left to publish.
                found.subsumed.insert(block.id.0);
            }
        }
        found
    }

    /// Finds the `&&`/`||` chains of the method (§9). Runs before the ternary
    /// scan because a chain's innermost branch also reads as a ternary, and
    /// claiming the merge `Phi` first is what keeps the outer tests from
    /// being lost.
    fn discover_chains(&mut self, input: &MethodSemanticInput, ssa: &SsaFunction) {
        let Some(def_use) = input.def_use.as_ref() else {
            return;
        };
        let branches = branch_edges(input, ssa);
        for block in &ssa.blocks {
            for phi_id in &block.phis {
                let Some(phi) = ssa.value(*phi_id) else {
                    continue;
                };
                let IrOperation::Phi { incoming } = &phi.operation else {
                    continue;
                };
                if incoming.len() != 2 {
                    continue;
                }
                // The merge of a chain reads the same two constants a
                // ternary does; what makes it a chain is that one of the two
                // constant blocks is reached by more than one branch.
                let zero = incoming
                    .iter()
                    .find(|(pred, value)| constant_block(ssa, *pred, value.0, 0));
                let one = incoming
                    .iter()
                    .find(|(pred, value)| constant_block(ssa, *pred, value.0, 1));
                let (Some((zero_pred, _)), Some((one_pred, _))) = (zero, one) else {
                    continue;
                };
                // §9.3: the constant the chain leaves to decides the operator -
                // leaving to `false` is `&&`, leaving to `true` is `||`.
                for (sink, last, operator) in [
                    (*zero_pred, *one_pred, JavaOperator::LogicalAnd),
                    (*one_pred, *zero_pred, JavaOperator::LogicalOr),
                ] {
                    let Some(members) = chain_members_of(&branches, sink, last) else {
                        continue;
                    };
                    let Some(guards) =
                        chain_operands(input, ssa, def_use, &branches, &members, sink, operator)
                    else {
                        continue;
                    };
                    self.guard_reads
                        .extend(guards.iter().flat_map(|guard| guard.values()));
                    self.chains.insert(
                        phi_id.0,
                        ChainFact {
                            phi: phi_id.0,
                            operator,
                            guards,
                            blocks: members.iter().map(|block| block.0).collect(),
                        },
                    );
                    self.subsumed.extend(members.iter().map(|block| block.0));
                    break;
                }
            }
        }
    }
}

/// The block where the two edges of one branch meet again (§12.1
/// premise 1).
///
/// The frontier of a diamond's join is recorded on its *arms*: the
/// branching block dominates the join, so the join can never be in the
/// branching block's own frontier. The join is therefore the block that
/// appears in both arms' frontiers. The branching block's frontier is
/// kept as a fallback for inputs whose frontier sets differ from that
/// shape, and more than one candidate means the region is not a diamond
/// the expression stage may subsume.
fn ternary_join(
    dominance: &DominanceInfo,
    branch: BasicBlockId,
    target: BasicBlockId,
    fall_through: BasicBlockId,
) -> Option<BasicBlockId> {
    let frontier = |block: BasicBlockId| -> Vec<BasicBlockId> {
        dominance
            .frontier_normal
            .get(&block)
            .filter(|joins| joins.len() == 1)
            .map_or(Vec::new(), |joins| joins.clone())
    };
    let taken = frontier(target);
    let fallen = frontier(fall_through);
    let mut candidates: Vec<BasicBlockId> = taken
        .into_iter()
        .filter(|join| fallen.contains(join))
        .collect();
    if candidates.is_empty() {
        candidates = frontier(branch);
    }
    // A single-armed `if` reaches its join straight from the branch, so
    // one of the edges *is* the join; the unchanged value on that edge is
    // not an arm of a ternary but the statement's own effect (§12.1).
    candidates
        .into_iter()
        .find(|join| *join != target && *join != fall_through)
}

/// One conditional branch, as the chain walk needs to see it (§9.1).
#[derive(Debug, Clone)]
struct BranchEdge {
    /// Block the jump leads to: the edge the opcode's relation is true on.
    target: BasicBlockId,
    /// Block execution reaches when the relation is false.
    fall_through: BasicBlockId,
    /// Values the terminator consumed, in Java order.
    condition: Vec<u32>,
    /// Offset of the branch instruction, which carries the relation (§8.3).
    offset: u32,
}

/// The conditional branches of the method, keyed by block (§9.1).
fn branch_edges(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
) -> BTreeMap<BasicBlockId, BranchEdge> {
    let mut out = BTreeMap::new();
    for block in &ssa.blocks {
        let IrTerminator::Branch {
            condition,
            target,
            fall_through,
        } = &block.terminator
        else {
            continue;
        };
        let Some(offset) = block_offset(input, block) else {
            continue;
        };
        out.insert(
            block.id,
            BranchEdge {
                target: *target,
                fall_through: *fall_through,
                condition: condition
                    .iter()
                    .map(|value| condition_local_read(ssa, block, value.0).unwrap_or(value.0))
                    .collect(),
                offset,
            },
        );
    }
    out
}

/// Whether one merge predecessor is the block that computes the boolean
/// constant `expected` and hands it to the merge (§9.1).
///
/// The block has to *be* the producer and carry nothing else: a constant that
/// merely survived from a dominating block would mean the predecessor is a
/// passthrough rather than a short-circuit arm, and the chain reading would be
/// a guess.
fn constant_block(ssa: &SsaFunction, pred: BasicBlockId, value: u32, expected: i32) -> bool {
    let is_constant = ssa.value(ValueId(value)).is_some_and(|producer| {
        matches!(&producer.operation, IrOperation::Constant(IrConstant::Int(code)) if *code == expected)
    });
    if !is_constant {
        return false;
    }
    ssa.blocks
        .iter()
        .find(|block| block.id == pred)
        .is_some_and(|block| block.operations.len() == 1 && block.operations[0].0 == value)
}

/// The blocks of one short-circuit chain, in evaluation order (§9.1).
///
/// Every member leaves the chain to `sink` and continues either to the next
/// member or - for the last one - to the opposite constant block `last`. Being a
/// single path is what makes the reading unambiguous: a shape where two members
/// end, or where one member is continued to twice, is an `&&` nested inside an
/// `||` and is left to the control-flow stage.
fn chain_members_of(
    branches: &BTreeMap<BasicBlockId, BranchEdge>,
    sink: BasicBlockId,
    last: BasicBlockId,
) -> Option<Vec<BasicBlockId>> {
    let mut members: Vec<BasicBlockId> = branches
        .iter()
        .filter(|(_, edge)| edge.target == sink || edge.fall_through == sink)
        .map(|(id, _)| *id)
        .collect();
    if members.len() < 2 {
        return None;
    }
    members.sort_by_key(|id| branches.get(id).map_or(0, |edge| edge.offset));
    let mut continuations: BTreeMap<BasicBlockId, BasicBlockId> = BTreeMap::new();
    let mut entered: BTreeSet<BasicBlockId> = BTreeSet::new();
    for id in &members {
        let edge = branches.get(id)?;
        let continuation = if edge.target == sink {
            edge.fall_through
        } else {
            edge.target
        };
        if continuation != last {
            if !members.contains(&continuation) || !entered.insert(continuation) {
                return None;
            }
            continuations.insert(*id, continuation);
        }
    }
    // The head is the member no other member continues to.
    let mut cursor = *members.iter().find(|id| !entered.contains(id))?;
    let mut order: Vec<BasicBlockId> = Vec::with_capacity(members.len());
    while !order.contains(&cursor) {
        order.push(cursor);
        match continuations.get(&cursor) {
            Some(next) => cursor = *next,
            None => break,
        }
    }
    (order.len() == members.len() && !continuations.contains_key(order.last()?)).then_some(order)
}

/// How many tests one condition chain may join. Longer than this is not source
/// a human wrote, and the walk stays bounded (§19.3).
const MAX_CHAIN_MEMBERS: usize = 6;

/// One condition chain waiting to be minted: the head block, the value its
/// added nodes hang from, the member blocks in order, the operator, and one
/// operand per member (§9.1). Named because the tuple is wide.
type MintedChain = (
    u32,
    u32,
    Vec<BasicBlockId>,
    JavaOperator,
    Vec<GuardCondition>,
);

/// The members of a condition-position `&&`/`||` chain, the block they all leave
/// to, and the operator that reading implies (§9.1).
///
/// `head` starts the chain; each next member is the previous one's
/// fall-through, because javac tests the left operand, jumps on the
/// short-circuit decision, and falls through into the right operand. So every
/// member's taken edge must reach the same block: the body for `||`, the skip
/// target for `&&`. The longest prefix that fits wins, since a chain commonly
/// precedes an unrelated `if` in its fall-through block.
fn control_chain(
    edges: &BTreeMap<BasicBlockId, BranchEdge>,
    head: BasicBlockId,
) -> Option<(Vec<BasicBlockId>, BasicBlockId, JavaOperator)> {
    let mut path: Vec<BasicBlockId> = vec![head];
    while path.len() <= MAX_CHAIN_MEMBERS {
        let next = edges.get(path.last()?)?.fall_through;
        if !edges.contains_key(&next) || path.contains(&next) {
            break;
        }
        path.push(next);
    }
    let sink = edges.get(&head)?.target;
    for len in (2..=path.len()).rev() {
        let members = &path[..len];
        let all_leave_to_sink = members[..len - 1]
            .iter()
            .all(|member| edges.get(member).is_some_and(|edge| edge.target == sink));
        if !all_leave_to_sink {
            continue;
        }
        let last = edges.get(&members[len - 1])?;
        if last.target == last.fall_through {
            continue;
        }
        // Every test jumps away from the body: the chain holds while all of
        // them do, which is `&&`. Every test jumps into the body: the first one
        // that holds decides it, which is `||` (§9.3).
        let operator = if last.target == sink {
            JavaOperator::LogicalAnd
        } else if last.fall_through == sink {
            JavaOperator::LogicalOr
        } else {
            continue;
        };
        return Some((members.to_vec(), sink, operator));
    }
    None
}

/// The operand of every chain member, spelled the way Java wrote it (§9.1).
fn chain_operands(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
    def_use: &DefUseInfo,
    branches: &BTreeMap<BasicBlockId, BranchEdge>,
    members: &[BasicBlockId],
    sink: BasicBlockId,
    operator: JavaOperator,
) -> Option<Vec<GuardCondition>> {
    let mut guards = Vec::with_capacity(members.len());
    for (index, member) in members.iter().enumerate() {
        let edge = branches.get(member)?;
        // §9.2 premise 1: nothing else may read an operand, or folding the
        // chain would duplicate an evaluation the bytecode did once.
        if !edge
            .condition
            .iter()
            .all(|value| chain_is_positionable(input, ssa, def_use, *value))
        {
            return None;
        }
        // §9.2 premise 2: a member the fold absorbs may carry nothing but its
        // test, or the statement it anchored would disappear with the branch.
        // The head keeps its own block - the sequence around it still runs
        // those statements - so it is exempt.
        if index > 0 && !block_carries_only(ssa, def_use, *member, &edge.condition) {
            return None;
        }
        let (guard, falls_through) = guard_condition(input, ssa, edge.offset, &edge.condition)?;
        // §9.1: the operand is read along the edge that leaves the chain. `&&`
        // keeps going while its operand holds, so its operand is the opposite of
        // that reading; `||` leaves as soon as its operand holds. A guard spelled
        // from the other edge of the branch inverts which of the two that is
        // (§8.3).
        let exits = if (edge.target == sink) != falls_through {
            guard
        } else {
            invert_guard_relation(guard)
        };
        guards.push(match operator {
            JavaOperator::LogicalAnd => invert_guard_relation(exits),
            _ => exits,
        });
    }
    (!guards.is_empty()).then_some(guards)
}

/// Whether a chain operand may be moved into the folded condition (§9.2).
///
/// An effect-free chain is always positionable. A chain that calls a method is
/// positionable too as long as nothing else reads the value, because the fold
/// *moves* the expression instead of copying it: `pending.isEmpty()` evaluates
/// once, at the point the branch tested it, either way.
///
/// A call whose value the source named is positionable even when several readers
/// remain, which is the third §7.5 case a value-side fold has: the call was
/// stored to a local the method writes exactly once, so every reading of that
/// value - the fold's own included - is spelled by the variable name, and no copy
/// of the call text appears anywhere. `body != null && body.length == 2` reads
/// `body` twice and `frame.getBody()` never again.
fn chain_is_positionable(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
    def_use: &DefUseInfo,
    start: u32,
) -> bool {
    let mut stack = vec![start];
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if seen.len() > PURE_SCAN_LIMIT {
            return false;
        }
        let Some(producer) = ssa.value(ValueId(id)) else {
            return false;
        };
        if operation_is_pure(&producer.operation) {
            stack.extend(
                operation_inputs(&producer.operation)
                    .iter()
                    .map(|value| value.0),
            );
            continue;
        }
        // Exactly one reader - the branch itself - or none, when the branch
        // reads a block parameter that stands for the call. Any other reader
        // keeps its own copy of the value, and two copies of a call are two
        // calls (§7.5 rows 4-6).
        match &producer.operation {
            IrOperation::Call { inputs, .. } if def_use.use_count(ValueId(id)) <= 1 => {
                stack.extend(inputs.iter().map(|value| value.0));
            }
            // The value already has a local name that no later write takes
            // away, so the fold reads the local: no call is copied (§7.5).
            // The name shields the whole subtree - the call's own operands
            // stay in the statement that defined the local, so the walk stops
            // here instead of re-proving them (a slot the catch parameter
            // reuses later is still a final local for this read).
            IrOperation::Call { .. } if stored_to_final_local(input, ssa, id) => {}
            // A merge keyed by a local slot reads as the slot's name (§7.4):
            // every write stays a statement of its own, so the guard copies
            // nothing (`return failures >= threshold;` tests the merge of the
            // conditional assignments to `threshold`).
            IrOperation::Phi { .. } if is_local_merge(ssa, id) => {}
            // A cast bound to a named local is read back by that name, exactly
            // like a call so bound: `SharedConfig sc = (SharedConfig) it.next()`
            // keeps the cast in sc's own declaration, so a guard of `sc.getTag()`
            // copies no cast text and the walk stops at the name instead of
            // re-proving the iterator chain that produced it (§7.5).
            IrOperation::Algebraic {
                opcode: 0xc0 | 0xc1,
                ..
            } if stored_to_final_local(input, ssa, id) => {}
            // `checkcast`/`instanceof` observe a type and allocate nothing; the
            // only hazard a repeat carries is a trap on a value the chain is
            // already reading (JVMS 6.5), so the walk steps through the node
            // and proves its input instead (`a instanceof Point && ((Point) a)
            // .x == 0` folds both tests, cast included).
            IrOperation::Algebraic {
                opcode: 0xc0 | 0xc1,
                inputs,
                ..
            } => stack.extend(inputs.iter().map(|value| value.0)),
            _ => return false,
        }
    }
    true
}

/// The read of the local one branch actually tested, when the SSA pass stepped
/// over it (§12.1 read with §9.3).
///
/// `int permits = counter.decrementAndGet(); return permits >= 0;` stores the
/// call and reads it back, and the SSA pass rewrites the branch operand into the
/// value that read stands for, so the terminator names the call while the
/// `LocalLoad` the source wrote sits in the block unread. A guard spelled from
/// the call repeats it where the branch tested it; spelled from the read it is
/// the name the source gave the value, which is what every later read of that
/// slot prints too (§9.3).
///
/// The write is looked up by the value it stored, so it may sit in a block
/// ahead of the branch. Two things end the search: one value reaching two
/// slots, which has no single name to read it back by, and any other write of
/// the slot before the read, which means the value the test consumed is not the
/// one the read produces. A block parameter is never the answer, because it
/// stands for the value the block entered with rather than this read.
fn condition_local_read(ssa: &SsaFunction, block: &SsaBlock, value: u32) -> Option<u32> {
    let mut slot: Option<u16> = None;
    let mut written_at: Option<u32> = None;
    for candidate in ssa
        .blocks
        .iter()
        .flat_map(|candidate| &candidate.operations)
    {
        let Some(producer) = ssa.value(*candidate) else {
            continue;
        };
        let IrOperation::LocalStore {
            index,
            value: stored,
        } = &producer.operation
        else {
            continue;
        };
        if stored.0 != value {
            continue;
        }
        if slot.is_some_and(|seen| seen != *index) {
            return None;
        }
        slot = Some(*index);
        written_at = Some(producer.source.bytecode_offset);
    }
    let slot = slot?;
    let written_at = written_at?;
    let mut read: Option<(ValueId, u32)> = None;
    for candidate in &block.operations {
        let producer = ssa.value(*candidate)?;
        let offset = producer.source.bytecode_offset;
        if matches!(&producer.operation, IrOperation::LocalLoad { index } if *index == slot)
            && offset > written_at
        {
            read = Some((*candidate, offset));
        }
    }
    let (read, read_at) = read?;
    ssa.blocks
        .iter()
        .flat_map(|candidate| &candidate.operations)
        .all(|candidate| {
            ssa.value(*candidate).is_none_or(|producer| {
                !matches!(
                    &producer.operation,
                    IrOperation::LocalStore { index, .. } | IrOperation::Increment { index, .. }
                        if *index == slot
                ) || producer.source.bytecode_offset <= written_at
                    || producer.source.bytecode_offset > read_at
            })
        })
        .then_some(read.0)
}

/// [`condition_local_read`] for one ternary arm: the read of the named local the
/// arm stands for, which the SSA pass stepped over the same way it stepped over
/// a guard's (§12.1 premise 3 read with §9.3).
///
/// The arm block is where the read has to sit: an `aload` ahead of the branch is
/// a value both arms share, and naming the arm after it would move a read out of
/// the block that made it.
fn arm_local_read(ssa: &SsaFunction, arm: BasicBlockId, value: u32) -> Option<u32> {
    let block = ssa.blocks.iter().find(|candidate| candidate.id == arm)?;
    condition_local_read(ssa, block, value)
}

/// Whether a diamond's guard and both arms may be gathered into one ternary
/// (§12.1 premises 2 to 4, read with §9.2).
///
/// A guard that calls a method folds only when the fold is known to cancel the
/// branch - both arms then carry nothing but their own value - because otherwise
/// the `if` header that survives would evaluate the call a second time.
fn arms_and_guard_fold(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
    condition: &[u32],
    then_value: u32,
    else_value: u32,
    target: BasicBlockId,
    fall_through: BasicBlockId,
) -> bool {
    let Some(def_use) = input.def_use.as_ref() else {
        // Without def-use nothing proves a value is read only here, so the
        // strict §12.1 premises hold: everything must be effect-free.
        return condition.iter().all(|value| chain_is_pure(ssa, *value))
            && chain_is_pure(ssa, then_value)
            && chain_is_pure(ssa, else_value);
    };
    let arms_carry_only_themselves = block_carries_only(ssa, def_use, target, &[then_value])
        && block_carries_only(ssa, def_use, fall_through, &[else_value]);
    condition.iter().all(|value| {
        chain_is_pure(ssa, *value)
            || (arms_carry_only_themselves && chain_is_positionable(input, ssa, def_use, *value))
    }) && arm_is_positionable(input, ssa, def_use, then_value, target)
        && arm_is_positionable(input, ssa, def_use, else_value, fall_through)
}

/// Whether one ternary arm may be moved into the folded expression (§12.1
/// premise 3, read together with §9.2).
///
/// An arm that only reads state is always positionable. An arm that calls a
/// method is positionable when nothing else reads its value and the arm block
/// holds nothing but that value: the fold then moves the call onto the edge that
/// already evaluated it, rather than copying it or losing the statement it
/// anchored. A store, an allocation or a merge stays out, because the ternary
/// cannot express one.
fn arm_is_positionable(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
    def_use: &DefUseInfo,
    arm: u32,
    from: BasicBlockId,
) -> bool {
    if chain_is_pure(ssa, arm) {
        return true;
    }
    let Some(producer) = ssa.value(ValueId(arm)) else {
        return false;
    };
    // An arm the source named is read by that name wherever the debug range
    // reaches (§7.5): the store stays a statement and the ternary reads the
    // local, so several readers of the call copy no call text.
    if matches!(&producer.operation, IrOperation::Call { .. })
        && stored_to_final_local(input, ssa, arm)
        && block_carries_only(ssa, def_use, from, &[arm])
    {
        return true;
    }
    // An array allocation is self-contained Java (`new byte[0]`): the fold
    // moves it onto the edge that already evaluated it, exactly like a call
    // nothing else reads. An `ObjectCreation` stays out - its `<init>`
    // pairing cannot travel into a ternary arm.
    let movable = matches!(
        &producer.operation,
        IrOperation::Call { .. }
            | IrOperation::Array {
                kind: ArrayOpKind::NewPrimitive { .. } | ArrayOpKind::NewReference { .. },
                ..
            }
    );
    movable
        && def_use.use_count(ValueId(arm)) <= 1
        && block_carries_only(ssa, def_use, from, &[arm])
}

/// Whether every value a block defines either feeds one of `values` or is a read
/// of state nothing else looks at (§9.2): a block that also stored a local would
/// lose that statement, and the SSA pass leaves the load a block parameter
/// replaced behind, which anchors no statement either.
///
/// "Read by nothing" only excuses an operation the block cannot have needed for
/// its own sake. `list.remove(listener)` returns a value no one reads and is
/// still a statement the source wrote, so absorbing the block that runs it while
/// its tests move into one condition would print a branch that removes nothing -
/// source that compiles and does something else.
fn block_carries_only(
    ssa: &SsaFunction,
    def_use: &DefUseInfo,
    block: BasicBlockId,
    values: &[u32],
) -> bool {
    let Some(block) = ssa.blocks.iter().find(|candidate| candidate.id == block) else {
        return false;
    };
    let mut feeds: BTreeSet<u32> = BTreeSet::new();
    let mut stack: Vec<u32> = values.to_vec();
    while let Some(id) = stack.pop() {
        if !feeds.insert(id) {
            continue;
        }
        if feeds.len() > PURE_SCAN_LIMIT {
            return false;
        }
        let Some(producer) = ssa.value(ValueId(id)) else {
            continue;
        };
        stack.extend(
            operation_inputs(&producer.operation)
                .iter()
                .map(|value| value.0),
        );
    }
    block.operations.iter().all(|value| {
        feeds.contains(&value.0)
            || (def_use.use_count(*value) == 0
                && ssa
                    .value(*value)
                    .is_some_and(|producer| operation_is_pure(&producer.operation)))
    })
}

/// The values one operation consumes, for the shapes a condition is built from
/// (§9.2). An unlisted operation contributes none, so it can never make a block
/// that holds it look like a bare test.
fn operation_inputs(operation: &IrOperation) -> &[ValueId] {
    match operation {
        IrOperation::Algebraic { inputs, .. }
        | IrOperation::Field { inputs, .. }
        | IrOperation::Array { inputs, .. }
        | IrOperation::Call { inputs, .. } => inputs,
        _ => &[],
    }
}

/// Rebuilds the condition one branch tests from its opcode (§8.3).
fn guard_condition(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
    offset: u32,
    condition: &[u32],
) -> Option<(GuardCondition, bool)> {
    let opcode = input.instruction_at(offset)?.opcode;
    let relation = branch_relation(opcode)?;
    match (relation, condition) {
        (BranchRelation::Pair(operator), [left, right]) => Some((
            GuardCondition::Relation {
                operator,
                left: *left,
                right: *right,
            },
            false,
        )),
        (BranchRelation::Truth { negated }, [value]) => {
            if let Some(guard) = comparison_guard(ssa, relation, *value) {
                return Some(guard);
            }
            match boolean_evidence(input, ssa, *value) {
                BooleanEvidence::Boolean => Some((
                    GuardCondition::Truth {
                        value: *value,
                        negated,
                    },
                    false,
                )),
                // The runtime has no boolean type: `ifeq` on an `int` is the
                // source writing `x == 0`, and writing `x` alone would not
                // compile.
                BooleanEvidence::NotBoolean => Some((
                    GuardCondition::AgainstZero {
                        operator: if negated {
                            JavaOperator::Equal
                        } else {
                            JavaOperator::NotEqual
                        },
                        value: *value,
                    },
                    false,
                )),
                BooleanEvidence::Comparison | BooleanEvidence::Unknown => None,
            }
        }
        (BranchRelation::Zero(operator), [value]) => {
            comparison_guard(ssa, relation, *value).or(matches!(
                boolean_evidence(input, ssa, *value),
                BooleanEvidence::NotBoolean
            )
            .then(|| {
                (
                    GuardCondition::AgainstZero {
                        operator,
                        value: *value,
                    },
                    false,
                )
            }))
        }
        // `ifnull` pops a reference, and a reference is never a `boolean`,
        // so the opcode alone decides the spelling (§8.3).
        (BranchRelation::Null(operator), [value]) => Some((
            GuardCondition::AgainstNull {
                operator,
                value: *value,
            },
            false,
        )),
        _ => None,
    }
}

/// The Java comparison one branch spells out of a `lcmp`/`fcmp*`/`dcmp*`
/// result, and whether the guard reads the edge the branch falls through to
/// rather than the one it jumps to (§8.3).
///
/// `a > b` between two longs or two doubles is not one opcode: javac leaves a
/// three-way comparison on the stack and tests that result against zero, so the
/// operator the source wrote exists only in the pair (comparison opcode,
/// branch opcode). Two spellings reproduce the arm the bytecode selects for
/// every ordered pair of values - the relation the branch tests, read along the
/// edge it jumps to, or its complement, read along the other edge - and they
/// differ only on a NaN, which is what the choice of variant is for:
/// `fcmpl`/`dcmpl` report a NaN as less than and `fcmpg`/`dcmpg` as greater
/// than (JVMS 6.5) so that the branch answers like the source operator does
/// (JLS 15.20.1, 15.21.1). Exactly one of the two agrees on a NaN, and that one
/// is spelled; a long has no NaN to agree with, so the edge the branch tests is
/// kept, as every other guard here reads it.
fn comparison_guard(
    ssa: &SsaFunction,
    relation: BranchRelation,
    value: u32,
) -> Option<(GuardCondition, bool)> {
    let producer = ssa.value(ValueId(value))?;
    let IrOperation::Algebraic { opcode, inputs, .. } = &producer.operation else {
        return None;
    };
    if !is_comparison(*opcode) || inputs.len() != 2 {
        return None;
    }
    // The relation the branch tests, read along the edge it jumps to.
    let tested = match relation {
        BranchRelation::Zero(operator) => operator,
        // `ifeq`/`ifne` on a three-way result ask whether the two values came
        // out equal, which is what `==` and `!=` mean for a comparison.
        BranchRelation::Truth { negated } => {
            if negated {
                JavaOperator::Equal
            } else {
                JavaOperator::NotEqual
            }
        }
        _ => return None,
    };
    let complement = |operator| {
        Some(match operator {
            JavaOperator::Equal => JavaOperator::NotEqual,
            JavaOperator::NotEqual => JavaOperator::Equal,
            JavaOperator::LessThan => JavaOperator::GreaterThanOrEqual,
            JavaOperator::LessThanOrEqual => JavaOperator::GreaterThan,
            JavaOperator::GreaterThan => JavaOperator::LessThanOrEqual,
            JavaOperator::GreaterThanOrEqual => JavaOperator::LessThan,
            _ => return None,
        })
    };
    let tested_by_nan = match *opcode {
        // A long has no NaN, so both readings spell the same program and there
        // is nothing to choose between them: the branch's own edge is kept.
        0x94 => return comparison_operand(tested, inputs).map(|guard| (guard, false)),
        0x95 | 0x97 => -1,
        0x96 | 0x98 => 1,
        _ => return None,
    };
    // Whether the branch takes its edge, and what the source comparison answers,
    // for a NaN operand. Ordering against a NaN is false and `!=` is the one
    // test a NaN passes (JLS 15.20.1, JLS 15.21.1).
    let taken = reads_zero(tested, tested_by_nan);
    for (operator, falls_through) in [(tested, false), (complement(tested)?, true)] {
        let selects = if falls_through { !taken } else { taken };
        if (matches!(operator, JavaOperator::NotEqual) == selects)
            && let Some(guard) = comparison_operand(operator, inputs)
        {
            return Some((guard, falls_through));
        }
    }
    None
}

/// The guard node for one spelled comparison.
fn comparison_operand(operator: JavaOperator, inputs: &[ValueId]) -> Option<GuardCondition> {
    Some(GuardCondition::Relation {
        operator,
        left: inputs.first()?.0,
        right: inputs.get(1)?.0,
    })
}

/// Whether a branch testing `value` against zero with the relation `operator`
/// takes its edge.
fn reads_zero(operator: JavaOperator, value: i32) -> bool {
    match operator {
        JavaOperator::LessThan => value < 0,
        JavaOperator::LessThanOrEqual => value <= 0,
        JavaOperator::GreaterThan => value > 0,
        JavaOperator::GreaterThanOrEqual => value >= 0,
        JavaOperator::Equal => value == 0,
        JavaOperator::NotEqual => value != 0,
        _ => false,
    }
}

/// Whether the source gave this value a name that cannot move on (§9.6 read
/// with §12.1).
///
/// `byte[] ipBytes = parseIp(ip);` binds the call result to a slot, and the
/// renderer already spells that value by its local name at every use. When the
/// store is the slot's only write in the method, the name denotes this value
/// wherever the debug range reaches, so a guard may read the local instead of
/// repeating the call - `ipBytes.length` rather than a second `parseIp(ip)`.
///
/// A `catch (T e)` binding is not such a write. JLS 14.20.3 declares the
/// parameter as a *variable of its own*, the local variable table gives the two
/// their own names and their own ranges, and the handler runs instead of - not
/// after - the statements that read this value. Counting it would reject the
/// chain of `try { r = split(csv); return r != null && r.length > 1; }`, where
/// javac hands slot 1 to both `r` and `e`.
///
/// The count is likewise scoped to the variable this store defines, not to the
/// whole method. javac reuses one slot for disjoint variables - a `for` element
/// in one loop and the iterator of the next both land in slot 11 - so a
/// method-wide count of two writes still leaves the name denoting this value
/// wherever *its* debug range reaches. Only a write inside that range renames
/// the value the guard reads (§8.10, read with JLS 6.4). A store no debug row
/// names keeps the method-wide reading.
fn stored_to_final_local(input: &MethodSemanticInput, ssa: &SsaFunction, value: u32) -> bool {
    let mut writes: BTreeMap<u16, Vec<u32>> = BTreeMap::new();
    let mut named: Option<(u16, u32)> = None;
    for producer in ssa
        .blocks
        .iter()
        .flat_map(|block| &block.operations)
        .filter_map(|candidate| ssa.value(*candidate))
    {
        let (slot, stored, of_value) = match &producer.operation {
            IrOperation::LocalStore {
                index,
                value: stored,
            } => (*index, Some(*stored), stored.0 == value),
            IrOperation::Increment { index, .. } => (*index, None, false),
            _ => continue,
        };
        if !of_value
            && stored.is_some_and(|written| {
                ssa.value(written).is_some_and(|written| {
                    matches!(
                        &written.operation,
                        IrOperation::ExceptionFlow {
                            handler_param: true,
                            ..
                        }
                    )
                })
            })
        {
            continue;
        }
        writes
            .entry(slot)
            .or_default()
            .push(producer.source.bytecode_offset);
        if of_value {
            if named.is_some() {
                return false;
            }
            named = Some((slot, producer.source.bytecode_offset));
        }
    }
    let Some((slot, offset)) = named else {
        return false;
    };
    let slot_writes = writes.get(&slot).map_or(&[][..], Vec::as_slice);
    match input.debug_name_for_store(slot, offset) {
        Some(fact) => {
            let end = fact.start_offset.saturating_add(fact.length);
            slot_writes
                .iter()
                .filter(|write| {
                    let write = **write;
                    write == offset || (write >= fact.start_offset && write < end)
                })
                .count()
                == 1
        }
        None => slot_writes.len() == 1,
    }
}

/// The operands of a three-way comparison result, when this value is one
/// (§8.3).
fn comparison_inputs(ssa: &SsaFunction, value: u32) -> Option<Vec<u32>> {
    let producer = ssa.value(ValueId(value))?;
    let IrOperation::Algebraic { opcode, inputs, .. } = &producer.operation else {
        return None;
    };
    is_comparison(*opcode).then(|| inputs.iter().map(|id| id.0).collect())
}

/// The values a minted branch condition really reads (§8.3).
///
/// A `lcmp`/`dcmp*` result is deliberately published as nothing: its operator
/// belongs to the branch, so the guard being minted here *is* its
/// materialization. Asking whether the branch operand recovered therefore
/// rejects exactly the shape the guard exists to spell, and the comparison
/// stays an `if (/* unknown expression */)`. What has to have recovered are
/// the two values the comparison compares; every other branch operand is read
/// as itself.
fn mint_reads(ssa: &SsaFunction, values: &[u32]) -> Vec<u32> {
    values
        .iter()
        .flat_map(|value| comparison_inputs(ssa, *value).unwrap_or_else(|| vec![*value]))
        .collect()
}

/// The relation one conditional branch opcode carries (`None` for an
/// opcode that is not a conditional branch).
fn branch_relation(opcode: u8) -> Option<BranchRelation> {
    // JVMS 6.5: 0x99 ifeq, 0x9a ifne, then the single-operand family
    // 0x9b iflt, 0x9c ifge, 0x9d ifgt, 0x9e ifle, then the two-operand
    // family in the same operator order: 0x9f..=0xa4 are
    // `if_icmp{eq,ne,lt,ge,gt,le}` and 0xa5/0xa6 are
    // `if_acmp{eq,ne}`. The reference tests of the same form come later:
    // 0xc6 ifnull and 0xc7 ifnonnull.
    match opcode {
        0x99 => Some(BranchRelation::Truth { negated: true }),
        0x9a => Some(BranchRelation::Truth { negated: false }),
        0x9b => Some(BranchRelation::Zero(JavaOperator::LessThan)),
        0x9c => Some(BranchRelation::Zero(JavaOperator::GreaterThanOrEqual)),
        0x9d => Some(BranchRelation::Zero(JavaOperator::GreaterThan)),
        0x9e => Some(BranchRelation::Zero(JavaOperator::LessThanOrEqual)),
        0x9f | 0xa5 => Some(BranchRelation::Pair(JavaOperator::Equal)),
        0xa0 | 0xa6 => Some(BranchRelation::Pair(JavaOperator::NotEqual)),
        0xa1 => Some(BranchRelation::Pair(JavaOperator::LessThan)),
        0xa2 => Some(BranchRelation::Pair(JavaOperator::GreaterThanOrEqual)),
        0xa3 => Some(BranchRelation::Pair(JavaOperator::GreaterThan)),
        0xa4 => Some(BranchRelation::Pair(JavaOperator::LessThanOrEqual)),
        0xc6 => Some(BranchRelation::Null(JavaOperator::Equal)),
        0xc7 => Some(BranchRelation::Null(JavaOperator::NotEqual)),
        _ => None,
    }
}

/// Re-reads a branch relation on the *fall-through* arm (§8.3). The opcode
/// relation is true when the jump is taken; the `if`/`while` header tests the
/// other side because the structurizer orders the fall-through block first.
fn invert_guard_relation(guard: GuardCondition) -> GuardCondition {
    match guard {
        GuardCondition::AgainstNull { operator, value } => GuardCondition::AgainstNull {
            operator: invert_compare(operator),
            value,
        },
        GuardCondition::AgainstZero { operator, value } => GuardCondition::AgainstZero {
            operator: invert_compare(operator),
            value,
        },
        GuardCondition::Relation {
            operator,
            left,
            right,
        } => GuardCondition::Relation {
            operator: invert_compare(operator),
            left,
            right,
        },
        truth @ GuardCondition::Truth { .. } => match truth {
            // The negation of `!flag` is `flag`: the reading of the other edge,
            // which the chain walk needs (§9.1). A caller that renders the
            // condition itself skips `Truth` and never sees the difference.
            GuardCondition::Truth { value, negated } => GuardCondition::Truth {
                value,
                negated: !negated,
            },
            other => other,
        },
    }
}

/// The name of a slot the debug metadata never names.
///
/// javac's desugaring keeps its own temporaries in slots with no
/// `LocalVariableTable` row: the array of `for (T x : arr)`, its length and
/// counter, and the `Iterator` of an enhanced for. The slot is still exactly
/// one variable in the source, and §9.3's first-write path already declares it,
/// so naming it after the slot gives the read and the write the same spelling
/// instead of inlining the stored value at every use (which for an iterator
/// means calling `coll.iterator()` again inside the loop head).
///
/// A parameter slot is left unnamed - the signature declares it, not a store -
/// and so is a slot that carries a debug row *at this offset*. Only a row live
/// here (or begun by the store here) spells the value; `javac` reuses slots for
/// several lifetimes, so a row that the slot carried earlier says nothing about
/// what lives in it now (JVMS 4.7.13 lists live ranges, not identities). A
/// blanket "any row mentions the slot" test left a temporary in a reused slot
/// unnamed, and an unnamed iterator is re-read by calling `coll.iterator()`
/// again in the loop head - which is not the loop the source had.
pub(crate) fn synthetic_local_name(
    input: &MethodSemanticInput,
    slot: u16,
    offset: u32,
) -> Option<String> {
    let is_parameter = slot < super::statement::parameter_slot_end(input);
    let is_named = input.debug_name_for_store(slot, offset).is_some();
    if is_parameter || is_named {
        return None;
    }
    // One name per lifetime, not one per slot: `javac` hands a finished
    // local's slot to the next one (JLS 6.4), and the temporaries of a
    // desugared `for (T x : arr)` share a slot across two loops. The
    // first is still `local{slot}`; a later one is numbered, from the
    // same lifetime table the declaration stage reads, so the write that
    // declares it and every read inside its lifetime spell it the same
    // way (§9.4, JRX-M4-007 §7.2).
    let index = input.slot_fragment_index(slot, offset);
    Some(if index == 0 {
        format!("local{slot}")
    } else {
        format!("local{slot}_{}", index + 1)
    })
}

/// The descriptor the debug metadata gives one local slot at one offset.
///
/// This is the local counterpart of a field's constant-pool descriptor: the row
/// states the type the source wrote, which the verification type of the same
/// slot does not (`byte[]` is `int[]` to the verifier, JVMS 2.3.6, 4.7.13). A
/// `LocalVariableTypeTable` row is skipped because its text is a generic
/// signature and not a descriptor, so it parses under a different rule.
pub(crate) fn local_descriptor(
    input: &MethodSemanticInput,
    slot: u16,
    offset: Option<u32>,
) -> Option<String> {
    let offset = offset?;
    input
        .debug_name_for(slot, offset)
        .filter(|fact| !fact.from_type_table)
        .map(|fact| fact.descriptor.clone())
}

/// The one local slot every arm of a merge wrote, when there is one (§7.4).
///
/// An incoming value is the value an arm *wrote*: SSA keeps a store as an
/// operation and the merge reads its result, so the write is looked up in the
/// arm's own block and must be a write to the same slot on every arm. `iinc`
/// counts as one - it has no stored operand, its own result being the slot's
/// new value, which is what `for (; i <= n; i++)` feeds the loop head with.
/// A value no write explains - a constant kept on the stack, a call result -
/// is a merge a local's name does not stand for.
fn merged_local_slot(ssa: &SsaFunction, incoming: &[(BasicBlockId, ValueId)]) -> Option<u16> {
    if incoming.is_empty() {
        return None;
    }
    let mut slot: Option<u16> = None;
    for (arm, value) in incoming {
        let block = ssa.blocks.iter().find(|block| block.id == *arm)?;
        let written = block.operations.iter().find_map(|operation| {
            let producer = ssa.value(*operation)?;
            match &producer.operation {
                IrOperation::LocalStore {
                    index,
                    value: stored,
                } if stored == value => Some(*index),
                IrOperation::Increment { index, .. } if operation == value => Some(*index),
                _ => None,
            }
        })?;
        match slot {
            None => slot = Some(written),
            Some(seen) if seen == written => {}
            Some(_) => return None,
        }
    }
    slot
}

/// De Morgan dual of a comparison operator.
fn invert_compare(operator: JavaOperator) -> JavaOperator {
    match operator {
        JavaOperator::Equal => JavaOperator::NotEqual,
        JavaOperator::NotEqual => JavaOperator::Equal,
        JavaOperator::LessThan => JavaOperator::GreaterThanOrEqual,
        JavaOperator::GreaterThanOrEqual => JavaOperator::LessThan,
        JavaOperator::GreaterThan => JavaOperator::LessThanOrEqual,
        JavaOperator::LessThanOrEqual => JavaOperator::GreaterThan,
        other => other,
    }
}

/// What the input proves about one value being a Java `boolean` (§8.3).
fn boolean_evidence(input: &MethodSemanticInput, ssa: &SsaFunction, value: u32) -> BooleanEvidence {
    let Some(producer) = ssa.value(ValueId(value)) else {
        return BooleanEvidence::Unknown;
    };
    match &producer.operation {
        IrOperation::Algebraic { opcode, .. } => {
            if *opcode == 0xc1 {
                // `instanceof` is the one test whose Java result type the
                // opcode itself proves (§8.9).
                BooleanEvidence::Boolean
            } else if is_comparison(*opcode) {
                BooleanEvidence::Comparison
            } else if (0x60..=0x93).contains(opcode) || *opcode == 0xbe {
                // Arithmetic, conversions, shifts and `arraylength` all
                // produce a numeric value, which cannot be a `boolean`.
                BooleanEvidence::NotBoolean
            } else {
                BooleanEvidence::Unknown
            }
        }
        IrOperation::LocalLoad { index } => slot_boolean_evidence(input, *index),
        IrOperation::BlockParam {
            which: BlockParamSource::Local(index),
            ..
        } => slot_boolean_evidence(input, *index),
        // `arraylength` is not arithmetic, so the lifting files it with the array
        // family rather than as an `Algebraic` operation (JVMS 6.5). Its result is
        // an `int` whatever the array holds - even a `boolean[]`, whose elements
        // the source reads as `boolean` - so `ifeq` on it is the author writing
        // `x.length == 0` and never `!x.length` (§8.3).
        IrOperation::Array {
            kind: ArrayOpKind::Length,
            ..
        } => BooleanEvidence::NotBoolean,
        // A call or a field read used to be reported as lacking evidence, but
        // only the *verification type* collapses `boolean` into `int` (JVMS
        // 2.3.6): the constant pool descriptor keeps `Z` distinct from `I` (JVMS
        // 4.3.2), and both facts now reach here. A materialized `int` constant is
        // still no help, because `iconst_1` is how both `true` and `1` reach the
        // stack, so those keep returning `Unknown` (§8.3, §12.3).
        IrOperation::Field { access, .. } => {
            descriptor_boolean_evidence(&access.descriptor).unwrap_or(BooleanEvidence::Unknown)
        }
        IrOperation::Call { site, .. } => {
            // JVMS 4.3.3: the return type is whatever follows the closing paren.
            match site.descriptor.rfind(')') {
                Some(at) => descriptor_boolean_evidence(&site.descriptor[at + 1..])
                    .unwrap_or(BooleanEvidence::Unknown),
                None => BooleanEvidence::Unknown,
            }
        }
        _ => BooleanEvidence::Unknown,
    }
}

/// Evidence about the declared type of one local slot (§8.3).
///
/// Debug information is trusted only where its entries agree: a slot
/// reused by two source variables of different types is legal (JVMS
/// 4.7.13 lists live ranges, not identities), and deciding the guard on
/// the first entry found could emit source that does not compile.
fn slot_boolean_evidence(input: &MethodSemanticInput, slot: u16) -> BooleanEvidence {
    let mut decided: Option<BooleanEvidence> = None;
    let mut conflict = false;
    for fact in &input.debug_variables {
        if fact.slot != slot {
            continue;
        }
        let Some(evidence) = descriptor_boolean_evidence(&fact.descriptor) else {
            continue;
        };
        match decided {
            None => decided = Some(evidence),
            Some(previous) if previous != evidence => conflict = true,
            Some(_) => {}
        }
    }
    if conflict {
        return BooleanEvidence::Unknown;
    }
    decided.unwrap_or_else(|| parameter_boolean_evidence(input, slot))
}

/// Evidence from one descriptor or signature text.
fn descriptor_boolean_evidence(text: &str) -> Option<BooleanEvidence> {
    match text {
        "Z" => Some(BooleanEvidence::Boolean),
        "B" | "C" | "S" | "I" | "J" | "F" | "D" => Some(BooleanEvidence::NotBoolean),
        // A reference (`L…;`, `[…`) or any form this cannot decide: a
        // reference is never what `ifeq` reads as truth, so nothing about
        // the guard follows.
        _ => None,
    }
}

/// Evidence from the method's own parameter slots.
fn parameter_boolean_evidence(input: &MethodSemanticInput, slot: u16) -> BooleanEvidence {
    let Ok(descriptor) = parse_method_descriptor(&input.method_descriptor) else {
        return BooleanEvidence::Unknown;
    };
    // Slot 0 is `this` for an instance method, and a `long`/`double`
    // parameter occupies two slots (JVMS 2.6.1).
    let mut current = u16::from(!input.method_is_static);
    for parameter in &descriptor.parameters {
        if current == slot {
            return field_type_boolean_evidence(parameter);
        }
        // A count that passes `u16::MAX` can never name a real slot, so
        // saturating keeps the scan monotonic instead of wrapping back
        // onto a slot it already visited.
        current = current.saturating_add(field_type_slots(parameter));
    }
    BooleanEvidence::Unknown
}

/// Evidence from one field type.
fn field_type_boolean_evidence(field: &FieldType) -> BooleanEvidence {
    match field {
        FieldType::Base(BaseType::Boolean) => BooleanEvidence::Boolean,
        FieldType::Base(_) => BooleanEvidence::NotBoolean,
        FieldType::Object(_) | FieldType::Array(_) => BooleanEvidence::Unknown,
    }
}

/// Local slots one parameter type occupies (JVMS 2.6.1).
fn field_type_slots(field: &FieldType) -> u16 {
    match field {
        FieldType::Base(BaseType::Long | BaseType::Double) => 2,
        _ => 1,
    }
}

/// First bytecode offset of one SSA block, for diagnostic location.
fn block_offset(input: &MethodSemanticInput, block: &SsaBlock) -> Option<u32> {
    let ir = input.ir.as_ref()?;
    let ir_block = ir
        .blocks
        .iter()
        .find(|candidate| candidate.id == block.id)?;
    if let Some(source) = &ir_block.terminator_source {
        // The branch instruction is the one that owns the condition, so
        // the terminator source is the location a reader of the finding
        // needs (§12.3: control-flow recovery starts from that offset).
        return Some(source.bytecode_offset);
    }
    let first = ir_block.operations.first()?;
    ir.value(*first).map(|value| value.source.bytecode_offset)
}

/// Whether one SSA value is a merge the SSA index keys by a local slot:
/// the slot's value at that point, which recovery reads by name (§7.4).
fn is_local_merge(ssa: &SsaFunction, value: u32) -> bool {
    ssa.phi_index
        .iter()
        .any(|((_, key), phi)| phi.0 == value && matches!(key, SsaKey::Local(_)))
}

/// Conservative, bounded test that computing one value cannot be
/// observed (§12.1 premise 4).
///
/// Anything the test does not recognize — calls, stores, allocations,
/// array accesses, merges, `iinc` — counts as observable. An empty
/// result therefore means "not proven pure", never "is pure".
fn chain_is_pure(ssa: &SsaFunction, start: u32) -> bool {
    let mut stack = vec![start];
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if seen.len() > PURE_SCAN_LIMIT {
            return false;
        }
        let Some(producer) = ssa.value(ValueId(id)) else {
            return false;
        };
        if !operation_is_pure(&producer.operation) {
            // A merge keyed by a local slot is a read of that local (§7.4):
            // its writes stay statements, so computing it observes nothing.
            if matches!(&producer.operation, IrOperation::Phi { .. }) && is_local_merge(ssa, id) {
                continue;
            }
            return false;
        }
        stack.extend(
            operation_inputs(&producer.operation)
                .iter()
                .map(|value| value.0),
        );
    }
    true
}

/// Whether computing one operation cannot be observed (§12.1 premise 4).
fn operation_is_pure(operation: &IrOperation) -> bool {
    match operation {
        IrOperation::Constant(_) | IrOperation::LocalLoad { .. } => true,
        IrOperation::BlockParam {
            which: BlockParamSource::Local(_),
            ..
        } => {
            // M3 copy-propagates a local read into the block parameter that
            // stands for it, and a parameter is as effect-free as the load it
            // replaced.
            true
        }
        IrOperation::Algebraic { opcode, .. } => is_pure_opcode(*opcode),
        IrOperation::Field { kind, .. } => {
            // Reading a field executes no user code (JVMS 6.5 getfield /
            // getstatic), so a guard such as `this.content == null` is as
            // effect-free as the local read it replaced. §7.5 still records the
            // read as shared-and-possibly-throwing, and a guard inherits that
            // summary, so folding cannot duplicate it.
            matches!(kind, FieldAccessKind::Get | FieldAccessKind::GetStatic)
        }
        IrOperation::Array { kind, .. } => {
            // An element load and `arraylength` observe state without changing
            // it (JVMS 6.5); a store or an allocation does not.
            matches!(
                kind,
                ArrayOpKind::Access { store: false, .. } | ArrayOpKind::Length
            )
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Opcode → Java operator tables (§8.2, §8.3, §9)
// ---------------------------------------------------------------------------

/// Java binary operator implied by one arithmetic/shift/bit opcode.
fn binary_operator(opcode: u8) -> Option<JavaOperator> {
    if (0x60..=0x73).contains(&opcode) {
        // JVMS 6.5 lays the four numeric types out in blocks of four:
        // add, sub, mul, div, rem.
        return Some(match (opcode - 0x60) / 4 {
            0 => JavaOperator::Add,
            1 => JavaOperator::Subtract,
            2 => JavaOperator::Multiply,
            3 => JavaOperator::Divide,
            _ => JavaOperator::Remainder,
        });
    }
    match opcode {
        0x78 | 0x79 => Some(JavaOperator::LeftShift),
        0x7a | 0x7b => Some(JavaOperator::RightShift),
        0x7c | 0x7d => Some(JavaOperator::UnsignedRightShift),
        0x7e | 0x7f => Some(JavaOperator::BitAnd),
        0x80 | 0x81 => Some(JavaOperator::BitOr),
        0x82 | 0x83 => Some(JavaOperator::BitXor),
        _ => None,
    }
}

/// Java unary operator implied by one negation opcode.
fn unary_operator(opcode: u8) -> Option<JavaOperator> {
    match opcode {
        0x74..=0x77 => Some(JavaOperator::UnaryMinus),
        _ => None,
    }
}

/// Primitive conversion one opcode performs (JVMS 6.5 tables).
fn conversion_pair(opcode: u8) -> Option<(PrimitiveType, PrimitiveType)> {
    use PrimitiveType as P;
    Some(match opcode {
        0x85 => (P::Int, P::Long),
        0x86 => (P::Int, P::Float),
        0x87 => (P::Int, P::Double),
        0x88 => (P::Long, P::Int),
        0x89 => (P::Long, P::Float),
        0x8a => (P::Long, P::Double),
        0x8b => (P::Float, P::Int),
        0x8c => (P::Float, P::Long),
        0x8d => (P::Float, P::Double),
        0x8e => (P::Double, P::Int),
        0x8f => (P::Double, P::Long),
        0x90 => (P::Double, P::Float),
        0x91 => (P::Int, P::Byte),
        0x92 => (P::Int, P::Char),
        0x93 => (P::Int, P::Short),
        _ => return None,
    })
}

/// The numeric family one arithmetic, shift, bitwise or comparison opcode
/// computes in (§8.2).
///
/// Java takes the type of these expressions from their operands (JLS 15.17,
/// 15.19, 15.22) rather than from the context, so the family the bytecode
/// names is the family the printed operands have to add up to: what one of
/// them owes the recovery when the bytecode converted it to get there (§9.4).
fn numeric_family_of_operation(opcode: u8) -> Option<PrimitiveType> {
    use PrimitiveType as P;
    if (0x60..=0x73).contains(&opcode) {
        // The numeric types run in blocks of four (JVMS 6.5): add, sub, mul,
        // div, rem, each one int, long, float, double.
        return Some(match (opcode - 0x60) % 4 {
            0 => P::Int,
            1 => P::Long,
            2 => P::Float,
            _ => P::Double,
        });
    }
    match opcode {
        // The shifts and the bit operations pair their types instead of
        // grouping them: ishl, lshl, ishr, lshr, iushr, lushr, then
        // iand, land, ior, lor, ixor, lxor (JVMS 6.5) - so the even opcode
        // of a pair is the `int` form and the odd one the `long` form.
        opcode if (0x78..=0x83).contains(&opcode) => {
            Some(if opcode % 2 == 0 { P::Int } else { P::Long })
        }
        // lcmp, fcmpl/fcmpg, dcmpl/dcmpg.
        0x94 => Some(P::Long),
        0x95 | 0x96 => Some(P::Float),
        0x97 | 0x98 => Some(P::Double),
        _ => None,
    }
}

/// Whether an opcode shifts, so that only its left operand carries the type
/// (JLS 15.19: the shift distance is an `int` however the source spelled it).
fn is_shift_opcode(opcode: u8) -> bool {
    (0x78..=0x7d).contains(&opcode)
}

/// Whether an opcode computes a value without any observable effect.
///
/// `iinc` (0x84) is excluded on purpose: it writes a local variable, so
/// it is an effect even though it allocates nothing. Divisions and
/// remainders are included because *throwing* is not an effect: a
/// ternary only evaluates the selected arm, so a value whose only
/// hazard is an arithmetic trap may still appear in one.
fn is_pure_opcode(opcode: u8) -> bool {
    matches!(opcode, 0x60..=0x83 | 0x85..=0x98)
}

/// Whether an opcode is a comparison whose Java spelling lives in the
/// branch that consumes it (§8.3: `lcmp` alone is not `a < b`).
fn is_comparison(opcode: u8) -> bool {
    matches!(opcode, 0x94..=0x98)
}

/// Whether a producer explains itself when nothing consumes its value.
///
/// The case is not hypothetical: M3 copy-propagates local reads, so an
/// already-single-assignment slot leaves a dead `LocalLoad` beside the
/// live `BlockParam` that stands for the same Java name, and a folded
/// constant leaves its own materialization unread. Neither is an
/// expression the source could contain (JLS 14.8 restricts expression
/// statements to assignments, increments, invocations and creations).
///
/// Only effect-free producers qualify. Reads that can trap
/// (`arraylength`, a field or array read, `instanceof`) and divisions and
/// remainders stay in the graph: the first group duplicates nothing but
/// may be a statement of its own, the second is kept as the conservative
/// reading of "never silently delete" even though Java cannot spell it.
fn is_droppable(operation: &IrOperation) -> bool {
    match operation {
        IrOperation::Constant(_)
        | IrOperation::BlockParam { .. }
        | IrOperation::LocalLoad { .. } => true,
        IrOperation::Algebraic { opcode, .. } => {
            is_pure_opcode(*opcode) && !matches!(opcode, 0x6C | 0x6D | 0x70 | 0x71)
        }
        _ => false,
    }
}

/// The Java primitive a `newarray` `atype` operand names (JVMS 6.5).
///
/// This is the one place the element width survives: the verification type the
/// rest of the pipeline carries folds boolean/byte/char/short into `Integer`
/// (JRX-M2-005 §3.2), so without the operand every primitive array but
/// `int`/`long`/`float`/`double` would be spelled `int[]`.
fn primitive_of_atype(atype: u8) -> PrimitiveType {
    match atype {
        4 => PrimitiveType::Boolean,
        5 => PrimitiveType::Char,
        6 => PrimitiveType::Float,
        7 => PrimitiveType::Double,
        8 => PrimitiveType::Byte,
        9 => PrimitiveType::Short,
        _ => PrimitiveType::Int,
    }
}

/// Positions of boolean (`Z`) parameters in a JVM method descriptor.
/// The verifier folds boolean into int (JVMS 2.3.6), so the recovery needs
/// the original descriptor to emit `true`/`false` instead of `1`/`0`.
fn bool_arg_indices(descriptor: &str) -> Vec<usize> {
    param_indices(descriptor, |c| c == b'Z')
}

/// Positions of narrowing-primitive parameters (`B`, `S`) in a JVM
/// method descriptor. Passing an `int` constant to these requires an
/// explicit cast in Java source (e.g. `(byte) 4`).
/// Note: `C` (char) is excluded because `char_arguments` already folds
/// int constants into character literals.
fn narrow_arg_indices(descriptor: &str) -> Vec<(usize, u8)> {
    let mut out = Vec::new();
    let bytes = descriptor.as_bytes();
    let mut idx = 0;
    if idx < bytes.len() && bytes[idx] == b'(' {
        idx += 1;
    }
    let mut pos = 0;
    while idx < bytes.len() && bytes[idx] != b')' {
        match bytes[idx] {
            b'B' | b'S' => out.push((pos, bytes[idx])),
            b'L' => {
                while idx < bytes.len() && bytes[idx] != b';' {
                    idx += 1;
                }
            }
            b'[' => {
                while idx < bytes.len() && bytes[idx] == b'[' {
                    idx += 1;
                }
                if idx < bytes.len() && bytes[idx] == b'L' {
                    while idx < bytes.len() && bytes[idx] != b';' {
                        idx += 1;
                    }
                }
            }
            _ => {}
        }
        idx += 1;
        pos += 1;
    }
    out
}

/// Generic descriptor parser: returns positions where the predicate matches
/// a single-char primitive descriptor.
fn param_indices(descriptor: &str, pred: impl Fn(u8) -> bool) -> Vec<usize> {
    let mut positions = Vec::new();
    let bytes = descriptor.as_bytes();
    let mut idx = 0;
    if idx < bytes.len() && bytes[idx] == b'(' {
        idx += 1;
    }
    let mut pos = 0;
    while idx < bytes.len() && bytes[idx] != b')' {
        match bytes[idx] {
            b'L' => {
                while idx < bytes.len() && bytes[idx] != b';' {
                    idx += 1;
                }
            }
            b'[' => {
                while idx < bytes.len() && bytes[idx] == b'[' {
                    idx += 1;
                }
                if idx < bytes.len() && bytes[idx] == b'L' {
                    while idx < bytes.len() && bytes[idx] != b';' {
                        idx += 1;
                    }
                }
            }
            c if pred(c) => positions.push(pos),
            _ => {}
        }
        idx += 1;
        pos += 1;
    }
    positions
}

/// Wrapper type ↔ primitive type pairs used by boxing/unboxing (§9.5).
fn boxing_pair(owner: &str, name: &str) -> Option<(PrimitiveType, bool)> {
    let primitive = match owner {
        "java/lang/Boolean" => PrimitiveType::Boolean,
        "java/lang/Byte" => PrimitiveType::Byte,
        "java/lang/Character" => PrimitiveType::Char,
        "java/lang/Short" => PrimitiveType::Short,
        "java/lang/Integer" => PrimitiveType::Int,
        "java/lang/Long" => PrimitiveType::Long,
        "java/lang/Float" => PrimitiveType::Float,
        "java/lang/Double" => PrimitiveType::Double,
        _ => return None,
    };
    match name {
        "valueOf" => Some((primitive, true)),
        "intValue" | "longValue" | "floatValue" | "doubleValue" | "booleanValue" | "byteValue"
        | "charValue" | "shortValue" => Some((primitive, false)),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Resolution driver (§7.2, §19)
// ---------------------------------------------------------------------------

/// One step of the explicit resolution stack.
///
/// Decision 5 forbids unbounded recursion over the SSA graph, so the
/// depth-first walk over operands runs on this stack instead of on the
/// call stack; the depth counter carried with each frame is what the
/// §19.1 expression-depth gate is checked against.
#[derive(Debug, Clone, Copy)]
enum Frame {
    /// Plan the value, then descend into its operands.
    Enter { value: u32, depth: u32 },
    /// Every operand is bound; publish the node.
    Exit { value: u32 },
}

/// Allocation charged for one published node.
const NODE_COST_BYTES: u64 = 192;

/// Builds the expression graph of one method (§6.2, §7.2).
struct Resolver<'a> {
    /// Adapted M3 artifacts.
    input: &'a MethodSemanticInput,
    /// SSA arena the graph is derived from.
    ssa: &'a SsaFunction,
    /// Def-use index supplying the use counts of §7.5.
    def_use: &'a DefUseInfo,
    /// `new`/`<init>` and builder foldings.
    folds: &'a Folds,
    /// Proven ternaries.
    ternaries: &'a Ternaries,
    /// Stage options.
    options: &'a ExpressionRecoveryOptions,
    /// Resource limits.
    limits: &'a RecoveryLimits,
    /// Allocation accounting.
    budget: &'a mut RecoveryBudget,
    /// Type entity table the stage registers conclusions in.
    types: &'a mut JavaTypeTable,
    /// Identity context of the method.
    context: &'a str,
    /// SSA value → published node, including folded aliases (§6.3).
    bindings: BTreeMap<u32, JavaExpressionId>,
    /// SSA values that got no node of their own because another value's
    /// node explains them (§6.3: the `new`/`<init>`/builder chain, an
    /// implicit widening, an invisible box).
    aliases: BTreeSet<u32>,
    /// Planned-but-not-yet-committed values.
    plans: BTreeMap<u32, Plan>,
    /// Values on the current path: the cycle detector of §19.2.
    on_path: BTreeSet<u32>,
    /// Published nodes in deterministic post-order.
    nodes: Vec<ExpressionNode>,
    /// Node → local slot, for the variable stage.
    local_slots: BTreeMap<JavaExpressionId, u16>,
    /// Children the parenthesis rule kept wrapped (§10.4).
    parenthesized: BTreeSet<JavaExpressionId>,
    /// Phi node → incoming SSA values, unexpanded (§7.4).
    phi_inputs: BTreeMap<JavaExpressionId, Vec<u32>>,
    /// CFG block → the boolean comparison a branch's opcode tests, read on
    /// its *fall-through* (`then`) arm (§8.3). Statement recovery claims it
    /// as the `if`/`while` condition so the header is real Java.
    branch_conditions: BTreeMap<u32, JavaExpressionId>,
    /// CFG head block → the branch blocks whose test its `&&`/`||` condition
    /// carries (§9.1, condition position). Control-flow recovery absorbs those
    /// blocks into the head's structure instead of nesting one `if` per test.
    condition_chains: BTreeMap<u32, Vec<u32>>,
    /// Per-value counter feeding the synthetic node identities of §6.3.
    ordinals: BTreeMap<u32, u32>,
    /// SSA value → Java nesting depth of the expression explaining it
    /// (§19.1: the depth budget is spent on the expression, not on the
    /// traversal, because memoization resolves the arena bottom-up).
    depths: BTreeMap<u32, u32>,
    /// Effects established per value, used to aggregate parents.
    effects: BTreeMap<u32, SideEffectSummary>,
    /// Stage findings, each located at the SSA value that produced them.
    findings: Vec<(u32, Finding)>,
    /// Aggregated stage status.
    status: ExpressionRecoveryStatus,
    /// Resource boundary reached: stops expansion, keeps the graph (§19.3).
    stop: Option<String>,
    /// Cancellation flag shared with the request (§18.1).
    cancelled: CancellationToken,
    /// Effective expression depth ceiling: the frozen resource limit
    /// capped by the stage option (§18, §19.1).
    depth_ceiling: u32,
}

impl<'a> Resolver<'a> {
    /// Creates a resolver. Ten borrowed inputs justify the attribute.
    #[allow(clippy::too_many_arguments)]
    fn new(
        input: &'a MethodSemanticInput,
        ssa: &'a SsaFunction,
        def_use: &'a DefUseInfo,
        folds: &'a Folds,
        ternaries: &'a Ternaries,
        options: &'a ExpressionRecoveryOptions,
        limits: &'a RecoveryLimits,
        budget: &'a mut RecoveryBudget,
        types: &'a mut JavaTypeTable,
        context: &'a str,
        cancelled: CancellationToken,
    ) -> Self {
        Self {
            input,
            ssa,
            def_use,
            folds,
            ternaries,
            options,
            limits,
            budget,
            types,
            context,
            bindings: BTreeMap::new(),
            aliases: BTreeSet::new(),
            plans: BTreeMap::new(),
            on_path: BTreeSet::new(),
            nodes: Vec::new(),
            local_slots: BTreeMap::new(),
            parenthesized: BTreeSet::new(),
            phi_inputs: BTreeMap::new(),
            branch_conditions: BTreeMap::new(),
            condition_chains: BTreeMap::new(),
            ordinals: BTreeMap::new(),
            depths: BTreeMap::new(),
            effects: BTreeMap::new(),
            findings: Vec::new(),
            status: ExpressionRecoveryStatus::Complete,
            stop: None,
            cancelled,
            depth_ceiling: options
                .max_expression_depth
                .try_into()
                .unwrap_or(u32::MAX)
                .min(limits.max_expression_depth),
        }
    }

    /// Whether an expression of `depth` fits the budget (§19.1). A depth
    /// over the ceiling is a resource boundary: the node becomes a
    /// residual and the stage reports it, which is the "Partial or
    /// resource diagnostic" the §19 ladder demands.
    fn depth_fits(&self, depth: u32) -> bool {
        depth <= self.depth_ceiling
    }

    /// Java nesting depth of one child of a node about to be published.
    ///
    /// Children are already resolved (the traversal guarantees it), so
    /// their depth is known; a value the budget cut off counts as one
    /// level, because from the parent's point of view it is an operand
    /// boundary the generator does not have to nest further into.
    fn child_depth(&self, child: &Child) -> u32 {
        let value_depth = |value: u32| self.depths.get(&value).copied().unwrap_or(1);
        match child {
            Child::Ssa(value) => value_depth(*value),
            Child::Added(spec) => {
                1 + spec
                    .dependencies()
                    .into_iter()
                    .map(value_depth)
                    .max()
                    .unwrap_or(0)
            }
        }
    }

    /// Depth a node reaches given its children (§19.1).
    fn node_depth(&self, children: &[Child]) -> u32 {
        1 + children
            .iter()
            .map(|child| self.child_depth(child))
            .max()
            .unwrap_or(0)
    }

    /// Resolves every SSA value in arena order (§19.1).
    fn run(&mut self) {
        let total = u32::try_from(self.ssa.values.len()).unwrap_or(u32::MAX);
        for value in 0..total {
            if self.stop.is_some() {
                break;
            }
            if self.cancelled.is_cancelled() {
                // §18.1 with §19.3: stopping is not failing, and the
                // nodes published so far stay in the graph.
                self.stop = Some("recovery cancelled by request".to_string());
                break;
            }
            self.resolve(value);
        }
    }

    /// Materializes each branch's comparison (§8.3) so an `if`/`while` header
    /// tests a real boolean instead of a bare operand (`if (n)` for
    /// `if (n < 2)`, `if (ref)` for `if (ref != null)`) — text that otherwise
    /// does not compile. The opcode relation is true when the jump is taken;
    /// the structurizer orders the *fall-through* arm first (the `then`), so
    /// the condition is the inversion of the opcode relation. A proven-boolean
    /// test needs a node only when the jump *takes* the `true` reading (`ifne`):
    /// its fall-through is `!flag`, and dropping the `!` would state the
    /// opposite of the branch. An operand that never recovered is left alone
    /// rather than wrapped into `if (<unrecovered> != null)` (§4.3 rule 4).
    fn mint_branch_conditions(&mut self) {
        if self.stop.is_some() {
            return;
        }
        // §9.1, condition position: a chain of tests that all leave to one
        // block is a single `&&`/`||` header, so its blocks are minted together
        // and never as one guard each.
        let chained = self.mint_condition_chains();
        let branches: Vec<(u32, Vec<u32>, u32)> = self
            .ssa
            .blocks
            .iter()
            .filter_map(|block| {
                let IrTerminator::Branch { condition, .. } = &block.terminator else {
                    return None;
                };
                let values: Vec<u32> = condition.iter().map(|value| value.0).collect();
                let offset = block_offset(self.input, block)?;
                Some((block.id.0, values, offset))
            })
            .collect();
        for (block, values, offset) in branches {
            if chained.contains(&block) {
                continue;
            }
            let Some(first) = values.first().copied() else {
                continue;
            };
            let Some((guard, falls_through)) =
                guard_condition(self.input, self.ssa, offset, &values)
            else {
                continue;
            };
            // `ifeq` on a proven boolean leaves on `!flag`, so its fall-through
            // *is* the operand and no node is needed. `ifne` is the other way
            // round and does need the `!`.
            if matches!(guard, GuardCondition::Truth { negated: true, .. }) {
                continue;
            }
            let mut reads = mint_reads(self.ssa, &values);
            reads.extend(mint_reads(self.ssa, &guard.values()));
            if !self.spells_cleanly(&reads) {
                continue;
            }
            let guard = if falls_through {
                guard
            } else {
                invert_guard_relation(guard)
            };
            let ordinal = self.next_ordinal(first);
            let node = self.added_node(first, &AddedSpec::Guard { ordinal, guard });
            // `added_node` marks a comparison pure, but its operand may carry
            // effects (a call in `if (m() < 2)`); aggregate the operand
            // summaries so the side-effect validator sees a consistent parent,
            // and re-derive the §10.3 parentheses the late publish skips.
            if let Some(index) = self.nodes.iter().position(|published| published.id == node) {
                let operands = self.nodes[index].operands.clone();
                let kind = self.nodes[index].expression_kind.clone();
                let mut total = SideEffectSummary::pure();
                for operand in &operands {
                    if let Some(child) = self.nodes.iter().find(|n| n.id == *operand) {
                        total = total.merge(&child.side_effects);
                    }
                }
                let properties = properties_of(&kind, &total);
                let observed = &mut self.nodes[index];
                observed.side_effects = total;
                observed.properties = properties;
                let operands = observed.operands.clone();
                let kind = observed.expression_kind.clone();
                self.note_parentheses(&kind, &[], &operands);
            }
            self.branch_conditions.insert(block, node);
        }
    }

    /// Mints one `&&`/`||` node for every branch chain that stands in condition
    /// position, and returns the blocks it absorbed (§9.1, §9.4).
    ///
    /// javac puts the next test on the *fall-through* edge and the
    /// short-circuit decision on the *taken* edge, so the members form a path
    /// whose taken edges meet in one block. That block is the body for `||` and
    /// the skip target for `&&`, which decides the operator - the value-side
    /// chain read from the other end, with the same operand rule.
    fn mint_condition_chains(&mut self) -> BTreeSet<u32> {
        let mut absorbed = BTreeSet::new();
        if self.stop.is_some() {
            return absorbed;
        }
        let Some(def_use) = self.input.def_use.as_ref() else {
            return absorbed;
        };
        let edges = branch_edges(self.input, self.ssa);
        let mut heads: Vec<MintedChain> = Vec::new();
        for (head, edge) in &edges {
            if absorbed.contains(&head.0) {
                continue;
            }
            let Some((members, sink, operator)) = control_chain(&edges, *head) else {
                continue;
            };
            let Some(guards) = chain_operands(
                self.input, self.ssa, def_use, &edges, &members, sink, operator,
            ) else {
                continue;
            };
            let Some(parent) = edge.condition.first().copied() else {
                continue;
            };
            let mut reads = mint_reads(self.ssa, &edge.condition);
            reads.extend(guards.iter().flat_map(|guard| guard.values()));
            if !self.spells_cleanly(&reads) {
                continue;
            }
            absorbed.extend(members.iter().map(|block| block.0));
            heads.push((head.0, parent, members, operator, guards));
        }
        for (head, parent, members, operator, guards) in heads {
            let ordinal = self.next_ordinal(parent);
            let node = self.chain_node(parent, ordinal, operator, &guards);
            self.branch_conditions.insert(head, node.clone());
            self.condition_chains
                .insert(head, members.iter().skip(1).map(|block| block.0).collect());
            // A header node is used by the structure and by nothing else, so §6.3
            // keeps it un-inlined: the operands it joins stay shared.
            if let Some(placed) = self.nodes.iter_mut().rev().find(|n| n.id == node) {
                placed.use_count = 1;
                placed.inlining = inlining_decision(placed, self.options);
            }
        }
        absorbed
    }

    /// Publishes the left-nested `&&`/`||` tree of a condition chain and returns
    /// the identity of its top node (§9.1). Unlike a value-side chain this one
    /// explains a branch test, so no SSA value owns the result and the caller
    /// reserves the top identity.
    fn chain_node(
        &mut self,
        parent: u32,
        ordinal: u32,
        operator: JavaOperator,
        guards: &[GuardCondition],
    ) -> JavaExpressionId {
        let id = SemanticIdBuilder::synthetic_expression_id(self.context, parent, ordinal);
        let mut parts: Vec<JavaExpressionId> = Vec::with_capacity(guards.len());
        for guard in guards {
            let child = self.next_ordinal(parent);
            parts.push(self.added_node(
                parent,
                &AddedSpec::Guard {
                    ordinal: child,
                    guard: *guard,
                },
            ));
        }
        let Some(mut previous) = parts.first().cloned() else {
            return id;
        };
        let total = parts.len();
        for (index, part) in parts.into_iter().enumerate().skip(1) {
            // §9.1: `a && b && c` parses left-associative, so each operand joins
            // the chain built so far, and the last join is the chain itself.
            let node_id = if index + 1 == total {
                id.clone()
            } else {
                let step = self.next_ordinal(parent);
                SemanticIdBuilder::synthetic_expression_id(self.context, parent, step)
            };
            let kind = JavaExpressionKind::Binary { operator };
            let operands = vec![previous.clone(), part];
            let mut effects = SideEffectSummary::pure();
            for operand in &operands {
                if let Some(node) = self.nodes.iter().find(|n| n.id == *operand) {
                    effects = effects.merge(&node.side_effects);
                }
            }
            self.note_parentheses(&kind, &[], &operands);
            let properties = properties_of(&kind, &effects);
            let provenance = self.provenance_for(parent, InferenceKind::StructuralInference);
            let mut node = ExpressionNode {
                id: node_id.clone(),
                expression_kind: kind,
                expression_type: self.primitive_ref(PrimitiveType::Boolean),
                generic_signature: None,
                operands,
                properties,
                provenance,
                status: SemanticNodeStatus::Complete,
                uncertainty: Vec::new(),
                side_effects: effects,
                bytecode_offset: self.value_offset(parent),
                ssa_value: None,
                use_count: 0,
                inlining: InliningDecision::Inline,
            };
            node.inlining = inlining_decision(&node, self.options);
            self.publish(node);
            previous = node_id;
        }
        id
    }

    /// Whether a value's planned expression is an unrecovered placeholder.
    fn is_unrecovered(&self, value: u32) -> bool {
        self.bindings
            .get(&value)
            .and_then(|id| self.nodes.iter().find(|node| node.id == *id))
            .is_some_and(|node| node.is_residual())
    }

    /// Whether every value a minted condition reads has a shape to print
    /// (§8.3, §17.1).
    ///
    /// `is_unrecovered` alone cannot answer this: it only sees a value the walk
    /// already planned, and a branch often tests a value nothing else reads, so
    /// the walk never reaches it. Spelling the condition then invents a node for
    /// it on the spot, and an invented node is a placeholder - a condition that
    /// looks recovered except for one `/* unknown expression */` in the middle,
    /// which is worse than the branch it replaced. Resolving first is what the
    /// guard would do anyway; a value that still has no node afterwards is the
    /// one the spelled condition would have had to invent.
    fn spells_cleanly(&mut self, values: &[u32]) -> bool {
        for value in values {
            self.resolve(*value);
            if !self.bindings.contains_key(value) || self.is_unrecovered(*value) {
                return false;
            }
        }
        true
    }

    /// Depth-first resolution of one value over an explicit stack.
    fn resolve(&mut self, start: u32) {
        if self.bindings.contains_key(&start) || self.stop.is_some() {
            return;
        }
        let mut stack = vec![Frame::Enter {
            value: start,
            depth: 0,
        }];
        while let Some(frame) = stack.pop() {
            if self.stop.is_some() {
                break;
            }
            match frame {
                Frame::Enter { value, depth } => self.enter(value, depth, &mut stack),
                Frame::Exit { value } => {
                    self.on_path.remove(&value);
                    let Some(plan) = self.plans.remove(&value) else {
                        continue;
                    };
                    if self.bindings.contains_key(&value) {
                        // A cycle break already published this value; the
                        // plan is dropped rather than published twice.
                        continue;
                    }
                    self.commit(value, plan);
                }
            }
        }
    }

    /// Plans one value and queues its operands.
    fn enter(&mut self, value: u32, depth: u32, stack: &mut Vec<Frame>) {
        if self.bindings.contains_key(&value) || self.plans.contains_key(&value) {
            return;
        }
        if self.on_path.contains(&value) {
            // §19.2: a cycle in the def-use input. Publishing a residual
            // here keeps the consumer's operand list well-formed instead
            // of dangling, and says so.
            self.commit(
                value,
                self.residual(
                    Vec::new(),
                    UncertaintyReason::AmbiguousControlFlow,
                    format!("expression recovery hit a cycle at SSA value v{value}"),
                    codes::RCV_EXPR_003,
                ),
            );
            return;
        }
        if !self.depth_fits(depth) {
            let limit = self.depth_ceiling;
            self.commit(
                value,
                self.residual(
                    Vec::new(),
                    UncertaintyReason::LostSourceInformation,
                    format!(
                        "expression depth budget exhausted at SSA value v{value} (limit {limit})"
                    ),
                    codes::RCV_EXPR_002,
                ),
            );
            return;
        }
        if self.ssa.value(ValueId(value)).is_none() {
            // §4.3: a reference the input cannot back is a contradiction,
            // not a partial result, so it is reported at error severity.
            // The residual is still published because a consumer needs a
            // well-formed operand list (§19.2), and §12 needs the reason
            // to travel with the degraded node.
            self.commit(
                value,
                Plan::capability(
                    Spec::Residual {
                        reason: format!("SSA value v{value} is not present in the arena"),
                        operands: Vec::new(),
                    },
                    SemanticNodeStatus::Invalid,
                    UncertaintyReason::ConflictingEvidence,
                    format!("SSA value v{value} is not present in the arena (§4.3)"),
                    codes::RCV_EXPR_001,
                    FindingLevel::Error,
                ),
            );
            return;
        }
        if self.def_use.use_count(ValueId(value)) == 0
            && self
                .ssa
                .value(ValueId(value))
                .is_some_and(|producer| is_droppable(&producer.operation))
            && !self.ternaries.guard_reads.contains(&value)
        {
            // §5.3: the graph holds anchors. A value nothing consumes and
            // nothing can observe is not an expression the source could
            // have written, and publishing it would duplicate a live node
            // and add a root statement recovery cannot place. A value a
            // folded guard reads is not one of those: the branch is the
            // consumer, and the guard the fold mints keeps its name (§8.3).
            return;
        }
        self.on_path.insert(value);
        let plan = self.plan_for(value);
        let dependencies = plan.dependencies();
        stack.push(Frame::Exit { value });
        for dependency in dependencies.into_iter().rev() {
            stack.push(Frame::Enter {
                value: dependency,
                depth: depth + 1,
            });
        }
        self.plans.insert(value, plan);
    }

    /// Residual plan with the given operand list.
    fn residual(
        &self,
        operands: Vec<Child>,
        reason: UncertaintyReason,
        message: String,
        code: &'static str,
    ) -> Plan {
        Plan::residual(
            Spec::Residual {
                reason: message.clone(),
                operands,
            },
            reason,
            message,
            code,
        )
    }

    /// Next synthetic ordinal inside one value's derivation (§6.3).
    fn next_ordinal(&mut self, value: u32) -> u32 {
        let next = self.ordinals.get(&value).copied().unwrap_or(0) + 1;
        self.ordinals.insert(value, next);
        next - 1
    }

    /// Records a finding and degrades the stage as the ladder says.
    fn note(&mut self, finding: Finding, value: u32) {
        let degraded = match finding.level {
            FindingLevel::Info => None,
            FindingLevel::Warning => Some(ExpressionRecoveryStatus::Partial),
            FindingLevel::Error => Some(ExpressionRecoveryStatus::Failed),
        };
        if let Some(status) = degraded {
            self.status = ExpressionRecoveryStatus::worst(self.status, status);
        }
        self.findings.push((value, finding));
    }

    /// Publishes one planned value as a node, an alias or a chain.
    fn commit(&mut self, value: u32, plan: Plan) {
        let Plan {
            build,
            status,
            uncertainty,
            finding,
            phi_incoming,
            deferred,
        } = plan;
        if !deferred {
            self.status = ExpressionRecoveryStatus::worst(
                self.status,
                ExpressionRecoveryStatus::from_node_status(status),
            );
        }
        if let Some(finding) = finding {
            self.note(finding, value);
        }
        match build {
            Build::Alias { target } => {
                if let Some(id) = self.bindings.get(&target).cloned() {
                    self.bindings.insert(value, id);
                    // §6.3: the value lives inside another value's
                    // expression, so no statement of its own may spell it
                    // again. The set is what later stages need to know.
                    self.aliases.insert(value);
                    // §19.1: folding adds no syntax level, so the
                    // consumer sees the depth of the value folded into.
                    let depth = self.depths.get(&target).copied().unwrap_or(1);
                    self.depths.insert(value, depth);
                    if let Some(effects) = self.effects.get(&target).cloned() {
                        self.effects.insert(value, effects);
                    }
                    return;
                }
                // The alias target is missing (a cycle break published a
                // residual for it first and that residual was dropped):
                // say so instead of binding to nothing (§19.2).
                self.commit_plan_node(
                    value,
                    Spec::Residual {
                        reason: format!("the value v{value} folds into is not published"),
                        operands: vec![Child::Ssa(target)],
                    },
                    SemanticNodeStatus::Partial,
                    Some(SemanticUncertainty::new(
                        UncertaintyReason::ConflictingEvidence,
                        format!("folding target v{target} has no expression node"),
                        Vec::new(),
                    )),
                    phi_incoming,
                );
            }
            Build::Node(spec) => match *spec {
                Spec::Concat { parts } => self.commit_concat(value, parts, status, uncertainty),
                Spec::Chain {
                    operator, parts, ..
                } => self.commit_chain(value, operator, parts, status, uncertainty),
                spec => self.commit_plan_node(value, spec, status, uncertainty, phi_incoming),
            },
        }
    }

    /// Builds the node for one spec (§7.2 step 3).
    fn commit_plan_node(
        &mut self,
        value: u32,
        mut spec: Spec,
        mut status: SemanticNodeStatus,
        mut uncertainty: Option<SemanticUncertainty>,
        phi_incoming: Vec<u32>,
    ) {
        let children = spec_children(&spec);
        // §19.1: the depth budget is checked against the expression the
        // node would become, not against the traversal stack — the
        // memoized arena walk resolves leaves first, so a chain that is
        // arbitrarily deep in Java is one frame deep here. Cutting the
        // chain where the budget runs out keeps every child published
        // (§16.3: a residual keeps its operands) and bounds the
        // recursion the later generation stage would face.
        let depth = self.node_depth(&children);
        self.depths
            .insert(value, if self.depth_fits(depth) { depth } else { 1 });
        if !self.depth_fits(depth) {
            let limit = self.depth_ceiling;
            let message =
                format!("expression depth budget exhausted at SSA value v{value} (limit {limit})");
            self.note(
                Finding {
                    code: codes::RCV_EXPR_002,
                    message: message.clone(),
                    level: FindingLevel::Warning,
                },
                value,
            );
            uncertainty = Some(SemanticUncertainty::new(
                UncertaintyReason::LostSourceInformation,
                message.clone(),
                Vec::new(),
            ));
            status = SemanticNodeStatus::Partial;
            spec = Spec::Residual {
                reason: message,
                operands: children.clone(),
            };
        }
        let operands = self.operands_for(value, &children);
        let kind = kind_of(&spec, &operands);
        let effects = self.effects_of(value, &spec, &children, &kind);
        self.effects.insert(value, effects.clone());
        let expression_type = self.type_of_value(value);
        let provenance = self.provenance_for(value, InferenceKind::DerivedFromAnalysis);
        let use_count = self.def_use.use_count(ValueId(value));
        let id = SemanticIdBuilder::expression_id(self.context, value);
        let mut node = ExpressionNode {
            id: id.clone(),
            expression_kind: kind.clone(),
            expression_type,
            generic_signature: self.view_signature(value),
            operands: operands.clone(),
            properties: properties_of(&kind, &effects),
            provenance,
            status,
            // §12: a degradation without a reason is itself a defect, so
            // the residual's recorded reason becomes the uncertainty
            // whenever the plan did not carry one.
            uncertainty: uncertainty
                .or_else(|| residual_uncertainty(&spec, status))
                .into_iter()
                .collect(),
            side_effects: effects,
            bytecode_offset: self.value_offset(value),
            ssa_value: Some(value),
            use_count,
            inlining: InliningDecision::Inline,
        };
        node.inlining = inlining_decision(&node, self.options);
        self.note_parentheses(&kind, &children, &operands);
        self.record_local_slot(value, &id, &spec);
        self.publish(node);
        self.bindings.insert(value, id.clone());
        if !phi_incoming.is_empty() {
            self.phi_inputs.insert(id, phi_incoming);
        }
    }

    /// Expands a proven short-circuit chain into the left-nested `&&`/`||` tree
    /// Java parses it as (§9.1: operands stay in evaluation order, and the
    /// left nesting is `JLS 15.23`'s own associativity).
    fn commit_chain(
        &mut self,
        value: u32,
        operator: JavaOperator,
        parts: Vec<Child>,
        status: SemanticNodeStatus,
        uncertainty: Option<SemanticUncertainty>,
    ) {
        if parts.len() < 2 {
            self.commit_plan_node(
                value,
                Spec::Residual {
                    reason: "a short-circuit chain needs at least two operands".to_string(),
                    operands: parts,
                },
                SemanticNodeStatus::Partial,
                uncertainty,
                Vec::new(),
            );
            return;
        }
        if !self.depth_fits(self.node_depth(&parts)) {
            // §19.1: the budget cuts the chain into a residual that keeps its
            // operands rather than publishing unbounded nesting.
            self.commit_plan_node(
                value,
                Spec::Residual {
                    reason: String::new(),
                    operands: parts,
                },
                status,
                uncertainty,
                Vec::new(),
            );
            return;
        }
        let count = parts.len();
        let mut previous: Option<JavaExpressionId> = None;
        let mut aggregate = SideEffectSummary::pure();
        for part in parts.iter() {
            let operand = match part {
                Child::Ssa(id) => self.binding_of(*id),
                Child::Added(spec) => self.added_node(value, spec),
            };
            // §11.3: the chain observes exactly what its operands observe. It
            // evaluates them left to right and stops at the first one that
            // decides the result, so it contributes no effect of its own.
            aggregate = aggregate.merge(&self.child_effect(part));
            let Some(left) = previous else {
                previous = Some(operand);
                continue;
            };
            let kind = JavaExpressionKind::Binary { operator };
            let operands = vec![left, operand];
            self.note_parentheses(&kind, &[], &operands);
            let properties = properties_of(&kind, &aggregate);
            let ordinal = self.next_ordinal(value);
            let id = SemanticIdBuilder::synthetic_expression_id(self.context, value, ordinal);
            let provenance = self.provenance_for(value, InferenceKind::StructuralInference);
            let mut node = ExpressionNode {
                id: id.clone(),
                expression_kind: kind,
                expression_type: self.primitive_ref(PrimitiveType::Boolean),
                generic_signature: None,
                operands,
                properties,
                provenance,
                status,
                // Every node of the chain belongs to one expression, so §12
                // carries the degradation reason on all of them.
                uncertainty: uncertainty.clone().into_iter().collect(),
                side_effects: aggregate.clone(),
                bytecode_offset: self.value_offset(value),
                ssa_value: None,
                // The chain node is an operand of exactly one parent inside the
                // chain; the value's own use count applies to the top node.
                use_count: 1,
                inlining: InliningDecision::Inline,
            };
            node.inlining = inlining_decision(&node, self.options);
            self.publish(node);
            previous = Some(id);
        }
        let Some(id) = previous else {
            return;
        };
        if count > 1 {
            let use_count = self.def_use.use_count(ValueId(value));
            if let Some(node) = self.nodes.iter_mut().rev().find(|node| node.id == id) {
                node.use_count = use_count;
                node.inlining = inlining_decision(node, self.options);
            }
        }
        self.effects.insert(value, aggregate);
        self.bindings.insert(value, id);
    }

    /// Expands a recognized concatenation into the left-nested `+` chain
    /// Java spells it with (§13.1, §11.1: parts stay in evaluation order).
    fn commit_concat(
        &mut self,
        value: u32,
        parts: Vec<Child>,
        status: SemanticNodeStatus,
        uncertainty: Option<SemanticUncertainty>,
    ) {
        if parts.is_empty() {
            self.commit_plan_node(
                value,
                Spec::Residual {
                    reason: "concatenation has no parts".to_string(),
                    operands: Vec::new(),
                },
                SemanticNodeStatus::Partial,
                uncertainty,
                Vec::new(),
            );
            return;
        }
        let count = parts.len();
        if !self.depth_fits(self.node_depth(&parts)) {
            // §19.1 applies to the chain like to any other expression:
            // commit_plan_node degrades it to a residual that keeps the
            // parts instead of publishing a chain past the budget.
            self.commit_plan_node(
                value,
                Spec::Residual {
                    reason: String::new(),
                    operands: parts,
                },
                status,
                uncertainty,
                Vec::new(),
            );
            return;
        }
        let mut previous: Option<JavaExpressionId> = None;
        let mut aggregate = SideEffectSummary::pure();
        for part in parts.iter() {
            let operand = match part {
                Child::Ssa(id) => self.binding_of(*id),
                Child::Added(spec) => self.added_node(value, spec),
            };
            aggregate = aggregate.merge(&self.child_effect(part));
            let Some(left) = previous else {
                previous = Some(operand);
                continue;
            };
            // §13.1: `a + b + c` is a left-nested chain, so each extra
            // part consumes the chain built so far as its left operand.
            let kind = JavaExpressionKind::Binary {
                operator: JavaOperator::Add,
            };
            let operands = vec![left, operand];
            self.note_parentheses(&kind, &[], &operands);
            // Concatenation evaluates its parts in order and is not
            // proven total: a `null` receiver or a failing
            // `toString`/`valueOf` throws (§11.3).
            let effects = aggregate.merge(&SideEffectSummary::total_or_throws());
            let properties = properties_of(&kind, &effects);
            let ordinal = self.next_ordinal(value);
            let id = SemanticIdBuilder::synthetic_expression_id(self.context, value, ordinal);
            let provenance = self.provenance_for(value, InferenceKind::StructuralInference);
            let mut node = ExpressionNode {
                id: id.clone(),
                expression_kind: kind,
                expression_type: self.string_ref(),
                generic_signature: None,
                operands,
                properties,
                provenance,
                status,
                // Every node of the chain inherits the plan's local
                // uncertainty: §12 requires a degradation to carry its
                // reason, and the chain is one expression spread over
                // several nodes.
                uncertainty: uncertainty.clone().into_iter().collect(),
                side_effects: effects.clone(),
                bytecode_offset: self.value_offset(value),
                ssa_value: None,
                // The chain node is an operand of exactly one parent
                // inside the chain; the value's own use count is applied
                // to the top node after the loop.
                use_count: 1,
                inlining: InliningDecision::Inline,
            };
            node.inlining = inlining_decision(&node, self.options);
            self.publish(node);
            aggregate = effects;
            previous = Some(id);
        }
        let Some(id) = previous else {
            return;
        };
        if count > 1 {
            // The top chain node is the expression that explains `value`,
            // so §7.5 judges duplication by the value's use count.
            let use_count = self.def_use.use_count(ValueId(value));
            if let Some(node) = self.nodes.iter_mut().rev().find(|node| node.id == id) {
                node.use_count = use_count;
                node.inlining = inlining_decision(node, self.options);
            }
        }
        self.effects.insert(value, aggregate);
        self.bindings.insert(value, id);
    }

    /// Bytecode offset behind one SSA value, when the arena has it.
    fn value_offset(&self, value: u32) -> Option<u32> {
        self.ssa
            .value(ValueId(value))
            .map(|producer| producer.source.bytecode_offset)
    }

    /// Provenance of one published node (§4.3 rule 3: the offsets a node
    /// was derived from are never lost).
    fn provenance_for(&self, value: u32, inference: InferenceKind) -> SemanticOrigin {
        let context = self.context;
        let mut sources = vec![
            SourceOrigin::ssa(context, value),
            SourceOrigin::ir(context, value),
        ];
        if let Some(offset) = self.value_offset(value) {
            sources.push(SourceOrigin::bytecode(offset));
        }
        SemanticOrigin::new(sources, inference)
    }

    /// `java.lang.String`, the result type of a concatenation chain.
    fn string_ref(&mut self) -> JavaTypeRef {
        self.owner_ref("java/lang/String")
    }

    /// Resolves and returns the node of one guard operand (§8.3).
    ///
    /// A branch reads the local it tested, and the SSA pass can leave that read
    /// with no statement of its own: nothing walks to it, so it would arrive
    /// here unplanned and take a residual node, which §10 then has to wrap and
    /// §17 reports as unrecovered. Planning it spells the read the way every
    /// other read of the slot is spelled - with the name the source gave it.
    fn guard_operand(&mut self, value: u32) -> JavaExpressionId {
        self.resolve(value);
        self.binding_of(value)
    }

    /// Node id of one resolved value. A value that was never resolved
    /// gets a residual node here instead of an unresolvable reference
    /// (§17.1 check 2: every operand must resolve).
    fn binding_of(&mut self, value: u32) -> JavaExpressionId {
        if let Some(id) = self.bindings.get(&value) {
            return id.clone();
        }
        let plan = self.residual(
            Vec::new(),
            UncertaintyReason::MissingMetadata,
            format!("operand value v{value} was never resolved"),
            codes::RCV_EXPR_001,
        );
        self.commit(value, plan);
        self.bindings
            .get(&value)
            .cloned()
            .unwrap_or_else(|| SemanticIdBuilder::expression_id(self.context, value))
    }

    /// Resolves the operand list of one node (§11.1: the order of the
    /// list *is* the Java evaluation order).
    fn operands_for(&mut self, value: u32, children: &[Child]) -> Vec<JavaExpressionId> {
        children
            .iter()
            .map(|child| match child {
                Child::Ssa(id) => self.binding_of(*id),
                Child::Added(spec) => self.added_node(value, spec),
            })
            .collect()
    }

    /// Builds a node the JVM has no value for: an assignment target, a
    /// recipe literal, an `iinc` delta (§6.3: one expression may explain
    /// several SSA values, and Java sometimes spells more nodes than the
    /// IR has).
    fn added_node(&mut self, parent: u32, spec: &AddedSpec) -> JavaExpressionId {
        let ordinal = spec.ordinal();
        let id = SemanticIdBuilder::synthetic_expression_id(self.context, parent, ordinal);
        if self.bindings.values().any(|bound| *bound == id) || self.nodes.iter().any(|n| n.id == id)
        {
            return id.clone();
        }
        let (kind, mut effects, slot) = match spec {
            AddedSpec::LocalTarget { slot, offset, .. } => (
                JavaExpressionKind::VariableReference {
                    variable: None,
                    // A store target is spelled with the name the debug range
                    // gives the slot. `debug_name_for_store` reaches the range
                    // starting just after the store, which the plain lookup
                    // misses; a class stripped of debug info leaves it `None`
                    // and the projector renders a marker, never a guess (§8.10).
                    name: self
                        .input
                        .debug_name_for_store(*slot, *offset)
                        .map(|fact| fact.name.clone())
                        .or_else(|| synthetic_local_name(self.input, *slot, *offset)),
                },
                SideEffectSummary::pure(),
                Some(*slot),
            ),
            AddedSpec::FieldTarget {
                receiver,
                name,
                owner,
                ..
            } => {
                let receiver = *receiver;
                let on_this = self.is_this(receiver);
                let target = if on_this {
                    None
                } else {
                    Some(self.binding_of(receiver))
                };
                (
                    JavaExpressionKind::FieldAccess {
                        target: target.clone(),
                        owner: owner.clone(),
                        field: None,
                        name: name.clone(),
                        is_super: false,
                    },
                    read_like(Some(true)),
                    None,
                )
            }
            AddedSpec::StaticFieldTarget { name, owner, .. } => (
                JavaExpressionKind::FieldAccess {
                    target: None,
                    owner: owner.clone(),
                    field: None,
                    name: name.clone(),
                    is_super: false,
                },
                read_like(Some(false)),
                None,
            ),
            AddedSpec::ArrayTarget { .. } => (
                JavaExpressionKind::ArrayAccess,
                SideEffectSummary {
                    effects: vec![SideEffectKind::ArrayWrite],
                    is_pure: Some(false),
                    may_throw: Some(true),
                    observable_order_required: true,
                },
                None,
            ),
            AddedSpec::TextSegment { text, .. } => (
                JavaExpressionKind::Literal(JavaConstantSemantic::String(text.clone())),
                SideEffectSummary::pure(),
                None,
            ),
            AddedSpec::NumberSegment { value, .. } => {
                let constant = i32::try_from(*value).map_or(
                    JavaConstantSemantic::Long(*value),
                    JavaConstantSemantic::Int,
                );
                (
                    JavaExpressionKind::Literal(constant),
                    SideEffectSummary::pure(),
                    None,
                )
            }
            AddedSpec::NullLiteral { .. } => (
                JavaExpressionKind::Literal(JavaConstantSemantic::Null),
                SideEffectSummary::pure(),
                None,
            ),
            AddedSpec::BoolLiteral { value, .. } => (
                JavaExpressionKind::Literal(JavaConstantSemantic::Bool(*value)),
                SideEffectSummary::pure(),
                None,
            ),
            AddedSpec::CastArg { target, .. } => (
                JavaExpressionKind::Cast {
                    target: target.clone(),
                    explicit: true,
                },
                SideEffectSummary::pure(),
                None,
            ),
            AddedSpec::Guard { guard, .. } => match *guard {
                // §6.3: `flag ? a : b` spells its guard with the very
                // expression that produced `flag`, so no node is added —
                // `flag != 0` would be syntax the source never had, and
                // for a `boolean` it would not even compile.
                GuardCondition::Truth {
                    negated: false,
                    value,
                } => return self.guard_operand(value),
                GuardCondition::Truth { .. } => (
                    JavaExpressionKind::Unary {
                        operator: JavaOperator::LogicalNot,
                    },
                    SideEffectSummary::pure(),
                    None,
                ),
                GuardCondition::AgainstZero { operator, .. }
                | GuardCondition::AgainstNull { operator, .. }
                | GuardCondition::Relation { operator, .. } => (
                    JavaExpressionKind::Binary { operator },
                    SideEffectSummary::pure(),
                    None,
                ),
            },
        };
        let mut operands = Vec::new();
        if let JavaExpressionKind::FieldAccess {
            target: Some(target),
            ..
        } = &kind
        {
            operands.push(target.clone());
        }
        if let AddedSpec::ArrayTarget { array, index, .. } = spec {
            // The array and its index are the two values the JVM popped
            // first (§11.1 keeps that order).
            operands.push(self.binding_of(*array));
            operands.push(self.binding_of(*index));
        }
        if let AddedSpec::CastArg { operand, .. } = spec {
            operands.push(self.binding_of(*operand));
        }
        if let AddedSpec::Guard { guard, .. } = spec {
            // §8.3: the relation is spelled around the values the branch
            // consumed, left first (§11.1 keeps that order), and a test
            // against zero or null materializes the literal the opcode
            // implies but the IR never carries.
            for value in guard.values() {
                operands.push(self.guard_operand(value));
            }
            let implicit = match *guard {
                GuardCondition::AgainstZero { .. } => Some(AddedSpec::NumberSegment {
                    ordinal: self.next_ordinal(parent),
                    value: 0,
                }),
                GuardCondition::AgainstNull { .. } => Some(AddedSpec::NullLiteral {
                    ordinal: self.next_ordinal(parent),
                }),
                GuardCondition::Truth { .. } | GuardCondition::Relation { .. } => None,
            };
            if let Some(implicit) = implicit {
                operands.push(self.added_node(parent, &implicit));
            }
        }
        // §11.2 with §7.5 rows 4-6: an added node is spelled around SSA values
        // it does not own, so it may not claim more purity than they allow.
        // `this.content == null` reads a field, and a field read is recorded as
        // shared-and-possibly-throwing; `foo().field = x` evaluates `foo()`
        // before the write; `a[i] = x` evaluates `a` and `i` first, so a node
        // that reads like `a[i]` while hiding that `a` is a `newarray` drops an
        // effect its own operand declares (the `new int[] { 1, 2 }` shape).
        // Leaving any of those behind is what `check_side_effects` rejects, and
        // the class then degrades to `Failed` instead of reporting a partial
        // method.
        //
        // Aggregating exactly `spec.dependencies()` is what makes the node agree
        // with its parent: `child_effect` charges the parent with the same base
        // effect plus the same dependencies, so the two sides can no longer
        // diverge. Targets that read no value (a local store, a static field,
        // a literal) have no dependencies and therefore keep their own effect
        // as the whole story - inheriting the *stored* value's flags there would
        // suppress the target's inlining and cost entire statement chains, e.g.
        // an enum's `<clinit>`.
        for dependency in spec.dependencies() {
            let summary = self
                .effects
                .get(&dependency)
                .cloned()
                .unwrap_or_else(SideEffectSummary::unknown);
            effects = effects.merge(&summary);
        }
        let expression_type = match spec {
            AddedSpec::Guard { .. } => self.primitive_ref(PrimitiveType::Boolean),
            _ => JavaTypeRef::unknown(),
        };
        // §10.3 applies to an added node exactly as to a planned one: the
        // validator re-derives the requirement from the published graph, and a
        // parent published without the record fails the whole method. Today the
        // mint gate never spells a guard over a value that needs the pair, so
        // this records nothing the jar can see. It is kept because the gate is a
        // quality rule, not a correctness one: the day an unshaped branch operand
        // recovers into a shape, `unknown == null` becomes a mintable chain, and
        // a fold that then deleted `handleConfigChanged` would be a defect this
        // line already prevents.
        self.note_parentheses(&kind, &[], &operands);
        let properties = properties_of(&kind, &effects);
        let provenance = self.provenance_for(parent, InferenceKind::StructuralInference);
        let mut node = ExpressionNode {
            id: id.clone(),
            expression_kind: kind,
            expression_type,
            generic_signature: None,
            operands,
            properties,
            provenance,
            status: SemanticNodeStatus::Complete,
            uncertainty: Vec::new(),
            side_effects: effects,
            bytecode_offset: self.value_offset(parent),
            ssa_value: None,
            use_count: 0,
            inlining: InliningDecision::Inline,
        };
        node.inlining = inlining_decision(&node, self.options);
        if let Some(slot) = slot {
            self.local_slots.insert(id.clone(), slot);
        }
        self.publish(node);
        id
    }

    /// Adds one node, charging the allocation budget and enforcing the
    /// node cap (§19.3: a cap stops expansion, it never deletes what was
    /// already recovered, and it never leaves a reference dangling).
    fn publish(&mut self, node: ExpressionNode) {
        let located = node.ssa_value.unwrap_or(u32::MAX);
        let count = u32::try_from(self.nodes.len()).unwrap_or(u32::MAX);
        if self.stop.is_none()
            && self
                .limits
                .check_ast_nodes(count.saturating_add(1))
                .is_err()
        {
            let limit = self.limits.max_ast_nodes;
            self.note(
                Finding {
                    code: codes::RCV_RES_001,
                    message: format!("expression node cap {limit} exhausted"),
                    level: FindingLevel::Warning,
                },
                located,
            );
            self.stop = Some(format!("expression node cap {limit} exhausted"));
        }
        if self.stop.is_none() {
            let charged = self.budget.charge(NODE_COST_BYTES);
            if charged.is_err() {
                self.note(
                    Finding {
                        code: codes::RCV_RES_001,
                        message: "recovery allocation budget exhausted".to_string(),
                        level: FindingLevel::Warning,
                    },
                    located,
                );
                self.stop = Some("recovery allocation budget exhausted".to_string());
            }
        }
        self.nodes.push(node);
    }

    /// Records the local slot a variable node reads, which is the only
    /// place the slot is known (JRX-M4-007 §7: naming needs it, and only
    /// this stage sees which node came from which `LocalLoad`).
    fn record_local_slot(&mut self, value: u32, id: &JavaExpressionId, spec: &Spec) {
        if !matches!(
            spec,
            Spec::Plain(JavaExpressionKind::VariableReference { .. })
        ) {
            return;
        }
        let ssa = self.ssa;
        let slot = match ssa
            .value(ValueId(value))
            .map(|producer| &producer.operation)
        {
            Some(IrOperation::LocalLoad { index }) => *index,
            Some(IrOperation::BlockParam {
                which: BlockParamSource::Local(index),
                ..
            }) => *index,
            _ => return,
        };
        self.local_slots.insert(id.clone(), slot);
    }

    /// Decides the parentheses one node's children need (§10.3, §10.4).
    ///
    /// The decision is recorded on the graph rather than baked into a
    /// rendered string, so the generator cannot re-derive it differently
    /// and the conservative clause of §10.4 stays auditable.
    fn note_parentheses(
        &mut self,
        kind: &JavaExpressionKind,
        _children: &[Child],
        operands: &[JavaExpressionId],
    ) {
        if !self.options.preserve_parentheses {
            return;
        }
        let parent = PrecedenceProfile::of(kind);
        if parent.precedence.is_none() {
            return;
        }
        let positions = operand_parenthesis_positions(kind);
        let decisions: Vec<(ParenthesesDecision, JavaExpressionId)> = positions
            .into_iter()
            .filter_map(|(position, on_left)| {
                let operand = operands.get(position)?.clone();
                let child = self.nodes.iter().find(|node| node.id == operand)?;
                let profile = PrecedenceProfile::of(&child.expression_kind);
                let decision = OperatorTable::needs_parentheses(&parent, &profile, on_left);
                decision.is_required().then_some((decision, operand))
            })
            .collect();
        for (decision, operand) in decisions {
            if decision.is_conservative() {
                self.note(
                    Finding {
                        code: codes::RCV_EXPR_005,
                        message: format!(
                            "parentheses kept around {} because its precedence is not established",
                            operand.as_str()
                        ),
                        level: FindingLevel::Info,
                    },
                    u32::MAX,
                );
            }
            self.parenthesized.insert(operand);
        }
    }

    /// Side effects of one node: its own operation plus everything its
    /// children do (§11.3: a parent never claims more purity than its
    /// children can support).
    fn effects_of(
        &mut self,
        value: u32,
        spec: &Spec,
        children: &[Child],
        _kind: &JavaExpressionKind,
    ) -> SideEffectSummary {
        let ssa = self.ssa;
        let mut summary = match ssa
            .value(ValueId(value))
            .map(|producer| &producer.operation)
        {
            Some(IrOperation::Constant(_))
            | Some(IrOperation::LocalLoad { .. })
            | Some(IrOperation::BlockParam { .. })
            | Some(IrOperation::Phi { .. })
            | Some(IrOperation::ExceptionFlow { .. }) => SideEffectSummary::pure(),
            Some(IrOperation::LocalStore { .. }) | Some(IrOperation::Increment { .. }) => {
                // Writing a local is observable to the rest of the method
                // but allocates nothing and calls nothing: it is not pure,
                // and it is not one of the §11.2 effect kinds.
                SideEffectSummary {
                    effects: Vec::new(),
                    is_pure: Some(false),
                    may_throw: Some(false),
                    observable_order_required: true,
                }
            }
            Some(IrOperation::Algebraic { opcode, .. }) => algebraic_effect(*opcode),
            Some(IrOperation::Field { kind, .. }) => field_effect(*kind),
            Some(IrOperation::Array { kind, .. }) => array_effect(kind),
            Some(IrOperation::ObjectCreation { .. }) => {
                SideEffectSummary::of(SideEffectKind::ObjectAllocation)
            }
            Some(IrOperation::Call { .. }) => invocation_effect(spec),
            None => SideEffectSummary::unknown(),
        };
        for child in children {
            let child_summary = self.child_effect(child);
            summary = summary.merge(&child_summary);
        }
        summary
    }

    /// Effects established for one operand child (§11.3).
    ///
    /// An added node inherits everything its own operand values do: the
    /// target of `foo().field = x` is not just a field write, because
    /// evaluating the receiver runs `foo()` first.
    fn child_effect(&mut self, child: &Child) -> SideEffectSummary {
        match child {
            Child::Ssa(id) => self
                .effects
                .get(id)
                .cloned()
                .unwrap_or_else(SideEffectSummary::unknown),
            Child::Added(spec) => {
                let mut summary = added_effect(spec);
                for dependency in spec.dependencies() {
                    let inner = self
                        .effects
                        .get(&dependency)
                        .cloned()
                        .unwrap_or_else(SideEffectSummary::unknown);
                    summary = summary.merge(&inner);
                }
                summary
            }
        }
    }

    /// Whether a `checkcast` after a call is the compiler's text, not the
    /// source's.
    ///
    /// `LOOKUP.get(key)` on a `Map<String, String>` compiles to the call plus
    /// `checkcast String`: the erased return is `Object` and javac restores
    /// the type argument (JLS 5.5). The cast is provably inserted when the
    /// call is a standard-library generic method and the receiver's own
    /// signature states a type argument whose erasure is the target. A raw
    /// receiver, a wildcard argument or a receiver that is itself a call
    /// proves nothing, and the cast stays (§9.4: omission needs proof).
    fn generic_call_cast_is_proven(&self, operand: u32, target: &str, call_offset: u32) -> bool {
        let Some(producer) = self.ssa.value(ValueId(operand)) else {
            return false;
        };
        let IrOperation::Call { kind, site, inputs } = &producer.operation else {
            return false;
        };
        if !matches!(kind, InvokeKind::Virtual | InvokeKind::Interface) {
            return false;
        }
        let Some(owner) = site.owner.as_deref() else {
            return false;
        };
        let Some(position) =
            super::model::generic_return_argument(owner, &site.name, &site.descriptor)
        else {
            return false;
        };
        let Some(receiver) = inputs.first() else {
            return false;
        };
        // A view-call receiver (the synthetic iterator) is typed by the same
        // synthesized signature its declaration answers to - agreement across
        // the slot's stores included. Asking anything else here could drop a
        // cast the raw declaration still needs (JLS 6.4, §9.4). A read of the
        // slot is forwarded to the value it stores, so the question follows
        // the store when SSA kept the load spelling.
        let asked = match self
            .ssa
            .value(ValueId(receiver.0))
            .map(|producer| &producer.operation)
        {
            Some(IrOperation::LocalLoad { index }) => self
                .stored_value_of(*index, call_offset)
                .unwrap_or(receiver.0),
            _ => receiver.0,
        };
        let Some(signature) = (match self
            .ssa
            .value(ValueId(asked))
            .map(|producer| &producer.operation)
        {
            Some(IrOperation::Call { .. }) => self.view_signature(asked),
            _ => self.receiver_signature(receiver.0, call_offset, 0),
        }) else {
            return false;
        };
        let Some(arguments) = super::model::signature_type_arguments(&signature) else {
            return false;
        };
        arguments
            .get(position)
            .and_then(|argument| argument.as_deref())
            == Some(target)
    }

    /// The value the latest store into a slot before one read wrote: the
    /// declaration the read answers to. A later store owns the slot from its
    /// offset on (JLS 6.4); the agreement across *all* the slot's stores is
    /// asked separately, of the value found here.
    fn stored_value_of(&self, slot: u16, offset: u32) -> Option<u32> {
        let mut found: Option<(u32, u32)> = None;
        for block in &self.ssa.blocks {
            for operation in &block.operations {
                let Some(stored) = self.ssa.value(*operation) else {
                    continue;
                };
                let IrOperation::LocalStore {
                    index,
                    value: stored_value,
                } = &stored.operation
                else {
                    continue;
                };
                if *index != slot {
                    continue;
                }
                let Some(start) = self.value_offset(operation.0) else {
                    continue;
                };
                if start > offset {
                    continue;
                }
                if found.is_none_or(|(at, _)| start >= at) {
                    found = Some((start, stored_value.0));
                }
            }
        }
        found.map(|(_, value)| value)
    }

    /// Whether every store into the slots this view value was stored into
    /// synthesizes the same view signature. javac hands one slot to
    /// consecutive loops, so the declaration answers to *all* the values the
    /// slot ever held: two lifetimes over differently-typed collections prove
    /// no single declaration type, and the cast stays (§9.4).
    fn view_stores_agree(&self, value: u32) -> bool {
        let mut slots: Vec<u16> = Vec::new();
        for block in &self.ssa.blocks {
            for operation in &block.operations {
                let Some(stored) = self.ssa.value(*operation) else {
                    continue;
                };
                let IrOperation::LocalStore {
                    index,
                    value: stored_value,
                } = &stored.operation
                else {
                    continue;
                };
                if stored_value.0 == value && !slots.contains(index) {
                    slots.push(*index);
                }
            }
        }
        let mut signature: Option<String> = None;
        for block in &self.ssa.blocks {
            for operation in &block.operations {
                let Some(stored) = self.ssa.value(*operation) else {
                    continue;
                };
                let IrOperation::LocalStore {
                    index,
                    value: stored_value,
                } = &stored.operation
                else {
                    continue;
                };
                if !slots.contains(index) {
                    continue;
                }
                // Only a view store speaks to the view declaration's type; a
                // later lifetime that stores something else reads it through
                // its own calls, never through the view's `next()`.
                let Some(live) = self.view_signature_unchecked(stored_value.0) else {
                    continue;
                };
                if signature.is_some() && signature.as_ref() != Some(&live) {
                    return false;
                }
                signature = Some(live);
            }
        }
        true
    }

    /// The generic signature of a call receiver, when the receiver's declared
    /// type is stated exactly: a local's `LocalVariableTypeTable` row or an
    /// own-class field's `Signature` attribute. A receiver that is itself a
    /// view call (`metadata.entrySet().iterator()`) is read one link further:
    /// the view carries the collection's arguments on, so its signature is
    /// synthesized from the receiver's own (`collection_view_signature`).
    /// Any other producer (a cast, a merge) has no such statement to read.
    ///
    /// SSA hands a read the very value the store wrote, so the receiver of
    /// `copy.get(0)` is the allocation the declaration stored, not a load of
    /// the slot. The source still reads it through the local, and the slot
    /// that store wrote - live at the call - states the type the call site
    /// sees; two stores into differently-typed slots prove nothing.
    fn receiver_signature(&self, value: u32, call_offset: u32, depth: usize) -> Option<String> {
        let producer = self.ssa.value(ValueId(value))?;
        let offset = self.value_offset(value)?;
        match &producer.operation {
            IrOperation::LocalLoad { index } => self.local_signature(*index, offset),
            IrOperation::BlockParam {
                which: BlockParamSource::Local(index),
                ..
            } => self.local_signature(*index, offset),
            IrOperation::Field {
                kind: FieldAccessKind::Get | FieldAccessKind::GetStatic,
                access,
                ..
            } if access.owner == self.input.owner_class => {
                self.input.field_signatures.get(&access.name).cloned()
            }
            IrOperation::Call { kind, site, inputs } if depth < 3 => {
                if !matches!(kind, InvokeKind::Virtual | InvokeKind::Interface) {
                    return None;
                }
                let owner = site.owner.as_deref()?;
                let receiver = inputs.first()?;
                let base = self.receiver_signature(receiver.0, call_offset, depth + 1)?;
                super::model::collection_view_signature(owner, &site.name, &base)
            }
            _ => {
                let mut signature = None;
                for block in &self.ssa.blocks {
                    for operation in &block.operations {
                        let Some(stored) = self.ssa.value(*operation) else {
                            continue;
                        };
                        let IrOperation::LocalStore {
                            index,
                            value: stored_value,
                        } = &stored.operation
                        else {
                            continue;
                        };
                        if stored_value.0 != value {
                            continue;
                        }
                        let Some(live) = self.local_signature(*index, call_offset) else {
                            continue;
                        };
                        if signature.is_some() && signature.as_ref() != Some(&live) {
                            return None;
                        }
                        signature = Some(live);
                    }
                }
                signature
            }
        }
    }

    /// The synthesized signature of a collection view result, when the value
    /// is a view call (`iterator`, `entrySet`, ...) whose receiver's own
    /// signature is provable - and every store into the slots the value was
    /// stored into agrees on it. The view carries the receiver's arguments on
    /// (`collection_view_signature`); a raw or unprovable receiver yields
    /// `None` and the erased result type stands (§9.4).
    fn view_signature(&self, value: u32) -> Option<String> {
        self.view_signature_unchecked(value)
            .filter(|_| self.view_stores_agree(value))
    }

    /// The view signature one value proves on its own, before the slot
    /// agreement is asked; the agreement walk reads this of every store so it
    /// does not recurse into itself.
    fn view_signature_unchecked(&self, value: u32) -> Option<String> {
        let producer = self.ssa.value(ValueId(value))?;
        let IrOperation::Call { kind, site, inputs } = &producer.operation else {
            return None;
        };
        if !matches!(kind, InvokeKind::Virtual | InvokeKind::Interface) {
            return None;
        }
        let owner = site.owner.as_deref()?;
        let offset = self.value_offset(value)?;
        let receiver = inputs.first()?;
        let base = self.receiver_signature(receiver.0, offset, 0)?;
        super::model::collection_view_signature(owner, &site.name, &base)
    }

    /// The `LocalVariableTypeTable` row live at one read of a slot; the
    /// `LocalVariableTable` row beside it carries the erased descriptor and
    /// proves no type argument (JVMS 4.7.13/4.7.14).
    fn local_signature(&self, slot: u16, offset: u32) -> Option<String> {
        self.input
            .debug_variables
            .iter()
            .find(|fact| {
                fact.slot == slot
                    && fact.from_type_table
                    && offset >= fact.start_offset
                    && offset < fact.start_offset + fact.length
            })
            .map(|fact| fact.descriptor.clone())
    }

    /// Type reference for one SSA value, from M3's conclusion when it has
    /// one and from the lifted result type otherwise (§9.1).
    fn type_of_value(&mut self, value: u32) -> JavaTypeRef {
        let context = self.context;
        // A collection view carries its receiver's type arguments on
        // (`List<E>.iterator()` is `Iterator<E>`), and the synthetic iterator
        // of an enhanced `for` has no debug row of its own: the view's
        // synthesized signature is the only statement of its type, more
        // precise than the erased call result the lifting recorded (§4.6).
        if let Some(signature) = self.view_signature(value) {
            let own_tail = self
                .input
                .owner_class
                .rsplit('/')
                .next()
                .unwrap_or_default();
            if let Some(display) = super::model::signature_display_in(&signature, own_tail) {
                return JavaTypeRef::raw_fallback(display);
            }
        }
        // A field read carries the descriptor the constant pool recorded, and a
        // local read carries the one the `LocalVariableTable` recorded, and
        // either is more precise than anything the type analysis can give back:
        // the verifier folds boolean/byte/char/short into `int` (JVMS 2.3.6), so
        // a `[[B` field or parameter would otherwise type as `int[][]` and the
        // source it feeds would refuse to assign (§4.4). A parameter reaches the
        // recovery as the entry block's own local parameter rather than as a
        // load, so both spellings of "read this slot" are asked (JRX-M4-007
        // §6.2). A row sourced from the `LocalVariableTypeTable` holds a generic
        // signature instead of a descriptor, so it is not this evidence.
        let recorded = match self.ssa.value(ValueId(value)).map(|p| &p.operation) {
            Some(IrOperation::Field {
                kind: FieldAccessKind::Get | FieldAccessKind::GetStatic,
                access,
                ..
            }) => Some(access.descriptor.clone()),
            Some(IrOperation::LocalLoad { index }) => {
                local_descriptor(self.input, *index, self.value_offset(value))
            }
            Some(IrOperation::BlockParam {
                which: BlockParamSource::Local(index),
                ..
            }) => local_descriptor(self.input, *index, self.value_offset(value)),
            _ => None,
        };
        if let Some(descriptor) = recorded
            && let Some(reference) = register_descriptor_ref(
                self.types,
                context,
                &descriptor,
                TypeOrigin::ClassDescriptor,
            )
        {
            return reference;
        }
        if let Some(state) = self.input.type_state(value).cloned() {
            return type_ref_from_state(self.types, context, &state);
        }
        let result = self
            .ssa
            .value(ValueId(value))
            .and_then(|producer| producer.result_type.clone());
        match result {
            Some(ty) => verification_type_ref(self.types, context, &ty, TypeOrigin::M3TypeAnalysis),
            None => JavaTypeRef::unknown(),
        }
    }

    /// Reference for one internal class name mentioned by the input.
    fn owner_ref(&mut self, internal_name: &str) -> JavaTypeRef {
        let context = self.context;
        register_internal_name(
            self.types,
            context,
            internal_name,
            TypeOrigin::ClassDescriptor,
        )
    }

    /// Reference for a CP class/array name used as a `checkcast` or `instanceof`
    /// target. Array descriptors (`[B`, `[[I`, etc.) are decoded into the Java
    /// array type the source would write (JVM 4.4.8, §9.4).
    fn class_or_array_ref(&mut self, internal_name: &str) -> JavaTypeRef {
        let context = self.context;
        register_class_or_array_ref(
            self.types,
            context,
            internal_name,
            TypeOrigin::ClassDescriptor,
        )
    }

    /// Reference for one primitive type.
    fn primitive_ref(&mut self, primitive: PrimitiveType) -> JavaTypeRef {
        let context = self.context;
        register_kind(
            self.types,
            context,
            JavaTypeKind::Primitive(primitive),
            TypeOrigin::M3TypeAnalysis,
        )
    }

    /// Whether one SSA value is the receiver read from slot zero.
    fn is_this(&self, value: u32) -> bool {
        if self.input.method_is_static {
            return false;
        }
        matches!(
            self.ssa
                .value(ValueId(value))
                .map(|producer| &producer.operation),
            Some(IrOperation::LocalLoad { index: 0 })
        )
    }

    /// Returns `Some(bool)` when the SSA value is an `Int(0)` or `Int(1)`
    /// constant, used to render `false`/`true` where Java expects boolean.
    fn bool_constant_value(&self, id: u32) -> Option<bool> {
        match self.ssa.value(ValueId(id)).map(|v| &v.operation) {
            Some(IrOperation::Constant(IrConstant::Int(0))) => Some(false),
            Some(IrOperation::Constant(IrConstant::Int(1))) => Some(true),
            _ => None,
        }
    }

    /// Whether one SSA value is the instance receiver `this` at a *call site*.
    ///
    /// Two producers spell `this`: a re-read of slot zero
    /// (`LocalLoad { index: 0 }`) and — before any store, as in a constructor's
    /// `super(...)` / `this(...)` delegation — the entry parameter for slot zero
    /// (`BlockParam { which: Local(0) }`, typed `UninitializedThis`). A call must
    /// accept both, or a chained constructor call loses its receiver, keeps
    /// `InvocationSurface::Call` and degrades to an unknown expression (§8.8).
    ///
    /// This is deliberately separate from [`Self::is_this`]: field access relies
    /// on the narrow form staying `false` for the entry parameter so it renders
    /// an explicit `this.field`, which a bare field name would make ambiguous
    /// when a parameter shadows the field.
    fn is_this_receiver(&self, value: u32) -> bool {
        if self.input.method_is_static {
            return false;
        }
        matches!(
            self.ssa
                .value(ValueId(value))
                .map(|producer| &producer.operation),
            Some(IrOperation::LocalLoad { index: 0 })
                | Some(IrOperation::BlockParam {
                    which: BlockParamSource::Local(0),
                    ..
                })
        )
    }

    /// Whether one SSA value is a freshly created object reference.
    fn is_creation(&self, value: u32) -> bool {
        matches!(
            self.ssa
                .value(ValueId(value))
                .map(|producer| &producer.operation),
            Some(IrOperation::ObjectCreation { .. })
        )
    }

    /// Type reference for one verification type (§9.1).
    fn type_ref_of(&mut self, value: &VerificationType) -> JavaTypeRef {
        let context = self.context;
        verification_type_ref(self.types, context, value, TypeOrigin::M3TypeAnalysis)
    }

    /// Human-readable name of one verification type, for messages.
    fn display_of(&mut self, value: &VerificationType) -> String {
        self.type_ref_of(value)
            .display_name
            .unwrap_or_else(|| "<unknown>".to_string())
    }

    /// Reference to a one-dimensional array of an already built
    /// component type (§8.6: `new T[n]` needs the array type, not the
    /// component type).
    fn array_ref(&mut self, component: JavaTypeRef, dimensions: u16) -> JavaTypeRef {
        let context = self.context;
        register_kind(
            self.types,
            context,
            JavaTypeKind::Array(JavaArrayType {
                component_type: component,
                dimensions,
            }),
            TypeOrigin::ClassDescriptor,
        )
    }

    /// §12.2 read backwards: the plan for a merge whose two arms are the
    /// boolean constants, which is a branch test used as a value.
    ///
    /// javac compiles `boolean stale = a > b;` into a branch on the test with
    /// `iconst_1` on one edge and `iconst_0` on the other, so the merge of the
    /// two constants carries no choice the source made: the `?:` is the JVM's
    /// way of materialising a condition, not Java's way of picking a value.
    /// `then_value` says what the guard yields where it holds, so `true` there
    /// makes the value the test itself and `false` makes it the test read on the
    /// other edge, which §8.3 already knows how to re-spell with the opposite
    /// operator. Printing the ternary instead leaves `a <= b ? 0 : 1` at a
    /// `boolean` declaration: unfaithful, and not a conversion Java writes.
    fn boolean_test_of(&mut self, fact: &TernaryFact) -> Option<Plan> {
        if !self.merge_receives_boolean(fact.phi) {
            return None;
        }
        let then = self.bool_constant_value(fact.then_value)?;
        let other = self.bool_constant_value(fact.else_value)?;
        if then == other {
            return None;
        }
        let guard = if then {
            fact.guard
        } else {
            invert_guard_relation(fact.guard)
        };
        Some(match guard {
            // The tested value is already the boolean, so the merge explains no
            // node of its own (§6.3).
            GuardCondition::Truth {
                value,
                negated: false,
            } => Plan::alias(value),
            GuardCondition::Truth { value, .. } => Plan::node(Spec::Unary {
                operator: JavaOperator::LogicalNot,
                operand: Child::Ssa(value),
            }),
            GuardCondition::Relation {
                operator,
                left,
                right,
            } => Plan::node(Spec::Binary {
                operator,
                left: Child::Ssa(left),
                right: Child::Ssa(right),
            }),
            // What the opcode compares against lives in the jump and not in the
            // IR, so it enters as the literal Java writes (§8.3).
            GuardCondition::AgainstZero { operator, value } => Plan::node(Spec::Binary {
                operator,
                left: Child::Ssa(value),
                right: Child::Added(AddedSpec::NumberSegment {
                    ordinal: self.next_ordinal(value),
                    value: 0,
                }),
            }),
            GuardCondition::AgainstNull { operator, value } => Plan::node(Spec::Binary {
                operator,
                left: Child::Ssa(value),
                right: Child::Added(AddedSpec::NullLiteral {
                    ordinal: self.next_ordinal(value),
                }),
            }),
        })
    }

    /// Whether a merge of the two boolean constants is the JVM's spelling of a
    /// test rather than a `?:` the source wrote.
    ///
    /// The arms cannot tell the two apart: `iconst_1` is how both `true` and `1`
    /// reach the stack, because only the verification type collapses `boolean`
    /// into `int` (JVMS 2.3.6) while the source's own type survives in the debug
    /// row (JVMS 4.7.13). So the question goes to where the value lands: a
    /// `boolean` local
    /// means the source wrote the test and let the JVM materialise it, while
    /// `cond ? 1 : 0` handed to an `int` parameter has no such local and keeps
    /// its ternary (§8.3). Reads of that same local belong to the same lifetime;
    /// a merge that flows anywhere else - into another merge, into a call - stays
    /// a ternary, because the rule only collapses what the metadata proves.
    fn merge_receives_boolean(&self, phi: u32) -> bool {
        let Some(def_use) = self.input.def_use.as_ref() else {
            return false;
        };
        let uses = def_use.uses_of(ValueId(phi));
        let slot_of = |access: &UseSite| match self.ssa.value(access.user) {
            Some(producer) => match &producer.operation {
                IrOperation::LocalStore { index, .. } | IrOperation::LocalLoad { index } => {
                    Some(*index)
                }
                _ => None,
            },
            None => None,
        };
        !uses.is_empty()
            && uses.iter().all(|access| {
                slot_of(access).is_some_and(|slot| {
                    matches!(
                        slot_boolean_evidence(self.input, slot),
                        BooleanEvidence::Boolean
                    )
                })
            })
    }

    /// Plans one SSA value (§7.2 step 2, §8).
    ///
    /// The order of the three pre-checks is load-bearing: a folded value
    /// (§8.8, §13.1) and a proven ternary (§12.2) both replace the shape
    /// its own operation would suggest, and only after they miss does
    /// the operation get read on its own terms.
    fn plan_for(&mut self, value: u32) -> Plan {
        let ssa = self.ssa;
        let Some(producer) = ssa.value(ValueId(value)) else {
            return self.residual(
                Vec::new(),
                UncertaintyReason::MissingMetadata,
                format!("SSA value v{value} is not present in the arena"),
                codes::RCV_EXPR_001,
            );
        };
        if let Some(anchor) = self.folds.anchor(value) {
            // §6.3: one expression explains several SSA values, so the
            // folded value gets no node of its own.
            return Plan::alias(anchor);
        }
        if let Some(fact) = self.ternaries.chains.get(&value).cloned() {
            // §9.1: every operand is a test the IR never carries as a value, so
            // each one enters as an added guard node and gets its relation back
            // from the opcode of the branch that tested it.
            let parts = fact
                .guards
                .iter()
                .map(|guard| {
                    let ordinal = self.next_ordinal(value);
                    Child::Added(AddedSpec::Guard {
                        ordinal,
                        guard: *guard,
                    })
                })
                .collect();
            return Plan::node(Spec::Chain {
                operator: fact.operator,
                parts,
            });
        }
        if let Some(fact) = self.ternaries.recovered.get(&value).cloned() {
            // A merge of `true`/`false` is a condition used as a value, which is
            // the test and not a ternary (§12.2 read backwards).
            if let Some(test) = self.boolean_test_of(&fact) {
                return test;
            }
            // §8.3: the guard is the one operand the IR cannot hand over
            // as a value, so it enters as an added node and gets its
            // relation back from the branch opcode.
            let ordinal = self.next_ordinal(value);
            return Plan::node(Spec::Conditional {
                condition: Child::Added(AddedSpec::Guard {
                    ordinal,
                    guard: fact.guard,
                }),
                then_value: Child::Ssa(fact.then_value),
                else_value: Child::Ssa(fact.else_value),
            });
        }
        let offset = producer.source.bytecode_offset;
        match &producer.operation {
            IrOperation::Constant(constant) => self.plan_constant(value, constant.clone()),
            IrOperation::LocalLoad { index } => self.plan_local(*index, offset),
            IrOperation::LocalStore {
                index,
                value: stored,
            } => {
                let slot = *index;
                let stored = stored.0;
                let ordinal = self.next_ordinal(value);
                Plan::node(Spec::Assignment {
                    target: Child::Added(AddedSpec::LocalTarget {
                        ordinal,
                        slot,
                        offset,
                    }),
                    value: Child::Ssa(stored),
                })
            }
            IrOperation::Increment { index, delta, .. } => {
                let slot = *index;
                let delta = *delta;
                let ordinal = self.next_ordinal(value);
                let target = Child::Added(AddedSpec::LocalTarget {
                    ordinal,
                    slot,
                    offset,
                });
                let spec = match delta {
                    // §15.1: the value an `iinc` produces is the updated
                    // one, which is exactly what `++x` evaluates to;
                    // `x++` would be the *previous* value and is
                    // therefore never guessed from this operation.
                    1 => Spec::Unary {
                        operator: JavaOperator::PreIncrement,
                        operand: target,
                    },
                    -1 => Spec::Unary {
                        operator: JavaOperator::PreDecrement,
                        operand: target,
                    },
                    other => {
                        let amount = other.checked_abs().unwrap_or(other);
                        let operator = if other > 0 {
                            JavaOperator::AddAssign
                        } else {
                            JavaOperator::SubtractAssign
                        };
                        let value_ordinal = self.next_ordinal(value);
                        Spec::Compound {
                            operator,
                            target,
                            value: Child::Added(AddedSpec::NumberSegment {
                                ordinal: value_ordinal,
                                value: amount,
                            }),
                        }
                    }
                };
                Plan::node(spec)
            }
            IrOperation::Algebraic {
                opcode,
                inputs,
                outputs: _,
                mnemonic: _,
            } => self.plan_algebraic(value, *opcode, inputs.clone(), offset),
            IrOperation::Field {
                kind,
                access,
                inputs,
            } => self.plan_field(value, *kind, access.clone(), inputs.clone()),
            IrOperation::Array { kind, inputs } => {
                self.plan_array(value, kind.clone(), inputs.clone())
            }
            IrOperation::Call { kind, site, inputs } => {
                self.plan_call(value, *kind, site.clone(), inputs.clone(), offset)
            }
            IrOperation::ObjectCreation { .. } => {
                // A creation with no reachable `<init>` cannot be written
                // as `new T(...)`; the operation is still reported with
                // its offset so the reader sees what was lost (§16.3).
                let message =
                    format!("object creation at offset {offset} is not paired with an initializer");
                self.residual(
                    Vec::new(),
                    UncertaintyReason::LostSourceInformation,
                    message,
                    codes::RCV_EXPR_001,
                )
            }
            IrOperation::Phi { incoming } => {
                // §7.4 exception: a merge of writes to one local slot *is* a
                // read of that local. SSA copy-propagates the loads into the
                // merge, so `switch (k) { case 1: result = 10; ... }
                // return result;` arrives here as a merge of the three stored
                // values with no load anywhere; the source spelled it
                // `result`, and the slot's value at the merge is exactly what
                // the merge holds.
                if let Some(slot) = merged_local_slot(self.ssa, incoming)
                    && self.local_name(slot, offset).is_some()
                {
                    return self.plan_local(slot, offset);
                }
                // §7.4 read with the SSA index: a merge keyed by a local slot
                // is the slot's value here even when an arm only carries the
                // previous version forward (`if (c) { x = ...; } return x;`):
                // every write stays a statement of its own, so the merge reads
                // as the slot's name rather than a value no expression explains.
                if let Some((_, SsaKey::Local(slot))) = self
                    .ssa
                    .phi_index
                    .iter()
                    .find(|(_, phi)| phi.0 == value)
                    .map(|(key, _)| key)
                    && self.local_name(*slot, offset).is_some()
                {
                    return self.plan_local(*slot, offset);
                }
                let incoming: Vec<u32> = incoming.iter().map(|(_, value)| value.0).collect();
                // A merge of anything else is not an expression. Its incoming
                // values still need their own expressions, so they are
                // queued through `phi_incoming` and the merge itself is
                // handed to control-flow recovery.
                Plan::deferred_node(
                    Spec::Residual {
                        reason: "SSA merge is reconstructed by control-flow recovery".to_string(),
                        operands: Vec::new(),
                    },
                    UncertaintyReason::AmbiguousControlFlow,
                    format!("SSA merge v{value} is deferred to control-flow recovery"),
                    incoming,
                )
            }
            IrOperation::ExceptionFlow {
                handler_param,
                catch_type,
            } => {
                if !*handler_param {
                    return self.residual(
                        Vec::new(),
                        UncertaintyReason::LostSourceInformation,
                        format!("exception flow value v{value} is owned by exception recovery"),
                        codes::RCV_EXPR_001,
                    );
                }
                let type_text = catch_type
                    .as_ref()
                    .map(|ty| self.display_of(ty))
                    .unwrap_or_else(|| "unknown".to_string());
                // JRX-M4-006 §16: the caught throwable becomes the
                // `catch (T e)` binding, never a standalone expression.
                Plan::deferred_node(
                    Spec::Residual {
                        reason: "handler parameter becomes a catch binding".to_string(),
                        operands: Vec::new(),
                    },
                    UncertaintyReason::AmbiguousControlFlow,
                    format!(
                        "handler parameter v{value} ({type_text}) is owned by exception recovery"
                    ),
                    Vec::new(),
                )
            }
            IrOperation::BlockParam { block, which } => match which {
                BlockParamSource::Local(slot) => self.plan_local(*slot, offset),
                BlockParamSource::Stack(depth) => {
                    let block = block.0;
                    self.residual(
                        Vec::new(),
                        UncertaintyReason::LostSourceInformation,
                        format!(
                            "stack parameter {depth} of block {block} has no producer in its region"
                        ),
                        codes::RCV_EXPR_001,
                    )
                }
            },
        }
    }

    /// A local read, spelled with the name the `LocalVariableTable` gives the
    /// slot at this offset (§8.10). A class stripped of debug info has no name
    /// to offer, so it stays `None` and the projector renders a marker rather
    /// than inventing one.
    fn plan_local(&mut self, slot: u16, offset: u32) -> Plan {
        if slot == 0 && !self.input.method_is_static {
            return Plan::node(Spec::Plain(JavaExpressionKind::ThisReference));
        }
        let name = self.local_name(slot, offset);
        Plan::node(Spec::Plain(JavaExpressionKind::VariableReference {
            variable: None,
            name,
        }))
    }

    /// How one read of a slot is spelled: the debug range's name when there is
    /// one, the slot's own synthetic name for a compiler temporary, and nothing
    /// for a slot whose identity the input does not carry at all.
    fn local_name(&self, slot: u16, offset: u32) -> Option<String> {
        self.input
            .debug_name_for(slot, offset)
            .map(|fact| fact.name.clone())
            .or_else(|| synthetic_local_name(self.input, slot, offset))
    }

    /// One materialized constant (§8.1).
    fn plan_constant(&mut self, value: u32, constant: IrConstant) -> Plan {
        let semantic = match constant {
            IrConstant::Int(v) => match self.folds.char_arguments.get(&value) {
                // A character reaches the stack as an int (`bipush 39`); the
                // consuming `append(C)` is what proves it was written as a
                // character literal (§8.9).
                Some(&code) => char::from_u32(code).map_or(JavaConstantSemantic::Int(v), |c| {
                    JavaConstantSemantic::Char(c)
                }),
                None => JavaConstantSemantic::Int(v),
            },
            IrConstant::Long(v) => JavaConstantSemantic::Long(v),
            IrConstant::Float(v) => JavaConstantSemantic::Float(v),
            IrConstant::Double(v) => JavaConstantSemantic::Double(v),
            IrConstant::Null => JavaConstantSemantic::Null,
            IrConstant::Reference(index) => {
                let index = u32::from(index.0);
                match self.input.constant_at(index).cloned() {
                    Some(found) if !matches!(found, JavaConstantSemantic::Unknown) => found,
                    _ => {
                        return self.residual(
                            Vec::new(),
                            UncertaintyReason::MissingMetadata,
                            format!("constant pool entry {index} behind v{value} is not statically readable"),
                            codes::RCV_EXPR_001,
                        );
                    }
                }
            }
        };
        Plan::node(Spec::Plain(JavaExpressionKind::Literal(semantic)))
    }

    /// Stack-algebra operations: arithmetic, shifts, bit operations,
    /// negation, primitive conversions, `instanceof`, and the operations
    /// whose Java spelling lives somewhere else (§8.2, §8.3, §8.9, §9).
    fn plan_algebraic(
        &mut self,
        value: u32,
        opcode: u8,
        inputs: Vec<ValueId>,
        offset: u32,
    ) -> Plan {
        let ids: Vec<u32> = inputs.iter().map(|id| id.0).collect();
        let operands = || ids.iter().copied().map(Child::Ssa).collect::<Vec<_>>();
        if let Some(operator) = binary_operator(opcode) {
            if ids.len() != 2 {
                return self.arity_residual(value, opcode, &ids, 2);
            }
            return Plan::node(Spec::Binary {
                operator,
                left: Child::Ssa(ids[0]),
                right: Child::Ssa(ids[1]),
            });
        }
        if let Some(operator) = unary_operator(opcode) {
            if ids.len() != 1 {
                return self.arity_residual(value, opcode, &ids, 1);
            }
            return Plan::node(Spec::Unary {
                operator,
                operand: Child::Ssa(ids[0]),
            });
        }
        if let Some((from, to)) = conversion_pair(opcode) {
            if ids.len() != 1 {
                return self.arity_residual(value, opcode, &ids, 1);
            }
            let kind = classify_conversion(Some(from), Some(to));
            if matches!(
                kind,
                ConversionKind::PrimitiveWidening | ConversionKind::NumericPromotion
            ) {
                // §9.4 row 2: Java does not write an implicit widening,
                // so the operand expression *is* the result expression -
                // wherever the surrounding expression asks for the wider
                // type on its own. Where nothing else does, the widening
                // is the source's own (§9.4 row 1).
                if !self.widening_is_written(value, to) {
                    return Plan::alias(ids[0]);
                }
                let target = self.primitive_ref(to);
                return Plan::node(Spec::Cast {
                    target,
                    explicit: true,
                    operand: Child::Ssa(ids[0]),
                });
            }
            let target = self.primitive_ref(to);
            if kind.requires_explicit_cast() {
                return Plan::node(Spec::Cast {
                    target,
                    explicit: true,
                    operand: Child::Ssa(ids[0]),
                });
            }
            // `i2b`/`i2c`/`i2s`: implicit only in an assignment or
            // compound-assignment context (§9.3), which this stage cannot
            // see. The node is kept unspelled so statement recovery can
            // drop it where it is provably implicit, and the uncertainty
            // records why this is `Approximate` (§16.2 rule 3).
            return Plan::approximate(
                Spec::Cast {
                    target,
                    explicit: false,
                    operand: Child::Ssa(ids[0]),
                },
                UncertaintyReason::AmbiguousType,
                format!(
                    "conversion {from:?}→{to:?} at offset {offset} is implicit only in an assignment context"
                ),
            );
        }
        match opcode {
            0xc0 => {
                // `checkcast` produces a new SSA value (post-lifting fix §9.4);
                // render it as an explicit Java cast so the target name differs
                // from the source name (§9.3: `that = (SubscriptionKey) o`).
                if ids.len() != 1 {
                    return self.arity_residual(value, opcode, &ids, 1);
                }
                let Some(internal) = self.input.checkcast_type(offset) else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::MissingMetadata,
                        format!(
                            "the target type of the checkcast at offset {offset} is not readable"
                        ),
                        codes::RCV_EXPR_001,
                    );
                };
                // A generic call erases its return to `Object` and javac
                // inserts the cast that restores it; where the receiver's
                // own signature proves the target, the cast is the
                // compiler's text, not the source's (JLS 5.5, §9.4).
                if self.generic_call_cast_is_proven(ids[0], internal, offset) {
                    return Plan::alias(ids[0]);
                }
                let target = self.class_or_array_ref(internal);
                Plan::node(Spec::Cast {
                    target,
                    explicit: true,
                    operand: Child::Ssa(ids[0]),
                })
            }
            0xc1 => {
                if ids.len() != 1 {
                    return self.arity_residual(value, opcode, &ids, 1);
                }
                let tested = match self.input.instanceof_type(offset).map(str::to_string) {
                    Some(internal) => self.class_or_array_ref(&internal),
                    None => {
                        return self.residual(
                            operands(),
                            UncertaintyReason::MissingMetadata,
                            format!(
                                "the tested type of the instanceof at offset {offset} is not readable"
                            ),
                            codes::RCV_EXPR_001,
                        );
                    }
                };
                Plan::node(Spec::InstanceOf {
                    tested,
                    operand: Child::Ssa(ids[0]),
                })
            }
            0xc2 | 0xc3 => {
                // A monitor operation is a `synchronized` statement, not
                // an expression (JRX-M4-004 §14, JRX-M4-006 §14); it is
                // handed over with its operand still attached.
                Plan::deferred_node(
                    Spec::Residual {
                        reason: "monitor operation is spelled by statement recovery".to_string(),
                        operands: operands(),
                    },
                    UncertaintyReason::LostSourceInformation,
                    format!("monitor operation at offset {offset} is owned by statement recovery"),
                    Vec::new(),
                )
            }
            opcode if is_comparison(opcode) => {
                // §8.3: `lcmp`/`fcmpl`/`dcmp*` produce an `int` whose
                // meaning is completed by the branch that consumes it,
                // and javac fuses the comparison into the branch for the
                // `if*cmp*` forms. Only the *shape* is lost here, not the
                // operands, which is why the comparison value is reported
                // as deferred rather than as a failure: control-flow
                // recovery owns the operator.
                Plan::deferred_node(
                    Spec::Residual {
                        reason: "comparison operator is spelled by the consuming branch"
                            .to_string(),
                        operands: operands(),
                    },
                    UncertaintyReason::LostSourceInformation,
                    format!(
                        "comparison opcode {opcode:#04x} at offset {offset} is completed by its branch"
                    ),
                    Vec::new(),
                )
            }
            _ => self.residual(
                operands(),
                UncertaintyReason::UnsupportedOpcodeSemantics,
                format!(
                    "no Java expression is defined for opcode {opcode:#04x} at offset {offset}"
                ),
                codes::RCV_EXPR_001,
            ),
        }
    }

    /// Whether a widening the bytecode performs is one the source wrote (§9.4).
    ///
    /// Java leaves a widening implicit where the surrounding expression asks for
    /// the wider type on its own: `long total = (long) count + rest` needs no
    /// cast, because binary numeric promotion widens `count` for the addition the
    /// moment `rest` shows up as a `long`. Where no operand does, the printed
    /// expression computes in the narrower type - `double rate = failures /
    /// total` is a `long` division that assigns zero, source that compiles and
    /// answers something else. Only an operation whose type Java derives from its
    /// operands can force the cast; an assignment, an argument and a `return` all
    /// carry the wider type themselves, so their conversions stay omitted.
    fn widening_is_written(&self, result: u32, to: PrimitiveType) -> bool {
        self.def_use.uses_of(ValueId(result)).iter().any(|site| {
            let Some(user) = self.ssa.value(site.user) else {
                return false;
            };
            let IrOperation::Algebraic { opcode, inputs, .. } = &user.operation else {
                return false;
            };
            let operand = usize::try_from(site.operand).unwrap_or(usize::MAX);
            // A shift takes its type from the value being shifted; the distance
            // is an `int` however the source spelled it (JLS 15.19).
            if is_shift_opcode(*opcode) && operand != 0 {
                return false;
            }
            numeric_family_of_operation(*opcode) == Some(to)
                && !inputs.iter().enumerate().any(|(index, input)| {
                    index != operand && self.operand_supplies_family(input.0, to)
                })
        })
    }

    /// Whether the expression one value is printed as already supplies `to`, so
    /// that a sibling conversion needs no cast of its own (§9.4).
    ///
    /// A widening this stage omits leaves no mark in the source, so the walk
    /// steps over those conversions and asks the value underneath them. Reading
    /// the conversion at its own type instead would let a pair of `i2d`/`l2d`
    /// operands each vouch for the other, which is how both disappeared from
    /// `failures / total`. Anything the walk cannot type supplies nothing.
    fn operand_supplies_family(&self, value: u32, to: PrimitiveType) -> bool {
        let Some(producer) = self.ssa.value(ValueId(value)) else {
            return false;
        };
        if let IrOperation::Algebraic { opcode, inputs, .. } = &producer.operation
            && inputs.len() == 1
            && conversion_pair(*opcode).is_some_and(|(from, target)| {
                matches!(
                    classify_conversion(Some(from), Some(target)),
                    ConversionKind::PrimitiveWidening | ConversionKind::NumericPromotion
                )
            })
        {
            return self.operand_supplies_family(inputs[0].0, to);
        }
        if let IrOperation::Constant(constant) = &producer.operation {
            let kind = match constant {
                IrConstant::Int(_) => PrimitiveType::Int,
                IrConstant::Long(_) => PrimitiveType::Long,
                IrConstant::Float(_) => PrimitiveType::Float,
                IrConstant::Double(_) => PrimitiveType::Double,
                _ => return false,
            };
            return kind == to;
        }
        let state = self
            .input
            .type_state(value)
            .map(|state| state.ty.clone())
            .or_else(|| producer.result_type.clone());
        match state {
            Some(state) => primitive_matches_verification(to, &state),
            None => false,
        }
    }

    /// An operation whose operand count contradicts the opcode table.
    fn arity_residual(&self, value: u32, opcode: u8, ids: &[u32], expected: usize) -> Plan {
        self.residual(
            ids.iter().copied().map(Child::Ssa).collect(),
            UncertaintyReason::ConflictingEvidence,
            format!(
                "opcode {opcode:#04x} behind v{value} expects {expected} operand(s), found {}",
                ids.len()
            ),
            codes::RCV_EXPR_001,
        )
    }

    /// Field selection and field assignment (§8.5).
    fn plan_field(
        &mut self,
        value: u32,
        kind: FieldAccessKind,
        access: FieldAccess,
        inputs: Vec<ValueId>,
    ) -> Plan {
        let input_ids: Vec<u32> = inputs.iter().map(|id| id.0).collect();
        let name = access.name.clone();
        let owner_name = access.owner.clone();
        let owner = Some(self.owner_ref(&owner_name));
        let operands = || {
            input_ids
                .iter()
                .copied()
                .map(Child::Ssa)
                .collect::<Vec<_>>()
        };
        match kind {
            FieldAccessKind::Get => {
                let [receiver] = input_ids.as_slice() else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("getfield v{value} reads {} value(s)", input_ids.len()),
                        codes::RCV_EXPR_001,
                    );
                };
                let on_this = self.is_this(*receiver);
                let is_super = on_this && owner_name != self.input.owner_class;
                Plan::node(Spec::Field {
                    name,
                    owner,
                    is_super,
                    target: if on_this {
                        None
                    } else {
                        Some(Child::Ssa(*receiver))
                    },
                })
            }
            FieldAccessKind::GetStatic => Plan::node(Spec::Field {
                name,
                owner,
                is_super: false,
                target: None,
            }),
            FieldAccessKind::Put => {
                let [receiver, stored] = input_ids.as_slice() else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("putfield v{value} writes {} value(s)", input_ids.len()),
                        codes::RCV_EXPR_001,
                    );
                };
                let receiver = *receiver;
                let stored = *stored;
                let ordinal = self.next_ordinal(value);
                let value_child = if access.descriptor == "Z" {
                    match self.ssa.value(ValueId(stored)).map(|v| &v.operation) {
                        Some(IrOperation::Constant(IrConstant::Int(0))) => {
                            Child::Added(AddedSpec::BoolLiteral {
                                ordinal: self.next_ordinal(value),
                                value: false,
                            })
                        }
                        Some(IrOperation::Constant(IrConstant::Int(1))) => {
                            Child::Added(AddedSpec::BoolLiteral {
                                ordinal: self.next_ordinal(value),
                                value: true,
                            })
                        }
                        _ => Child::Ssa(stored),
                    }
                } else {
                    Child::Ssa(stored)
                };
                Plan::node(Spec::Assignment {
                    target: Child::Added(AddedSpec::FieldTarget {
                        ordinal,
                        receiver,
                        name,
                        owner,
                    }),
                    value: value_child,
                })
            }
            FieldAccessKind::PutStatic => {
                let [stored] = input_ids.as_slice() else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("putstatic v{value} writes {} value(s)", input_ids.len()),
                        codes::RCV_EXPR_001,
                    );
                };
                let stored = *stored;
                let ordinal = self.next_ordinal(value);
                let value_child = if access.descriptor == "Z" {
                    match self.ssa.value(ValueId(stored)).map(|v| &v.operation) {
                        Some(IrOperation::Constant(IrConstant::Int(0))) => {
                            Child::Added(AddedSpec::BoolLiteral {
                                ordinal: self.next_ordinal(value),
                                value: false,
                            })
                        }
                        Some(IrOperation::Constant(IrConstant::Int(1))) => {
                            Child::Added(AddedSpec::BoolLiteral {
                                ordinal: self.next_ordinal(value),
                                value: true,
                            })
                        }
                        _ => Child::Ssa(stored),
                    }
                } else {
                    Child::Ssa(stored)
                };
                Plan::node(Spec::Assignment {
                    target: Child::Added(AddedSpec::StaticFieldTarget {
                        ordinal,
                        name,
                        owner,
                    }),
                    value: value_child,
                })
            }
        }
    }

    /// Array access, length and creation (§8.6).
    fn plan_array(&mut self, value: u32, kind: ArrayOpKind, inputs: Vec<ValueId>) -> Plan {
        let ids: Vec<u32> = inputs.iter().map(|id| id.0).collect();
        let operands = || ids.iter().copied().map(Child::Ssa).collect::<Vec<_>>();
        match kind {
            ArrayOpKind::Access { store: false, .. } => {
                let (Some(array), Some(index)) = (ids.first().copied(), ids.get(1).copied()) else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("array load v{value} reads {} value(s)", ids.len()),
                        codes::RCV_EXPR_001,
                    );
                };
                Plan::node(Spec::ArrayAccess {
                    array: Child::Ssa(array),
                    index: Child::Ssa(index),
                })
            }
            ArrayOpKind::Access { store: true, .. } => {
                let (Some(array), Some(index), Some(stored)) = (
                    ids.first().copied(),
                    ids.get(1).copied(),
                    ids.get(2).copied(),
                ) else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("array store v{value} writes {} value(s)", ids.len()),
                        codes::RCV_EXPR_001,
                    );
                };
                let ordinal = self.next_ordinal(value);
                Plan::node(Spec::Assignment {
                    target: Child::Added(AddedSpec::ArrayTarget {
                        ordinal,
                        array,
                        index,
                    }),
                    value: Child::Ssa(stored),
                })
            }
            ArrayOpKind::Length => {
                let Some(array) = ids.first().copied() else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("arraylength v{value} reads {} value(s)", ids.len()),
                        codes::RCV_EXPR_001,
                    );
                };
                // `arr.length` is a field selection on an array type that
                // has no name in the constant pool (§8.6 row `arraylength`).
                Plan::node(Spec::Field {
                    name: "length".to_string(),
                    owner: None,
                    is_super: false,
                    target: Some(Child::Ssa(array)),
                })
            }
            ArrayOpKind::NewPrimitive { atype, .. } => {
                let Some(size) = ids.first().copied() else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("array creation v{value} has no count operand"),
                        codes::RCV_EXPR_001,
                    );
                };
                // The element type comes from the `atype` operand, not from the
                // verification type: the latter folds boolean/byte/char/short
                // into `Integer`, so `new byte[16]` would print `new int[16]`
                // and then refuse to assign to the `byte[]` it feeds (§8.6).
                let component = self.primitive_ref(primitive_of_atype(atype));
                let created = self.array_ref(component, 1);
                Plan::node(Spec::NewArray {
                    created,
                    dimensions: vec![Child::Ssa(size)],
                })
            }
            ArrayOpKind::NewReference { element } => {
                let Some(size) = ids.first().copied() else {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!("array creation v{value} has no count operand"),
                        codes::RCV_EXPR_001,
                    );
                };
                let component = self.type_ref_of(&element);
                let created = self.array_ref(component, 1);
                Plan::node(Spec::NewArray {
                    created,
                    dimensions: vec![Child::Ssa(size)],
                })
            }
            ArrayOpKind::NewMulti {
                array_type,
                dimensions,
            } => {
                let count = usize::from(dimensions);
                if count == 0 || count != ids.len() {
                    return self.residual(
                        operands(),
                        UncertaintyReason::ConflictingEvidence,
                        format!(
                            "multianewarray v{value} declares {count} dimension(s) but consumes {}",
                            ids.len()
                        ),
                        codes::RCV_EXPR_001,
                    );
                }
                let created = self.type_ref_of(&array_type);
                Plan::node(Spec::NewArray {
                    created,
                    dimensions: ids.iter().copied().map(Child::Ssa).collect(),
                })
            }
        }
    }

    /// One invocation: constructor pairing, implicit `this`, `super(...)`,
    /// boxing/unboxing and the dynamic call sites (§8.7, §8.8, §13.2, §14).
    fn plan_call(
        &mut self,
        value: u32,
        kind: InvokeKind,
        site: MethodInvocation,
        inputs: Vec<ValueId>,
        offset: u32,
    ) -> Plan {
        let ids: Vec<u32> = inputs.iter().map(|id| id.0).collect();
        let operands = || ids.iter().copied().map(Child::Ssa).collect::<Vec<_>>();
        // §13.1: the recognized builder chain replaces the closing
        // `toString()` call with the concatenation itself.
        if let Some(parts) = self.folds.concatenations.get(&value).cloned() {
            return Plan::node(Spec::Concat { parts });
        }
        let Some(descriptor) = method_descriptor_text(&site.parameters, site.return_type.as_ref())
        else {
            return self.residual(
                operands(),
                UncertaintyReason::MissingMetadata,
                format!(
                    "the descriptor of {}.{} is not expressible",
                    site.owner.as_deref().unwrap_or("<inferred>"),
                    site.name
                ),
                codes::RCV_EXPR_001,
            );
        };
        if kind == InvokeKind::Dynamic {
            return self.plan_dynamic(value, site, &descriptor, ids);
        }
        // §9.5: boxing and unboxing are not written in Java source, so
        // the wrapped value is explained by its own operand's expression.
        let boxing = site.owner.as_deref().and_then(|owner| {
            let (primitive, is_boxing) = boxing_pair(owner, &site.name)?;
            let shape_ok = if is_boxing {
                site.parameters.len() == 1
                    && ids.len() == 1
                    && primitive_matches_verification(primitive, &site.parameters[0])
            } else {
                site.parameters.is_empty() && ids.len() == 1
            };
            if shape_ok {
                Some((owner, is_boxing))
            } else {
                None
            }
        });
        if let Some((owner, is_boxing)) = boxing {
            let conversion = if is_boxing { "boxing" } else { "unboxing" };
            return Plan::alias_approximate(
                ids[0],
                UncertaintyReason::AmbiguousType,
                format!(
                    "{conversion} through {owner}.{} is implicit in Java source",
                    site.name
                ),
            );
        }
        // §8.8: `new T(args)` is one expression, and `super(...)`/`this(...)`
        // are the two spellings of a paired `<init>` on the receiver.
        let paired_creation = ids
            .first()
            .copied()
            .is_some_and(|receiver| self.is_creation(receiver));
        if kind == InvokeKind::Special && site.name == "<init>" && paired_creation {
            if ids.len() - 1 != site.parameters.len() {
                return self.residual(
                    operands(),
                    UncertaintyReason::ConflictingEvidence,
                    format!(
                        "constructor {}.{} takes {} parameter(s), {} were pushed",
                        site.owner.as_deref().unwrap_or("<inferred>"),
                        site.name,
                        site.parameters.len(),
                        ids.len() - 1
                    ),
                    codes::RCV_EXPR_001,
                );
            }
            let created = match site.owner.clone() {
                Some(owner) => self.owner_ref(&owner),
                None => JavaTypeRef::unknown(),
            };
            let bool_positions = bool_arg_indices(&site.descriptor);
            let mut arguments: Vec<Child> = ids[1..].iter().copied().map(Child::Ssa).collect();
            for &pos in &bool_positions {
                let id = match arguments.get(pos) {
                    Some(Child::Ssa(id)) => *id,
                    _ => continue,
                };
                if let Some(bv) = self.bool_constant_value(id) {
                    arguments[pos] = Child::Added(AddedSpec::BoolLiteral {
                        ordinal: self.next_ordinal(value),
                        value: bv,
                    });
                }
            }
            let narrow_positions = narrow_arg_indices(&site.descriptor);
            for (pos, desc_char) in &narrow_positions {
                let id = match arguments.get(*pos) {
                    Some(Child::Ssa(id)) => *id,
                    _ => continue,
                };
                let already_cast = matches!(
                    self.ssa.value(ValueId(id)).map(|v| &v.operation),
                    Some(IrOperation::Algebraic {
                        opcode: 0x91 | 0x93,
                        ..
                    })
                );
                if already_cast {
                    continue;
                }
                let prim = match desc_char {
                    b'B' => PrimitiveType::Byte,
                    b'S' => PrimitiveType::Short,
                    _ => continue,
                };
                let target = self.primitive_ref(prim);
                arguments[*pos] = Child::Added(AddedSpec::CastArg {
                    ordinal: self.next_ordinal(value),
                    target,
                    operand: id,
                });
            }
            return Plan::node(Spec::NewObject { created, arguments });
        }
        let expected = site.parameters.len();
        let (mut receiver, mut arguments) = if kind == InvokeKind::Static {
            (
                None,
                ids.iter().copied().map(Child::Ssa).collect::<Vec<_>>(),
            )
        } else {
            let Some(first) = ids.first().copied() else {
                return self.residual(
                    operands(),
                    UncertaintyReason::ConflictingEvidence,
                    format!("a non-static call at offset {offset} has no receiver value"),
                    codes::RCV_EXPR_001,
                );
            };
            (
                Some(first),
                ids[1..].iter().copied().map(Child::Ssa).collect::<Vec<_>>(),
            )
        };
        if arguments.len() != expected {
            return self.residual(
                operands(),
                UncertaintyReason::ConflictingEvidence,
                format!(
                    "{}.{} takes {expected} parameter(s), {} were pushed",
                    site.owner.as_deref().unwrap_or("<inferred>"),
                    site.name,
                    arguments.len()
                ),
                codes::RCV_EXPR_001,
            );
        }
        // Replace `Int(0)`/`Int(1)` with `false`/`true` for boolean parameters
        // (descriptor `Z`), because the verifier folds boolean into int.
        let bool_positions = bool_arg_indices(&site.descriptor);
        for &pos in &bool_positions {
            let id = match arguments.get(pos) {
                Some(Child::Ssa(id)) => *id,
                _ => continue,
            };
            if let Some(bv) = self.bool_constant_value(id) {
                arguments[pos] = Child::Added(AddedSpec::BoolLiteral {
                    ordinal: self.next_ordinal(value),
                    value: bv,
                });
            }
        }
        // Wrap arguments passed to byte/short parameters with an explicit
        // cast when the SSA produces a raw int (constant or expression such
        // as a ternary), because Java narrows explicitly.
        let narrow_positions = narrow_arg_indices(&site.descriptor);
        for (pos, desc_char) in &narrow_positions {
            let id = match arguments.get(*pos) {
                Some(Child::Ssa(id)) => *id,
                _ => continue,
            };
            // Skip if the SSA value already IS an i2b/i2s (opcode 0x91/0x93)
            // whose recovery would emit a cast on its own.
            let already_cast = matches!(
                self.ssa.value(ValueId(id)).map(|v| &v.operation),
                Some(IrOperation::Algebraic {
                    opcode: 0x91 | 0x93,
                    ..
                })
            );
            if already_cast {
                continue;
            }
            let prim = match desc_char {
                b'B' => PrimitiveType::Byte,
                b'S' => PrimitiveType::Short,
                _ => continue,
            };
            let target = self.primitive_ref(prim);
            arguments[*pos] = Child::Added(AddedSpec::CastArg {
                ordinal: self.next_ordinal(value),
                target,
                operand: id,
            });
        }
        let mut surface = InvocationSurface::Call;
        if receiver.is_some_and(|target| self.is_this_receiver(target)) {
            let owner_is_super = site.owner.as_deref() == self.input.super_class.as_deref();
            if owner_is_super && kind == InvokeKind::Special {
                // `super.m(...)` keeps no receiver expression of its own.
                surface = InvocationSurface::SuperCall;
                receiver = None;
            } else if site.name == "<init>" {
                surface = InvocationSurface::ChainedInitializer;
                receiver = None;
            } else {
                // §8.7 check 6: `this.m()` and `m()` compile alike, and
                // the shorter spelling is the one Java wrote.
                receiver = None;
            }
        }
        let owner = site.owner.as_deref().map(|owner| self.owner_ref(owner));
        let method = JavaMethodReference {
            owner,
            name: site.name.clone(),
            // The declared text, not the rebuilt one: reconstructing from
            // `site.parameters` turns every `char`, `byte`, `short` and `boolean`
            // formal into `I`, because that is their verifier category, and the
            // AST would then have no way to know `append('\'')` was not
            // `append(39)` (§8.9).
            descriptor: site.descriptor.clone(),
            declaration_id: None,
        };
        let invocation_kind = match kind {
            InvokeKind::Virtual => InvocationKind::Virtual,
            InvokeKind::Static => InvocationKind::Static,
            InvokeKind::Interface => InvocationKind::Interface,
            InvokeKind::Special => InvocationKind::Special,
            InvokeKind::Dynamic => InvocationKind::Dynamic,
        };
        let constructor = site.name == "<init>";
        if constructor && receiver.is_none() && surface == InvocationSurface::Call {
            // An `<init>` that is neither paired with a `new` nor written
            // on `this` has no Java spelling; the operands stay visible.
            return self.residual(
                operands(),
                UncertaintyReason::LostSourceInformation,
                format!("constructor call at offset {offset} has no paired allocation"),
                codes::RCV_EXPR_001,
            );
        }
        let mut plan = Plan::node(Spec::Invoke(InvokeSpec {
            method,
            invocation_kind,
            surface,
            receiver: receiver.map(Child::Ssa),
            arguments,
            constructor,
        }));
        if surface == InvocationSurface::ChainedInitializer {
            // §16.2: the `super(...)`/`this(...)` decision needs the class
            // hierarchy, which the adapter supplies but the expression
            // stage cannot re-derive on its own.
            plan.status = SemanticNodeStatus::Approximate;
            plan.uncertainty = Some(SemanticUncertainty::new(
                UncertaintyReason::AmbiguousType,
                format!(
                    "the receiver of the constructor delegation at offset {offset} resolves to {}",
                    site.owner.as_deref().unwrap_or("<inferred>")
                ),
                Vec::new(),
            ));
        }
        plan
    }

    /// `invokedynamic`: the concatenation recipe is read statically
    /// (§13.2), a lambda site stays an explicit dynamic call (§14.6), and
    /// an unresolvable site says so (§1.11). Bootstrap methods are never
    /// executed, only described.
    fn plan_dynamic(
        &mut self,
        value: u32,
        site: MethodInvocation,
        descriptor: &str,
        ids: Vec<u32>,
    ) -> Plan {
        let operands = || ids.iter().copied().map(Child::Ssa).collect::<Vec<_>>();
        let ambiguous = self
            .input
            .dynamic_site_is_ambiguous(&site.name, descriptor)
            .then_some("several bootstrap attributes share this call-site name and descriptor");
        let fact = self
            .input
            .dynamic_site(&site.name, descriptor)
            .cloned()
            .filter(|_| ambiguous.is_none());
        let Some(fact) = fact else {
            let reason = ambiguous
                .unwrap_or("the bootstrap method of the call site is not statically readable");
            return self.dynamic_invocation(
                &site,
                descriptor,
                ids,
                UncertaintyReason::MissingMetadata,
                format!(
                    "dynamic call site {} is preserved as a dynamic invocation: {reason}",
                    site.name
                ),
                codes::RCV_EXPR_009,
                SemanticNodeStatus::Partial,
            );
        };
        if fact.is_string_concat() && self.options.allow_string_concat_recovery {
            let with_receiver = site.name == "makeConcatWithArguments";
            let parts = fact
                .concat_recipe()
                .map(|recipe| self.indy_concat_parts(value, recipe, &ids, with_receiver));
            return match parts {
                Some(parts) if !parts.is_empty() => Plan::node(Spec::Concat { parts }),
                _ => {
                    let detail = if fact.concat_recipe().is_some() {
                        format!(
                            "the recipe of {} does not match {} argument(s)",
                            site.name,
                            ids.len()
                        )
                    } else {
                        format!("the recipe of {} is not statically readable", site.name)
                    };
                    self.residual(
                        operands(),
                        UncertaintyReason::LostSourceInformation,
                        format!("string concatenation not recognized: {detail}"),
                        codes::RCV_EXPR_007,
                    )
                }
            };
        }
        if fact.is_string_concat() {
            return self.residual(
                operands(),
                UncertaintyReason::LostSourceInformation,
                "string-concatenation recognition is disabled by the stage options".to_string(),
                codes::RCV_EXPR_007,
            );
        }
        if fact.is_lambda_metafactory() {
            if let Some(plan) = self.lambda_reference(&fact, &site.name, &ids) {
                return plan;
            }
            // A synthetic lambda$ body exists in the model: emit the
            // invocation with the synthetic method name so the AST layer
            // can graft it as a real lambda expression (§14.5).
            if let Some(plan) = self.lambda_graft_site(&fact, &site, descriptor, &ids) {
                return plan;
            }
            return self.dynamic_invocation(
                &site,
                descriptor,
                ids,
                UncertaintyReason::UnsupportedLanguageFeature,
                format!(
                    "lambda or method-reference site {} is kept as an explicit dynamic invocation (P2 capability)", site.name
                ),
                codes::RCV_EXPR_008,
                SemanticNodeStatus::Approximate,
            );
        }
        self.dynamic_invocation(
            &site,
            descriptor,
            ids,
            UncertaintyReason::UnsupportedLanguageFeature,
            format!(
                "bootstrap {}#{} is not a pattern this recovery recognizes; the call site is kept dynamic",
                fact.bootstrap_owner.as_deref().unwrap_or("<anonymous class>"),
                fact.bootstrap_name
            ),
            codes::RCV_EXPR_009,
            SemanticNodeStatus::Partial,
        )
    }

    /// The method reference one lambda site may be published as (§14.4:
    /// only when lambda recovery is enabled and the implementation handle
    /// names a method; anything else keeps the site dynamic).
    fn lambda_reference(
        &mut self,
        fact: &DynamicSiteFact,
        name: &str,
        ids: &[u32],
    ) -> Option<Plan> {
        if !self.options.allow_lambda_recovery {
            return None;
        }
        let Some(DynamicArgumentFact::MethodHandle {
            kind,
            owner: Some(owner),
            name: referenced,
            descriptor,
        }) = fact.implementation_handle().cloned()
        else {
            return None;
        };
        // A handle into a synthetic body is the lambda javac compiled,
        // not a method reference the source ever wrote (§14.5 row 1 is a
        // P2 capability this stage does not inline): inventing
        // `Owner::lambda$task$0` would publish a member no Java file has.
        if referenced.contains('$') {
            return None;
        }
        // JVMS 5.4.3.5 reference kinds: 5 invokeVirtual, 6 invokeStatic,
        // 7 invokeSpecial, 8 newSpecial, 9 invokeInterface. An instance
        // handle with a captured argument is a bound reference (`this::m`):
        // the capture is the qualifier the source wrote, and it travels as
        // the node's operand so the projection renders it like any receiver.
        let qualifier = if matches!(kind, 5 | 7 | 9) {
            ids.first().map(|value| Child::Ssa(*value))
        } else {
            None
        };
        let method_owner = Some(self.owner_ref(&owner));
        let method_name = if kind == 8 {
            "new".to_string()
        } else {
            referenced
        };
        Some(Plan::capability(
            Spec::MethodRef {
                method: JavaMethodReference {
                    owner: method_owner,
                    name: method_name,
                    descriptor,
                    declaration_id: None,
                },
                qualifier,
            },
            SemanticNodeStatus::Approximate,
            UncertaintyReason::UnsupportedLanguageFeature,
            format!(
                "lambda site {name} is published as the referenced method: the body is a synthetic method this stage does not inline"
            ),
            codes::RCV_EXPR_008,
            FindingLevel::Info,
        ))
    }

    /// Emits a dynamic invocation whose method name is the synthetic
    /// `lambda$*` implementation target, so the AST layer can graft the
    /// recovered body inline as a lambda expression (§14.5).
    fn lambda_graft_site(
        &mut self,
        fact: &DynamicSiteFact,
        site: &MethodInvocation,
        descriptor: &str,
        ids: &[u32],
    ) -> Option<Plan> {
        let Some(DynamicArgumentFact::MethodHandle {
            owner: Some(owner),
            name: referenced,
            descriptor: impl_desc,
            ..
        }) = fact.implementation_handle().cloned()
        else {
            return None;
        };
        if !referenced.starts_with("lambda$") {
            return None;
        }
        let _ = descriptor; // the site descriptor is the SAM type, not the impl type
        let method_owner = Some(self.owner_ref(&owner));
        Some(Plan::capability(
            Spec::Invoke(InvokeSpec {
                method: JavaMethodReference {
                    owner: method_owner,
                    name: referenced.clone(),
                    descriptor: impl_desc,
                    declaration_id: None,
                },
                invocation_kind: InvocationKind::Dynamic,
                surface: InvocationSurface::Dynamic,
                receiver: None,
                arguments: ids.iter().copied().map(Child::Ssa).collect(),
                constructor: false,
            }),
            SemanticNodeStatus::Approximate,
            UncertaintyReason::UnsupportedLanguageFeature,
            format!(
                "lambda site {} grafts synthetic body {}",
                site.name, referenced
            ),
            codes::RCV_EXPR_008,
            FindingLevel::Info,
        ))
    }

    /// Publishes an unexpanded dynamic call site (§14.6: the call stays
    /// visible, the bootstrap method is only described).
    #[allow(clippy::too_many_arguments)]
    fn dynamic_invocation(
        &mut self,
        site: &MethodInvocation,
        descriptor: &str,
        ids: Vec<u32>,
        reason: UncertaintyReason,
        message: String,
        code: &'static str,
        status: SemanticNodeStatus,
    ) -> Plan {
        let owner = site.owner.as_deref().map(|owner| self.owner_ref(owner));
        let level = if status == SemanticNodeStatus::Approximate {
            FindingLevel::Info
        } else {
            FindingLevel::Warning
        };
        Plan::capability(
            Spec::Invoke(InvokeSpec {
                method: JavaMethodReference {
                    owner,
                    name: site.name.clone(),
                    descriptor: descriptor.to_string(),
                    declaration_id: None,
                },
                invocation_kind: InvocationKind::Dynamic,
                surface: InvocationSurface::Dynamic,
                receiver: None,
                arguments: ids.iter().copied().map(Child::Ssa).collect(),
                constructor: false,
            }),
            status,
            reason,
            message.clone(),
            code,
            level,
        )
    }

    /// Turns one `StringConcatFactory` recipe into concatenation parts
    /// (§13.2). `\u0001` marks one runtime argument; text between the
    /// markers is a literal segment the compiler put into the bootstrap
    /// arguments, never something this stage invents.
    fn indy_concat_parts(
        &mut self,
        value: u32,
        recipe: &str,
        ids: &[u32],
        with_receiver: bool,
    ) -> Vec<Child> {
        let pieces: Vec<&str> = recipe.split('\u{0001}').collect();
        let placeholders = pieces.len().saturating_sub(1);
        let leading = usize::from(with_receiver);
        if placeholders
            .checked_add(leading)
            .is_none_or(|need| need != ids.len())
        {
            return Vec::new();
        }
        let mut parts = Vec::with_capacity(ids.len() + pieces.len());
        if with_receiver {
            parts.push(Child::Ssa(ids[0]));
        }
        for (index, piece) in pieces.iter().enumerate() {
            if index > 0 {
                parts.push(Child::Ssa(ids[leading + index - 1]));
            }
            if !piece.is_empty() {
                let ordinal = self.next_ordinal(value);
                parts.push(Child::Added(AddedSpec::TextSegment {
                    ordinal,
                    text: (*piece).to_string(),
                }));
            }
        }
        parts
    }
}

// ---------------------------------------------------------------------------
// Spec → node helpers (§6.1, §8, §11.2, §11.3)
// ---------------------------------------------------------------------------

/// Operand children of one spec, in Java evaluation order (§11.1).
fn spec_children(spec: &Spec) -> Vec<Child> {
    match spec {
        Spec::Plain(_) => Vec::new(),
        Spec::MethodRef { qualifier, .. } => qualifier.iter().cloned().collect(),
        Spec::Binary { left, right, .. } => vec![left.clone(), right.clone()],
        Spec::Unary { operand, .. }
        | Spec::Cast { operand, .. }
        | Spec::InstanceOf { operand, .. } => vec![operand.clone()],
        Spec::Field {
            target: Some(target),
            ..
        } => vec![target.clone()],
        Spec::Field { target: None, .. } => Vec::new(),
        Spec::ArrayAccess { array, index } => vec![array.clone(), index.clone()],
        Spec::Invoke(inner) => {
            // The receiver is carried twice on purpose: once inside
            // [`JavaInvocationSemantic`] (where the generator reads it) and
            // once as operand zero (so the graph's edge set is complete
            // and the acyclicity check of §17.1 cannot miss it).
            let mut out = Vec::with_capacity(inner.arguments.len() + 1);
            if let Some(receiver) = &inner.receiver {
                out.push(receiver.clone());
            }
            out.extend(inner.arguments.iter().cloned());
            out
        }
        Spec::NewObject { arguments, .. }
        | Spec::NewArray {
            dimensions: arguments,
            ..
        } => arguments.clone(),
        Spec::Assignment { target, value } | Spec::Compound { target, value, .. } => {
            vec![target.clone(), value.clone()]
        }
        Spec::Conditional {
            condition,
            then_value,
            else_value,
        } => vec![condition.clone(), then_value.clone(), else_value.clone()],
        Spec::Chain { parts, .. } => parts.clone(),
        Spec::Concat { parts } => parts.clone(),
        Spec::Residual { operands, .. } => operands.clone(),
    }
}

/// The model-level classification of one spec once its operands are known.
fn kind_of(spec: &Spec, operands: &[JavaExpressionId]) -> JavaExpressionKind {
    let child = |index: usize| operands.get(index).cloned();
    match spec {
        Spec::Plain(kind) => kind.clone(),
        Spec::MethodRef { method, .. } => JavaExpressionKind::MethodReference {
            method: method.clone(),
        },
        Spec::Binary { operator, .. } => JavaExpressionKind::Binary {
            operator: *operator,
        },
        Spec::Unary { operator, .. } => JavaExpressionKind::Unary {
            operator: *operator,
        },
        Spec::Cast {
            target, explicit, ..
        } => JavaExpressionKind::Cast {
            target: target.clone(),
            explicit: *explicit,
        },
        Spec::InstanceOf { tested, .. } => JavaExpressionKind::InstanceOf {
            tested: tested.clone(),
            pattern_variable: None,
        },
        Spec::Field {
            name,
            owner,
            is_super,
            target,
        } => JavaExpressionKind::FieldAccess {
            target: target.as_ref().and_then(|_| child(0)),
            owner: owner.clone(),
            field: None,
            name: name.clone(),
            is_super: *is_super,
        },
        Spec::ArrayAccess { .. } => JavaExpressionKind::ArrayAccess,
        Spec::Invoke(inner) => {
            let (receiver, arguments) = if inner.receiver.is_some() {
                (child(0), operands.get(1..).unwrap_or_default().to_vec())
            } else {
                (None, operands.to_vec())
            };
            let semantic = JavaInvocationSemantic {
                receiver,
                method: inner.method.clone(),
                arguments,
                invocation_kind: inner.invocation_kind,
                surface: inner.surface,
            };
            if inner.constructor {
                JavaExpressionKind::ConstructorInvocation(semantic)
            } else {
                JavaExpressionKind::MethodInvocation(semantic)
            }
        }
        Spec::NewObject { created, .. } => JavaExpressionKind::NewObject {
            created: created.clone(),
            arguments: operands.to_vec(),
        },
        Spec::NewArray { created, .. } => JavaExpressionKind::NewArray {
            created: created.clone(),
            dimensions: operands.to_vec(),
            initializer: Vec::new(),
        },
        Spec::Assignment { .. } => JavaExpressionKind::Assignment,
        Spec::Compound { operator, .. } => JavaExpressionKind::CompoundAssignment {
            operator: *operator,
        },
        Spec::Conditional { .. } => JavaExpressionKind::Conditional,
        // Only reached when a chain has fewer than two operands, which the
        // discovery premise rules out; the fallback keeps the node well-formed.
        Spec::Chain { .. } => JavaExpressionKind::Unknown,
        // Only reached when a concatenation has a single part: `a` alone.
        Spec::Concat { .. } => JavaExpressionKind::Unknown,
        Spec::Residual { .. } => JavaExpressionKind::Unknown,
    }
}

/// Value attributes of one node (§11.1, §11.3).
fn properties_of(
    kind: &JavaExpressionKind,
    effects: &SideEffectSummary,
) -> JavaExpressionProperties {
    JavaExpressionProperties {
        has_side_effect: effects.is_pure.map(|pure| !pure),
        may_throw: effects.may_throw,
        evaluation_order: match kind {
            JavaExpressionKind::Unknown => EvaluationOrder::Unknown,
            JavaExpressionKind::Binary {
                operator: JavaOperator::LogicalAnd | JavaOperator::LogicalOr,
            } => EvaluationOrder::Explicit,
            _ => EvaluationOrder::LeftToRight,
        },
        value_category: match kind {
            JavaExpressionKind::VariableReference { .. }
            | JavaExpressionKind::ThisReference
            | JavaExpressionKind::SuperReference
            | JavaExpressionKind::FieldAccess { .. }
            | JavaExpressionKind::ArrayAccess => ValueCategory::Variable,
            JavaExpressionKind::MethodReference { .. } => ValueCategory::MethodReference,
            JavaExpressionKind::Unknown => ValueCategory::Unknown,
            _ => ValueCategory::Value,
        },
    }
}

/// Reason of a residual node when its plan degraded silently (§12).
///
/// Every `Plan` constructor pairs a degraded status with an uncertainty,
/// so this only ever fires for specs assembled outside a plan — the
/// alias-missing and empty-concatenation fallbacks of `commit`. Keeping
/// the residual's own reason here means such a node can never publish a
/// status change the validator would call unexplained.
fn residual_uncertainty(spec: &Spec, status: SemanticNodeStatus) -> Option<SemanticUncertainty> {
    if status == SemanticNodeStatus::Complete {
        return None;
    }
    match spec {
        Spec::Residual { reason, .. } => Some(SemanticUncertainty::new(
            UncertaintyReason::LostSourceInformation,
            reason.clone(),
            Vec::new(),
        )),
        _ => None,
    }
}

/// A read that cannot be proven free of effects (§7.5 rows 4–6: field
/// reads, array reads and lengths are shared, never duplicated).
fn read_like(may_throw: Option<bool>) -> SideEffectSummary {
    SideEffectSummary {
        effects: Vec::new(),
        is_pure: Some(false),
        may_throw,
        observable_order_required: true,
    }
}

/// Pure but not total: the operation can trap (§11.3).
fn throws_but_pure() -> SideEffectSummary {
    SideEffectSummary {
        effects: Vec::new(),
        is_pure: Some(true),
        may_throw: Some(true),
        observable_order_required: true,
    }
}

/// Effects of one stack-algebra opcode (§11.2).
fn algebraic_effect(opcode: u8) -> SideEffectSummary {
    match opcode {
        // Division and remainder trap on a zero divisor (JVMS 2.8.3).
        0x63 | 0x67 | 0x6b | 0x6f | 0x70 | 0x73 => throws_but_pure(),
        // A reference down-cast traps on a wrong type; `instanceof` does
        // not, and evaluates null as `false` (JVMS 6.5).
        0xc0 => throws_but_pure(),
        0xc1 => SideEffectSummary::pure(),
        // Monitors are observable by other threads (§11.2).
        0xc2 | 0xc3 => SideEffectSummary {
            effects: vec![SideEffectKind::MonitorOperation],
            is_pure: Some(false),
            may_throw: Some(true),
            observable_order_required: true,
        },
        0x60..=0x83 | 0x85..=0x98 => SideEffectSummary::pure(),
        _ => SideEffectSummary::unknown(),
    }
}

/// Effects of one field access (§11.2).
fn field_effect(kind: FieldAccessKind) -> SideEffectSummary {
    match kind {
        // A `getfield` reads memory another thread may change and can
        // dereference null; a `getstatic` can only be changed.
        FieldAccessKind::Get => read_like(Some(true)),
        FieldAccessKind::GetStatic => read_like(Some(false)),
        FieldAccessKind::Put => SideEffectSummary {
            effects: vec![SideEffectKind::FieldWrite],
            is_pure: Some(false),
            may_throw: Some(true),
            observable_order_required: true,
        },
        FieldAccessKind::PutStatic => SideEffectSummary {
            effects: vec![SideEffectKind::FieldWrite],
            is_pure: Some(false),
            may_throw: Some(false),
            observable_order_required: true,
        },
    }
}

/// Effects of one array operation (§11.2, §8.6).
fn array_effect(kind: &ArrayOpKind) -> SideEffectSummary {
    match kind {
        ArrayOpKind::Access { store: false, .. } | ArrayOpKind::Length => read_like(Some(true)),
        ArrayOpKind::Access { store: true, .. } => SideEffectSummary {
            effects: vec![SideEffectKind::ArrayWrite],
            is_pure: Some(false),
            may_throw: Some(true),
            observable_order_required: true,
        },
        ArrayOpKind::NewPrimitive { .. }
        | ArrayOpKind::NewReference { .. }
        | ArrayOpKind::NewMulti { .. } => SideEffectSummary {
            effects: vec![SideEffectKind::ArrayAllocation],
            is_pure: Some(false),
            may_throw: Some(true),
            observable_order_required: true,
        },
    }
}

/// Effects of one call site (§11.2, §8.8).
fn invocation_effect(spec: &Spec) -> SideEffectSummary {
    if matches!(spec, Spec::NewObject { .. }) {
        // `new T(args)` allocates *and* runs a constructor.
        return SideEffectSummary {
            effects: vec![
                SideEffectKind::ObjectAllocation,
                SideEffectKind::MethodInvocation,
            ],
            is_pure: Some(false),
            may_throw: Some(true),
            observable_order_required: true,
        };
    }
    if matches!(
        spec,
        Spec::Invoke(inner) if inner.surface == InvocationSurface::Dynamic
    ) {
        // A bootstrap method may do anything, so nothing is established
        // (§14.6: the call site is kept visible, its effects are not).
        return SideEffectSummary::unknown();
    }
    SideEffectSummary {
        effects: vec![SideEffectKind::MethodInvocation],
        is_pure: Some(false),
        may_throw: Some(true),
        observable_order_required: true,
    }
}

/// Effects of a node the JVM has no value for (§6.3).
fn added_effect(spec: &AddedSpec) -> SideEffectSummary {
    match spec {
        AddedSpec::LocalTarget { .. } => SideEffectSummary::pure(),
        AddedSpec::FieldTarget { .. } => read_like(Some(true)),
        AddedSpec::StaticFieldTarget { .. } => read_like(Some(false)),
        AddedSpec::ArrayTarget { .. } => SideEffectSummary {
            effects: vec![SideEffectKind::ArrayWrite],
            is_pure: Some(false),
            may_throw: Some(true),
            observable_order_required: true,
        },
        AddedSpec::TextSegment { .. }
        | AddedSpec::NumberSegment { .. }
        | AddedSpec::NullLiteral { .. }
        | AddedSpec::BoolLiteral { .. }
        | AddedSpec::CastArg { .. } => SideEffectSummary::pure(),
        // A relational operator over already-resolved operands is total:
        // `==` and `<` on the JVM never unbox and never trap (§11.3).
        AddedSpec::Guard { .. } => SideEffectSummary::pure(),
    }
}

/// Whether one verification type can carry the given primitive (§9.5).
///
/// The JVM spells `boolean`, `byte`, `char` and `short` as `int`, so a
/// `Boolean.valueOf(I)` call *is* the boxing of a `boolean`.
fn primitive_matches_verification(primitive: PrimitiveType, value: &VerificationType) -> bool {
    let integer_backed = matches!(
        primitive,
        PrimitiveType::Boolean
            | PrimitiveType::Byte
            | PrimitiveType::Char
            | PrimitiveType::Short
            | PrimitiveType::Int
    );
    match value {
        VerificationType::Integer => integer_backed,
        VerificationType::Long => primitive == PrimitiveType::Long,
        VerificationType::Float => primitive == PrimitiveType::Float,
        VerificationType::Double => primitive == PrimitiveType::Double,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Validation (§17)
// ---------------------------------------------------------------------------

/// The ten validator categories of §17.1.
///
/// Each one is a *view* of the published graph, not a separate pass over
/// the input: the validator's job is to prove that what this stage
/// published is self-consistent, and §17.3 forbids repairing anything it
/// finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ExpressionValidationCode {
    /// `DependencyValidator`: operand, binding, root and edge completeness.
    Dependency,
    /// `TypeValidator`: every node carries a usable result type.
    Type,
    /// `OperatorValidator`: operator, shape and operand count agree.
    Operator,
    /// `EvaluationOrderValidator`: the declared order matches the shape.
    EvaluationOrder,
    /// `SideEffectValidator`: purity and effects are never overstated.
    SideEffect,
    /// `InvocationValidator`: call targets and argument lists match.
    Invocation,
    /// `ConversionValidator`: conversions are spelled as they must be.
    Conversion,
    /// `PrecedenceValidator`: the parenthesis decisions of §10 are kept.
    Precedence,
    /// `ProvenanceValidator`: no node lost its input evidence.
    Provenance,
    /// `CycleValidator`: the operand graph is acyclic.
    Cycle,
}

impl ExpressionValidationCode {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Dependency => "dependency",
            Self::Type => "type",
            Self::Operator => "operator",
            Self::EvaluationOrder => "evaluation-order",
            Self::SideEffect => "side-effect",
            Self::Invocation => "invocation",
            Self::Conversion => "conversion",
            Self::Precedence => "precedence",
            Self::Provenance => "provenance",
            Self::Cycle => "cycle",
        }
    }

    /// The code a validator finding carries (§17.3, frozen plan
    /// decision 3).
    ///
    /// A validator failure is by definition an internal-consistency
    /// violation: the stage either published a graph that contradicts
    /// itself or broke one of the rules this module implements, so
    /// `CV-RCV-INT-001` is the honest code. Degradation of a *result*
    /// never comes from here — it comes from the stage findings.
    pub fn diagnostic_code(self) -> &'static str {
        let _ = self;
        codes::RCV_INT_001
    }
}

/// One validator finding (§17.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExpressionValidationIssue {
    /// Category that produced the finding.
    pub category: ExpressionValidationCode,
    /// Node the finding is about, when it is about a single node.
    pub node: Option<JavaExpressionId>,
    /// Deterministic detail text.
    pub message: String,
}

/// §17.2 validation result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExpressionValidationResult {
    /// No error was found.
    pub valid: bool,
    /// Internal-consistency violations; each one fails the stage.
    pub errors: Vec<ExpressionValidationIssue>,
    /// Findings that annotate the result without invalidating it.
    pub warnings: Vec<ExpressionValidationIssue>,
    /// Nodes knowingly left incomplete (residual shape, unknown type).
    pub incomplete_nodes: Vec<JavaExpressionId>,
}

impl ExpressionValidationResult {
    /// Whether the graph is both valid and free of findings.
    pub fn is_clean(&self) -> bool {
        self.valid && self.warnings.is_empty() && self.incomplete_nodes.is_empty()
    }
}

/// Node lookup index of one validation pass.
///
/// The graph is an arena referenced by string identity, and several
/// checks follow operand edges; scanning `nodes` per lookup would be
/// quadratic in a method with thousands of values, so the ids are sorted
/// once and binary-searched. The order is content-derived, which keeps
/// the findings of a run reproducible (frozen plan decision 5).
struct NodeIndex<'a> {
    graph: &'a ExpressionGraph,
    positions: Vec<usize>,
}

impl<'a> NodeIndex<'a> {
    /// Indexes one graph by node identity.
    fn new(graph: &'a ExpressionGraph) -> Self {
        let mut positions: Vec<usize> = (0..graph.nodes.len()).collect();
        positions.sort_by_key(|index| graph.nodes[*index].id.clone());
        Self { graph, positions }
    }

    /// Node with the given identity.
    fn find(&self, id: &JavaExpressionId) -> Option<&'a ExpressionNode> {
        let position = self
            .positions
            .binary_search_by_key(&id, |index| &self.graph.nodes[*index].id)
            .ok()?;
        self.graph.nodes.get(self.positions[position])
    }
}

/// Accumulator shared by the ten checks.
#[derive(Debug, Default)]
struct Findings {
    errors: Vec<ExpressionValidationIssue>,
    warnings: Vec<ExpressionValidationIssue>,
    incomplete: Vec<JavaExpressionId>,
}

impl Findings {
    /// Records an internal-consistency violation.
    fn error(
        &mut self,
        category: ExpressionValidationCode,
        node: Option<JavaExpressionId>,
        message: String,
    ) {
        self.errors.push(ExpressionValidationIssue {
            category,
            node,
            message,
        });
    }

    /// Records a finding that only annotates the result.
    fn warning(
        &mut self,
        category: ExpressionValidationCode,
        node: Option<JavaExpressionId>,
        message: String,
    ) {
        self.warnings.push(ExpressionValidationIssue {
            category,
            node,
            message,
        });
    }

    /// Records a knowingly incomplete node.
    fn incomplete(&mut self, id: JavaExpressionId) {
        self.incomplete.push(id);
    }
}

/// The §17.1 validator.
///
/// Checks only, never repairs (§17.3): anything that comes out of here is
/// a statement about the published graph, and the caller decides what the
/// run status becomes.
pub struct ExpressionValidator<'a> {
    graph: &'a ExpressionGraph,
    options: &'a ExpressionRecoveryOptions,
    /// SSA values the input arena declares; bindings must stay inside it.
    arena_values: u32,
    /// Whether the stage was allowed to keep conservative parentheses; the
    /// §10.4 re-derivation only applies when it was.
    preserve_parentheses: bool,
}

impl<'a> ExpressionValidator<'a> {
    /// Validates one graph against the options the stage ran with.
    pub fn new(graph: &'a ExpressionGraph, options: &'a ExpressionRecoveryOptions) -> Self {
        Self {
            graph,
            options,
            arena_values: 0,
            preserve_parentheses: options.preserve_parentheses,
        }
    }

    /// Declares how many SSA values the input had (§17.1 dependency
    /// completeness is meaningless without the arena size).
    #[must_use]
    pub fn with_arena_values(mut self, values: u32) -> Self {
        self.arena_values = values;
        self
    }

    /// Runs the ten categories in declaration order and collects their
    /// findings.
    pub fn validate(&self) -> ExpressionValidationResult {
        let index = NodeIndex::new(self.graph);
        let mut findings = Findings::default();
        self.check_dependencies(&index, &mut findings);
        self.check_types(&mut findings);
        self.check_operators(&index, &mut findings);
        self.check_evaluation_order(&index, &mut findings);
        self.check_side_effects(&index, &mut findings);
        self.check_invocations(&index, &mut findings);
        self.check_conversions(&index, &mut findings);
        self.check_precedence(&index, &mut findings);
        self.check_provenance(&mut findings);
        self.check_cycles(&index, &mut findings);
        ExpressionValidationResult {
            valid: findings.errors.is_empty(),
            errors: findings.errors,
            warnings: findings.warnings,
            incomplete_nodes: findings.incomplete,
        }
    }

    /// `DependencyValidator`: every reference in the published graph
    /// resolves, and the derived views (roots, edges) say exactly what
    /// the nodes say (§6.2, §17.1).
    fn check_dependencies(&self, index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Dependency;
        for node in &self.graph.nodes {
            for (position, operand) in node.operands.iter().enumerate() {
                if index.find(operand).is_none() {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "operand {} ({}) of {} is not a node of the graph",
                            position,
                            operand.as_str(),
                            node.id.as_str()
                        ),
                    );
                }
            }
        }
        for (value, id) in &self.graph.value_bindings {
            if self.arena_values != 0 && value >= &self.arena_values {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "value v{value} is outside the input arena of {} values",
                        self.arena_values
                    ),
                );
            }
            if index.find(id).is_none() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!("the binding of v{value} does not resolve to a node"),
                );
            }
        }
        for (id, incoming) in &self.graph.phi_inputs {
            if index.find(id).is_none() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!("the merge node {} is not published", id.as_str()),
                );
            }
            if self.arena_values != 0 && incoming.iter().any(|value| *value >= self.arena_values) {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!(
                        "an incoming value of merge {} is outside the arena",
                        id.as_str()
                    ),
                );
            }
        }
        for id in self.graph.local_slots.keys() {
            if index.find(id).is_none() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!("the slot record of {} has no node", id.as_str()),
                );
            }
        }
        for id in &self.graph.parenthesized {
            if index.find(id).is_none() {
                findings.error(
                    CATEGORY,
                    Some(id.clone()),
                    format!("the parenthesis record of {} has no node", id.as_str()),
                );
            }
        }
        let expected_roots = roots_of(&self.graph.nodes);
        if expected_roots != self.graph.roots {
            findings.error(
                CATEGORY,
                None,
                format!(
                    "the published root set ({} entries) is not the set of unconsumed nodes ({} entries)",
                    self.graph.roots.len(),
                    expected_roots.len()
                ),
            );
        }
        let expected_edges = dependency_edges(&self.graph.nodes);
        if expected_edges != self.graph.dependencies {
            findings.error(
                CATEGORY,
                None,
                format!(
                    "the published edge set ({} edges) is not the set of operand relations ({} edges)",
                    self.graph.dependencies.len(),
                    expected_edges.len()
                ),
            );
        }
    }

    /// `TypeValidator`: a node whose result type is not established is
    /// reported, never guessed (§9.1, §17.1).
    fn check_types(&self, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Type;
        for node in &self.graph.nodes {
            if node.expression_type.is_unknown() {
                findings.incomplete(node.id.clone());
            }
            if matches!(
                node.expression_kind,
                JavaExpressionKind::Literal(JavaConstantSemantic::Unknown)
            ) {
                findings.warning(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} is a literal the input could not resolve",
                        node.id.as_str()
                    ),
                );
            }
            if matches!(
                &node.expression_kind,
                JavaExpressionKind::NewObject { created, .. }
                    | JavaExpressionKind::NewArray { created, .. }
                    if created.is_unknown()
            ) {
                findings.warning(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "the created type of allocation node {} is not established",
                        node.id.as_str()
                    ),
                );
            }
        }
    }

    /// `OperatorValidator`: shape, operator and operand count agree
    /// (§8, §17.1).
    fn check_operators(&self, _index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Operator;
        for node in &self.graph.nodes {
            let operands = node.operands.len();
            let expected = match &node.expression_kind {
                JavaExpressionKind::Binary { .. } => Some(2usize),
                JavaExpressionKind::Unary { .. } => Some(1),
                JavaExpressionKind::Assignment => Some(2),
                JavaExpressionKind::CompoundAssignment { .. } => Some(2),
                JavaExpressionKind::Conditional => Some(3),
                JavaExpressionKind::ArrayAccess => Some(2),
                JavaExpressionKind::Cast { .. } => Some(1),
                JavaExpressionKind::InstanceOf { .. } => Some(1),
                JavaExpressionKind::Parenthesized => Some(1),
                JavaExpressionKind::FieldAccess { target, .. } => {
                    Some(usize::from(target.is_some()))
                }
                JavaExpressionKind::MethodInvocation(inner)
                | JavaExpressionKind::ConstructorInvocation(inner) => {
                    Some(inner.arguments.len() + usize::from(inner.receiver.is_some()))
                }
                JavaExpressionKind::NewObject { arguments, .. } => Some(arguments.len()),
                JavaExpressionKind::NewArray {
                    dimensions,
                    initializer,
                    ..
                } => Some(dimensions.len() + initializer.len()),
                JavaExpressionKind::Lambda { captures, .. } => Some(captures.len()),
                // A bound reference carries its captured receiver as operand
                // zero; an unbound or static one qualifies by owner and carries
                // none (§14.4). The kind does not record which, so the count is
                // not checked here.
                JavaExpressionKind::MethodReference { .. } => None,
                JavaExpressionKind::Literal(_)
                | JavaExpressionKind::VariableReference { .. }
                | JavaExpressionKind::ThisReference
                | JavaExpressionKind::SuperReference
                | JavaExpressionKind::ClassLiteral { .. }
                | JavaExpressionKind::ArrayInitializer => Some(0),
                // A residual node keeps whatever operands the input had:
                // its count carries no Java meaning until §16.3 resolves
                // the shape, so it is not checked.
                JavaExpressionKind::Unknown => None,
            };
            if expected.is_some_and(|need| need != operands) {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} has {} operand(s), which its shape {} does not allow",
                        node.id.as_str(),
                        operands,
                        node.expression_kind.tag()
                    ),
                );
            }
            let misplaced = match &node.expression_kind {
                JavaExpressionKind::Binary { operator } => !is_binary_operator(*operator),
                JavaExpressionKind::Unary { operator } => !is_unary_operator(*operator),
                JavaExpressionKind::CompoundAssignment { operator } => {
                    !is_compound_operator(*operator)
                }
                _ => false,
            };
            if misplaced {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} uses an operator that Java does not spell in that shape",
                        node.id.as_str()
                    ),
                );
            }
            if node.is_residual() {
                findings.incomplete(node.id.clone());
            }
        }
    }

    /// `EvaluationOrderValidator`: the declared order is the one the
    /// shape has, and a shape with several operands never claims "no
    /// order" (§11.1, §17.1).
    fn check_evaluation_order(&self, _index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::EvaluationOrder;
        for node in &self.graph.nodes {
            let order = node.properties.evaluation_order;
            let residual = matches!(node.expression_kind, JavaExpressionKind::Unknown);
            if residual {
                if order != EvaluationOrder::Unknown {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "{} has no established shape, so it must not claim an evaluation order",
                            node.id.as_str()
                        ),
                    );
                }
                continue;
            }
            if node.operands.len() > 1 && order == EvaluationOrder::Unknown {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} evaluates {} operands without an order (§11.1 forbids reordering it)",
                        node.id.as_str(),
                        node.operands.len()
                    ),
                );
            }
            let expected = match &node.expression_kind {
                // Short-circuit operators are the one case where Java
                // spells the order into the expression (§8.2).
                JavaExpressionKind::Binary {
                    operator: JavaOperator::LogicalAnd | JavaOperator::LogicalOr,
                } => EvaluationOrder::Explicit,
                _ => EvaluationOrder::LeftToRight,
            };
            if order != expected && order != EvaluationOrder::Unknown {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} declares {:?} where its shape requires {:?}",
                        node.id.as_str(),
                        order,
                        expected
                    ),
                );
            }
        }
    }

    /// `SideEffectValidator`: no parent claims more purity than its
    /// children can support, and the §7.5 duplication table is the one
    /// this stage published (§11.3, §17.1).
    fn check_side_effects(&self, index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::SideEffect;
        for node in &self.graph.nodes {
            for operand in &node.operands {
                let Some(child) = index.find(operand) else {
                    continue;
                };
                if node.side_effects.is_pure == Some(true)
                    && child.side_effects.is_pure != Some(true)
                {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "{} is proven pure while its operand {} is not",
                            node.id.as_str(),
                            child.id.as_str()
                        ),
                    );
                }
                if node.side_effects.may_throw == Some(false)
                    && child.side_effects.may_throw != Some(false)
                {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "{} is proven total while its operand {} is not",
                            node.id.as_str(),
                            child.id.as_str()
                        ),
                    );
                }
                for effect in &child.side_effects.effects {
                    if !node.side_effects.effects.contains(effect) {
                        findings.error(
                            CATEGORY,
                            Some(node.id.clone()),
                            format!(
                                "{} drops effect {} that operand {} declares",
                                node.id.as_str(),
                                effect.tag(),
                                child.id.as_str()
                            ),
                        );
                    }
                }
            }
            if node.properties.has_side_effect != node.side_effects.is_pure.map(|pure| !pure) {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!("{} contradicts its own effect summary", node.id.as_str()),
                );
            }
            let expected = inlining_decision(node, self.options);
            if expected != node.inlining {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} carries {} where the §7.5 table says {}",
                        node.id.as_str(),
                        node.inlining.tag(),
                        expected.tag()
                    ),
                );
            }
            if node.use_count > 1 && !node.side_effects.is_pure() && node.inlining.may_duplicate() {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} is used {} times, is not proven pure, and may still be duplicated",
                        node.id.as_str(),
                        node.use_count
                    ),
                );
            }
        }
    }

    /// `InvocationValidator`: a call node's target, receiver and
    /// argument list describe the same call (§8.7, §14.6, §17.1).
    fn check_invocations(&self, _index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Invocation;
        for node in &self.graph.nodes {
            let inner = match &node.expression_kind {
                JavaExpressionKind::MethodInvocation(inner)
                | JavaExpressionKind::ConstructorInvocation(inner) => inner,
                JavaExpressionKind::MethodReference { method } => {
                    if method.name.is_empty() {
                        findings.error(
                            CATEGORY,
                            Some(node.id.clone()),
                            format!("{} references a method that has no name", node.id.as_str()),
                        );
                    }
                    continue;
                }
                _ => continue,
            };
            if inner.method.name.is_empty() {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!("{} invokes a method that has no name", node.id.as_str()),
                );
            }
            let arity_mismatch = descriptor_parameter_count(&inner.method.descriptor)
                .filter(|need| *need != inner.arguments.len());
            if let Some(need) = arity_mismatch {
                // A dynamic site's descriptor belongs to the
                // bootstrap linkage, so §14.6 legitimately keeps
                // operands the descriptor does not list: the
                // mismatch is reported there, not failed.
                if inner.surface == InvocationSurface::Dynamic {
                    findings.warning(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "dynamic site {} receives {} argument(s), its descriptor lists {need}",
                            inner.method.name,
                            inner.arguments.len()
                        ),
                    );
                } else {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "{}.{} receives {} argument(s), its descriptor lists {need}",
                            inner.method.name,
                            node.id.as_str(),
                            inner.arguments.len()
                        ),
                    );
                }
            }
            if inner.receiver.is_some()
                && matches!(
                    inner.invocation_kind,
                    InvocationKind::Static | InvocationKind::Dynamic
                )
            {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} has a receiver expression although {} calls do not",
                        node.id.as_str(),
                        inner.invocation_kind.tag()
                    ),
                );
            }
            if inner.receiver.is_some()
                && matches!(
                    inner.surface,
                    InvocationSurface::SuperCall | InvocationSurface::ChainedInitializer
                )
            {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} spells {} with a receiver expression, which Java does not",
                        node.id.as_str(),
                        inner.surface.tag()
                    ),
                );
            }
            if inner.surface == InvocationSurface::Unknown {
                findings.warning(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!("{} keeps an undecided call surface", node.id.as_str()),
                );
            }
            if inner.surface == InvocationSurface::Dynamic
                && node.status == SemanticNodeStatus::Complete
            {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} is a dynamic call site published as complete (§14.6 forbids it)",
                        node.id.as_str()
                    ),
                );
            }
        }
    }

    /// `ConversionValidator`: a conversion is spelled the way Java must
    /// spell it, and an unstated conversion never silently disappears
    /// (§9.4, §17.1).
    fn check_conversions(&self, index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Conversion;
        for node in &self.graph.nodes {
            match &node.expression_kind {
                JavaExpressionKind::Cast { target, explicit } => {
                    if target.is_unknown() {
                        findings.incomplete(node.id.clone());
                        continue;
                    }
                    let Some(operand) = node.operands.first().and_then(|id| index.find(id)) else {
                        continue;
                    };
                    let (Some(from), Some(to)) =
                        (primitive_of(&operand.expression_type), primitive_of(target))
                    else {
                        // At least one side is not a primitive: the
                        // conversion is a reference or boxing form whose
                        // spelling is decided by the operand alone.
                        continue;
                    };
                    let kind = classify_conversion(Some(from), Some(to));
                    if kind.requires_explicit_cast() && !explicit {
                        findings.error(
                            CATEGORY,
                            Some(node.id.clone()),
                            format!(
                                "{} converts {} to {} and Java writes that conversion with a cast",
                                node.id.as_str(),
                                from.name(),
                                to.name()
                            ),
                        );
                    }
                    if kind.is_implicit() && *explicit {
                        findings.warning(
                            CATEGORY,
                            Some(node.id.clone()),
                            format!(
                                "{} spells the implicit {} to {} conversion as a cast",
                                node.id.as_str(),
                                from.name(),
                                to.name()
                            ),
                        );
                    }
                }
                JavaExpressionKind::InstanceOf { tested, .. } if tested.is_unknown() => {
                    findings.incomplete(node.id.clone());
                }
                _ => {}
            }
        }
    }

    /// `PrecedenceValidator`: the parenthesis decisions of §10 are the
    /// ones the published graph can support, and none was dropped
    /// silently (§10.3, §10.4, §17.1).
    fn check_precedence(&self, index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Precedence;
        if !self.preserve_parentheses {
            // The stage was told not to keep pairs, so the graph records
            // none; re-deriving requirements here would flag the run for
            // a policy it was asked to apply.
            return;
        }
        let mut required: BTreeSet<JavaExpressionId> = BTreeSet::new();
        for node in &self.graph.nodes {
            let parent = PrecedenceProfile::of(&node.expression_kind);
            if parent.precedence.is_none() {
                continue;
            }
            for (position, on_left) in operand_parenthesis_positions(&node.expression_kind) {
                let Some(operand) = node.operands.get(position) else {
                    continue;
                };
                let Some(child) = index.find(operand) else {
                    continue;
                };
                let profile = PrecedenceProfile::of(&child.expression_kind);
                if OperatorTable::needs_parentheses(&parent, &profile, on_left).is_required() {
                    required.insert(operand.clone());
                }
            }
        }
        for node in &self.graph.nodes {
            for operand in &node.operands {
                if required.contains(operand) && !self.graph.parenthesized.contains(operand) {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!(
                            "{} needs parentheses around {} (§10.3) and the graph does not record them",
                            node.id.as_str(),
                            operand.as_str()
                        ),
                    );
                }
            }
        }
        for recorded in &self.graph.parenthesized {
            if !required.contains(recorded) {
                findings.warning(
                    CATEGORY,
                    Some(recorded.clone()),
                    format!(
                        "{} is wrapped although no parent requires it",
                        recorded.as_str()
                    ),
                );
            }
        }
    }

    /// `ProvenanceValidator`: no node lost its input evidence, and no
    /// degradation is stated without a reason (§4.3, §12, §17.1).
    fn check_provenance(&self, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Provenance;
        for node in &self.graph.nodes {
            if node.provenance.sources.is_empty() {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!("{} carries no input evidence", node.id.as_str()),
                );
            }
            if node.ssa_value.is_some() && node.bytecode_offset.is_none() {
                findings.warning(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} explains an SSA value whose bytecode offset is not recorded",
                        node.id.as_str()
                    ),
                );
            }
            if node.status != SemanticNodeStatus::Complete && node.uncertainty.is_empty() {
                findings.error(
                    CATEGORY,
                    Some(node.id.clone()),
                    format!(
                        "{} is {} without stating why (§12)",
                        node.id.as_str(),
                        node.status.tag()
                    ),
                );
            }
        }
    }

    /// `CycleValidator`: the operand relation is a DAG (§6.2, §17.1).
    ///
    /// Kahn's algorithm runs on the *reverse* reading of the edges — a
    /// node is settled once every operand is settled — and is iterative,
    /// so a pathological graph cannot overflow the call stack (frozen
    /// plan decision 5).
    fn check_cycles(&self, _index: &NodeIndex<'_>, findings: &mut Findings) {
        const CATEGORY: ExpressionValidationCode = ExpressionValidationCode::Cycle;
        let count = self.graph.nodes.len();
        let mut position_of: BTreeMap<&JavaExpressionId, usize> = BTreeMap::new();
        for (position, node) in self.graph.nodes.iter().enumerate() {
            position_of.insert(&node.id, position);
        }
        let mut pending: Vec<usize> = Vec::with_capacity(count);
        let mut parents: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (position, node) in self.graph.nodes.iter().enumerate() {
            let mut operands = 0usize;
            for operand in &node.operands {
                let Some(child) = position_of.get(operand).copied() else {
                    continue;
                };
                if child == position {
                    findings.error(
                        CATEGORY,
                        Some(node.id.clone()),
                        format!("{} is its own operand", node.id.as_str()),
                    );
                    continue;
                }
                operands += 1;
                parents[child].push(position);
            }
            pending.push(operands);
        }
        let mut queue: VecDeque<usize> = (0..count)
            .filter(|position| pending[*position] == 0)
            .collect();
        let mut settled = 0usize;
        while let Some(current) = queue.pop_front() {
            settled += 1;
            let direct = std::mem::take(&mut parents[current]);
            for &parent in &direct {
                pending[parent] -= 1;
                if pending[parent] == 0 {
                    queue.push_back(parent);
                }
            }
        }
        if settled != count {
            let stuck: Vec<&str> = (0..count)
                .filter(|position| pending[*position] > 0)
                .map(|position| self.graph.nodes[position].id.as_str())
                .take(3)
                .collect();
            findings.error(
                CATEGORY,
                None,
                format!(
                    "the operand graph is not acyclic: {} node(s) depend on a cycle, starting at {}",
                    count - settled,
                    stuck.join(", ")
                ),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Validator helpers
// ---------------------------------------------------------------------------

/// Operand positions that carry a parenthesis decision (§10.3).
///
/// The stage records its pairs through this table and the validator
/// re-derives them through the same table, so the two can never drift.
fn operand_parenthesis_positions(kind: &JavaExpressionKind) -> Vec<(usize, bool)> {
    match kind {
        JavaExpressionKind::Binary { .. } => vec![(0, true), (1, false)],
        JavaExpressionKind::Unary { .. }
        | JavaExpressionKind::Cast { .. }
        | JavaExpressionKind::InstanceOf { .. } => vec![(0, false)],
        JavaExpressionKind::Assignment | JavaExpressionKind::CompoundAssignment { .. } => {
            vec![(1, false)]
        }
        JavaExpressionKind::Conditional => vec![(0, true), (1, false), (2, false)],
        _ => Vec::new(),
    }
}

/// Whether Java writes `operator` as a binary operator (§8.2).
fn is_binary_operator(operator: JavaOperator) -> bool {
    matches!(
        OperatorTable::precedence(operator),
        Precedence::Multiplicative
            | Precedence::Additive
            | Precedence::Shift
            | Precedence::Relational
            | Precedence::Equality
            | Precedence::BitAnd
            | Precedence::BitXor
            | Precedence::BitOr
            | Precedence::LogicalAnd
            | Precedence::LogicalOr
    )
}

/// Whether Java writes `operator` as a unary operator (§8.2, §15.1).
fn is_unary_operator(operator: JavaOperator) -> bool {
    matches!(
        OperatorTable::precedence(operator),
        Precedence::Unary | Precedence::Postfix
    )
}

/// Whether Java writes `operator` as a compound assignment (§8.4).
fn is_compound_operator(operator: JavaOperator) -> bool {
    !matches!(operator, JavaOperator::Assign)
        && matches!(OperatorTable::precedence(operator), Precedence::Assignment)
}

/// Nodes no other node consumes: the anchors statement recovery reads
/// (§6.2, §5.3).
fn roots_of(nodes: &[ExpressionNode]) -> Vec<JavaExpressionId> {
    let mut referenced: BTreeSet<&JavaExpressionId> = BTreeSet::new();
    for node in nodes {
        for operand in &node.operands {
            referenced.insert(operand);
        }
    }
    nodes
        .iter()
        .filter(|node| !referenced.contains(&node.id))
        .map(|node| node.id.clone())
        .collect()
}

/// Producer→consumer edges, in node order then operand order (§6.2).
fn dependency_edges(nodes: &[ExpressionNode]) -> Vec<ExpressionDependency> {
    let mut out = Vec::new();
    for node in nodes {
        for (position, operand) in node.operands.iter().enumerate() {
            out.push(ExpressionDependency {
                producer: operand.clone(),
                consumer: node.id.clone(),
                operand_position: u16::try_from(position).unwrap_or(u16::MAX),
            });
        }
    }
    out
}

/// Number of parameters a JVM method descriptor declares (§8.7 check 4).
///
/// This asks the M1 descriptor parser instead of scanning characters. An array
/// is one parameter however many dimensions precede its base type, and the
/// previous loop counted every `[` as a parameter of its own, so
/// `([Ljava/lang/Object;)Ljava/util/List;` read as two. Every call passing an
/// array then looked short by one operand, §8.7 raised CV-RCV-INT-001 as an
/// error, and the whole recovered body was discarded for it.
fn descriptor_parameter_count(descriptor: &str) -> Option<usize> {
    parse_method_descriptor(descriptor)
        .ok()
        .map(|parsed| parsed.parameters.len())
}

/// Primitive spelling of a type reference, when it is one (§9.4).
///
/// The reference carries only its source spelling, which is enough: the
/// conversion table is keyed by the eight primitive names and anything
/// else is a reference conversion decided by the operand alone.
fn primitive_of(reference: &JavaTypeRef) -> Option<PrimitiveType> {
    match reference.display_name.as_deref() {
        Some("boolean") => Some(PrimitiveType::Boolean),
        Some("byte") => Some(PrimitiveType::Byte),
        Some("short") => Some(PrimitiveType::Short),
        Some("char") => Some(PrimitiveType::Char),
        Some("int") => Some(PrimitiveType::Int),
        Some("long") => Some(PrimitiveType::Long),
        Some("float") => Some(PrimitiveType::Float),
        Some("double") => Some(PrimitiveType::Double),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Stage entry point (§18)
// ---------------------------------------------------------------------------

/// Artifacts the driver owns when the walk ends.
struct Resolved {
    nodes: Vec<ExpressionNode>,
    bindings: BTreeMap<u32, JavaExpressionId>,
    aliases: BTreeSet<u32>,
    local_slots: BTreeMap<JavaExpressionId, u16>,
    parenthesized: BTreeSet<JavaExpressionId>,
    phi_inputs: BTreeMap<JavaExpressionId, Vec<u32>>,
    branch_conditions: BTreeMap<u32, JavaExpressionId>,
    /// CFG head block → chain members the head's condition carries (§9.1).
    condition_chains: BTreeMap<u32, Vec<u32>>,
    findings: Vec<(u32, Finding)>,
    status: ExpressionRecoveryStatus,
    stop: Option<String>,
    cancelled: bool,
    charged_bytes: u64,
}

impl<'a> Resolver<'a> {
    /// Ends the run, reading the budget while its borrow is still held.
    fn finish(self) -> Resolved {
        let cancelled = self.cancelled.is_cancelled();
        Resolved {
            nodes: self.nodes,
            bindings: self.bindings,
            aliases: self.aliases,
            local_slots: self.local_slots,
            parenthesized: self.parenthesized,
            phi_inputs: self.phi_inputs,
            branch_conditions: self.branch_conditions,
            condition_chains: self.condition_chains,
            findings: self.findings,
            status: self.status,
            stop: self.stop,
            cancelled,
            charged_bytes: self.budget.used(),
        }
    }
}

/// Recovers the expression graph of one method (§18.1).
///
/// The pipeline order is fixed by the specification: classify the input
/// (§4.2), discover the foldings and ternaries that need a whole-method
/// view (§8.8, §12.1, §13.1), resolve (§7.2), assemble the graph (§6.2),
/// validate it (§17) and only then decide the published status (§16).
pub fn recover_expressions(
    request: ExpressionRecoveryRequest<'_>,
) -> RecoveryOutcome<ExpressionRecoveryResult> {
    let input = request.input;
    let empty = RecoveryStatistics::default();
    let input_status = ExpressionInputStatus::classify(input);
    if input_status == ExpressionInputStatus::Unsupported {
        return RecoveryOutcome::unsupported(
            RecoveryDiagnostic::new(
                RecoveryStage::Expression,
                codes::RCV_EXPR_001,
                format!(
                    "expression recovery needs a lifted method body; {} does not provide one",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }
    let (Some(ssa), Some(def_use)) = (input.ssa.as_ref(), input.def_use.as_ref()) else {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Expression,
                codes::RCV_EXPR_001,
                format!(
                    "{} is consumed for expression recovery without SSA or def-use (§4.3 rule 2)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    };
    if input_status == ExpressionInputStatus::Invalid {
        return RecoveryOutcome::failed(
            RecoveryDiagnostic::new(
                RecoveryStage::Expression,
                codes::RCV_EXPR_001,
                format!(
                    "the input of {} contradicts itself and must not be consumed (§4.3)",
                    input.method_label
                ),
            )
            .with_method(input.method_label.clone()),
            empty,
        );
    }

    let arena_values = u32::try_from(ssa.values.len()).unwrap_or(u32::MAX);
    let folds = Folds::discover(ssa, def_use, &request.options);
    let ternaries = Ternaries::discover(input, ssa);
    let context = input.method_context.as_str();
    let mut resolver = Resolver::new(
        input,
        ssa,
        def_use,
        &folds,
        &ternaries,
        &request.options,
        &request.limits,
        request.budget,
        request.types,
        context,
        request.cancellation.clone(),
    );
    resolver.run();
    resolver.mint_branch_conditions();
    let Resolved {
        nodes,
        bindings,
        aliases,
        local_slots,
        parenthesized,
        phi_inputs,
        branch_conditions,
        condition_chains,
        findings,
        status: stage_status,
        stop,
        cancelled,
        charged_bytes,
    } = resolver.finish();

    let graph = ExpressionGraph {
        method_id: SemanticIdBuilder::method_id(
            &input.owner_class,
            &input.method_name,
            &input.method_descriptor,
        ),
        roots: roots_of(&nodes),
        dependencies: dependency_edges(&nodes),
        status: stage_status,
        value_bindings: bindings,
        value_aliases: aliases,
        phi_inputs,
        branch_conditions,
        folded_branches: ternaries.subsumed,
        condition_chains,
        deferred_conditionals: ternaries.deferred,
        local_slots,
        parenthesized,
        nodes,
    };
    let mut status = stage_status;
    if input_status == ExpressionInputStatus::Partial {
        status = ExpressionRecoveryStatus::worst(status, ExpressionRecoveryStatus::Partial);
    }
    if stop.is_some() {
        // §19.3: a resource boundary is a statement about the run, not
        // about the values, and it must be visible in the status too.
        status = ExpressionRecoveryStatus::worst(status, ExpressionRecoveryStatus::Partial);
    }

    let validation = ExpressionValidator::new(&graph, &request.options)
        .with_arena_values(arena_values)
        .validate();
    let statistics = stage_statistics(charged_bytes, graph.nodes.len());
    let mut diagnostics = Vec::new();
    if !validation.valid {
        for issue in &validation.errors {
            diagnostics.push(
                RecoveryDiagnostic::new(
                    RecoveryStage::Expression,
                    issue.category.diagnostic_code(),
                    format!(
                        "[{}] {message}",
                        issue.category.tag(),
                        message = issue.message
                    ),
                )
                .with_method(input.method_label.clone()),
            );
        }
        return RecoveryOutcome::with_status(RecoveryStatus::Failed, None, diagnostics, statistics);
    }
    for issue in &validation.warnings {
        diagnostics.push(
            RecoveryDiagnostic::info(
                RecoveryStage::Expression,
                issue.category.diagnostic_code(),
                format!(
                    "[{}] {message}",
                    issue.category.tag(),
                    message = issue.message
                ),
            )
            .with_method(input.method_label.clone()),
        );
    }
    for (value, finding) in &findings {
        diagnostics.push(finding_diagnostic(input, ssa, *value, finding));
    }
    for deferred in &graph.deferred_conditionals {
        diagnostics.push(
            RecoveryDiagnostic::info(
                RecoveryStage::Expression,
                codes::RCV_EXPR_010,
                format!(
                    "conditional at offset {offset} is left to control-flow recovery: {reason}",
                    offset = deferred.bytecode_offset,
                    reason = deferred.reason
                ),
            )
            .with_method(input.method_label.clone())
            .with_bytecode_offset(deferred.bytecode_offset),
        );
    }
    if let Some(reason) = &stop {
        diagnostics.push(
            RecoveryDiagnostic::warning(
                RecoveryStage::Expression,
                codes::RCV_EXPR_002,
                format!("expression recovery stopped early: {reason}"),
            )
            .with_method(input.method_label.clone()),
        );
    }

    let expressions = graph
        .nodes
        .iter()
        .map(ExpressionNode::to_model_expression)
        .collect();
    if cancelled {
        // §18.1 with JRX-M4-011 §9: cancelled is its own status, never a
        // failure, and the nodes recovered so far stay published.
        diagnostics.push(
            RecoveryDiagnostic::informational(
                RecoveryStatus::Cancelled,
                RecoveryStage::Cancellation,
                codes::RCV_CAN_001,
                "expression recovery stopped at a cancellation boundary; partial results preserved",
            )
            .with_method(input.method_label.clone()),
        );
    }
    // The stage result and the outcome both report the findings: the
    // result owns them for the per-method record the pipeline
    // aggregates, the outcome carries them for the caller.
    let outcome_diagnostics = diagnostics;
    let result = ExpressionRecoveryResult {
        graph: Some(graph),
        expressions,
        status,
        diagnostics: outcome_diagnostics.clone(),
    };
    let run_status = if cancelled {
        RecoveryStatus::Cancelled
    } else {
        status.to_recovery_status()
    };
    RecoveryOutcome::with_status(run_status, Some(result), outcome_diagnostics, statistics)
}

/// Counters reported for one stage run (§19.3 statistics).
fn stage_statistics(charged_bytes: u64, expressions: usize) -> RecoveryStatistics {
    RecoveryStatistics {
        expressions: u32::try_from(expressions).unwrap_or(u32::MAX),
        charged_bytes,
        ..RecoveryStatistics::default()
    }
}

/// Turns one stage finding into a located diagnostic (§17.3).
fn finding_diagnostic(
    input: &MethodSemanticInput,
    ssa: &SsaFunction,
    value: u32,
    finding: &Finding,
) -> RecoveryDiagnostic {
    let base = match finding.level {
        FindingLevel::Info => RecoveryDiagnostic::info(
            RecoveryStage::Expression,
            finding.code,
            finding.message.clone(),
        ),
        FindingLevel::Warning => RecoveryDiagnostic::warning(
            RecoveryStage::Expression,
            finding.code,
            finding.message.clone(),
        ),
        FindingLevel::Error => RecoveryDiagnostic::new(
            RecoveryStage::Expression,
            finding.code,
            finding.message.clone(),
        ),
    };
    let diagnostic = base.with_method(input.method_label.clone());
    // `u32::MAX` is the "not located at a value" sentinel the driver
    // uses for graph-wide findings such as the node cap (§19.3).
    if value == u32::MAX {
        return diagnostic;
    }
    match ssa.value(ValueId(value)) {
        Some(producer) => diagnostic.with_bytecode_offset(producer.source.bytecode_offset),
        None => diagnostic,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AnalysisStatus;
    use crate::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, CpEntry, code_payload};
    use crate::recovery::adapter::adapt_method_analysis;

    /// Bytes of a constant pool index in the two-operand position.
    fn cp2(index: u16) -> [u8; 2] {
        [(index >> 8) as u8, index as u8]
    }

    /// A `Code` attribute with a frame large enough for every fixture
    /// here: the shapes are small, the slack keeps the M2 structural
    /// verdict out of the test's way.
    fn code(body: &[u8]) -> Vec<(String, Vec<u8>)> {
        vec![("Code".to_string(), code_payload(8, 8, body, &[], &[]))]
    }

    /// One frame of a hand-written `StackMapTable`. The two forms are
    /// what the branch shapes here need: an entry point with the locals
    /// of the enclosing method, and a join that also sees a local the
    /// arms introduced.
    #[derive(Clone, Copy)]
    enum DeclaredFrame {
        /// `same_frame`: locals unchanged, empty stack.
        Same(u16),
        /// `append_frame` adding one int local.
        AppendIntLocal(u16),
    }

    /// Adapts a genuinely analyzed method: the fixture bytes go through
    /// M1 parsing, M2 verification and M3 lifting before the stage sees
    /// them, so no test feeds the resolver a hand-made SSA graph. This is
    /// the attribute-level form of [`Self::input_with`].
    fn input_attributes(
        prepare: impl FnOnce(&mut ClassBuilder) -> Vec<(String, Vec<u8>)>,
        descriptor: &str,
    ) -> MethodSemanticInput {
        let mut builder = ClassBuilder::minimal();
        let attributes = prepare(&mut builder);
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
        adapt_method_analysis(&class, &class.methods[0], &analysis)
    }

    fn input_with(
        prepare: impl FnOnce(&mut ClassBuilder) -> Vec<u8>,
        descriptor: &str,
    ) -> MethodSemanticInput {
        input_attributes(|builder| code(&prepare(builder)), descriptor)
    }

    /// A body whose branch targets carry declared frames.
    ///
    /// Major 51 makes the table required, and JRX-M4-002 only trusts type
    /// information a declared frame set provides (`major 50` without a
    /// table is derivation-only, which leaves a merge this stage has to
    /// *prove* unlifted), so the entries are spelled out here.
    fn input_framed(
        body: &[u8],
        frames: &[DeclaredFrame],
        descriptor: &str,
    ) -> MethodSemanticInput {
        input_attributes(
            |builder| {
                builder.major = 51;
                let name = builder.utf8("StackMapTable");
                let payload = stack_map_table(frames);
                vec![(
                    "Code".to_string(),
                    code_payload(8, 8, body, &[], &[(name, payload)]),
                )]
            },
            descriptor,
        )
    }

    /// Encodes a `StackMapTable` (JVMS 4.7.1): the first frame's
    /// `offset_delta` is its target, later offsets accumulate as
    /// `previous + delta + 1`; `same_frame` writes the delta as the tag,
    /// `append_frame` writes 252, a `u2` delta and the new locals.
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

    fn input(body: &[u8], descriptor: &str) -> MethodSemanticInput {
        input_with(|_| body.to_vec(), descriptor)
    }

    /// A body whose branch targets are verified by type inference instead
    /// of a declared table. Major 50 is the one version where that is
    /// honest evidence: the frozen JRX-M4-002 policy makes frames optional
    /// there (`stack map verification when present`), and the legacy gate
    /// of JRX-M4-011 §6 only rejects `major <= 49`, so the method still
    /// reaches this stage as a lifted body.
    fn input_inferred(body: &[u8], descriptor: &str) -> MethodSemanticInput {
        input_with(
            |builder| {
                builder.major = 50;
                body.to_vec()
            },
            descriptor,
        )
    }

    /// Runs the stage with the default policy and default resources.
    fn outcome(input: &MethodSemanticInput) -> RecoveryOutcome<ExpressionRecoveryResult> {
        outcome_with(
            input,
            ExpressionRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        )
    }

    fn outcome_with(
        input: &MethodSemanticInput,
        options: ExpressionRecoveryOptions,
        limits: RecoveryLimits,
        budget_bytes: u64,
        cancellation: CancellationToken,
    ) -> RecoveryOutcome<ExpressionRecoveryResult> {
        let mut types = JavaTypeTable::default();
        let mut budget = RecoveryBudget::new(budget_bytes);
        recover_expressions(ExpressionRecoveryRequest {
            input,
            types: &mut types,
            options,
            limits,
            budget: &mut budget,
            cancellation,
        })
    }

    /// Graph of one body, panicking with the findings when the stage
    /// published nothing to look at.
    fn graph_of(body: &[u8], descriptor: &str) -> ExpressionGraph {
        graph_options(body, descriptor, ExpressionRecoveryOptions::default())
    }

    /// Graph of a body whose branches are verified by type inference.
    fn graph_inferred(body: &[u8], descriptor: &str) -> ExpressionGraph {
        recovered(
            &input_inferred(body, descriptor),
            ExpressionRecoveryOptions::default(),
        )
    }

    fn graph_options(
        body: &[u8],
        descriptor: &str,
        options: ExpressionRecoveryOptions,
    ) -> ExpressionGraph {
        let input = input(body, descriptor);
        recovered(&input, options)
    }

    /// Graph of a body carrying declared frames (see
    /// [`Self::input_framed`] for why a merge needs them).
    fn graph_framed(body: &[u8], frames: &[DeclaredFrame], descriptor: &str) -> ExpressionGraph {
        recovered(
            &input_framed(body, frames, descriptor),
            ExpressionRecoveryOptions::default(),
        )
    }

    /// Constant-pool fixture with declared frames.
    fn graph_from_framed(
        prepare: impl FnOnce(&mut ClassBuilder) -> Vec<u8>,
        frames: &[DeclaredFrame],
        descriptor: &str,
    ) -> ExpressionGraph {
        let input = input_attributes(
            |builder| {
                builder.major = 51;
                let body = prepare(builder);
                let name = builder.utf8("StackMapTable");
                let payload = stack_map_table(frames);
                vec![(
                    "Code".to_string(),
                    code_payload(8, 8, &body, &[], &[(name, payload)]),
                )]
            },
            descriptor,
        );
        recovered(&input, ExpressionRecoveryOptions::default())
    }

    fn recovered(
        input: &MethodSemanticInput,
        options: ExpressionRecoveryOptions,
    ) -> ExpressionGraph {
        let outcome = outcome_with(
            input,
            options,
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        let result = outcome
            .result
            .unwrap_or_else(|| panic!("stage must produce a result: {:?}", outcome.diagnostics));
        result
            .graph
            .unwrap_or_else(|| panic!("graph expected: {:?}", result.diagnostics))
    }

    /// Kind summary for assertion messages.
    fn kinds(graph: &ExpressionGraph) -> Vec<String> {
        graph
            .nodes
            .iter()
            .map(|node| format!("{:?}", node.expression_kind))
            .collect()
    }

    fn binary_nodes(graph: &ExpressionGraph, operator: JavaOperator) -> Vec<&ExpressionNode> {
        graph
            .nodes
            .iter()
            .filter(|node| {
                matches!(
                    &node.expression_kind,
                    JavaExpressionKind::Binary {
                        operator: found
                    } if *found == operator
                )
            })
            .collect()
    }

    fn unary_nodes(graph: &ExpressionGraph, operator: JavaOperator) -> Vec<&ExpressionNode> {
        graph
            .nodes
            .iter()
            .filter(|node| {
                matches!(
                    &node.expression_kind,
                    JavaExpressionKind::Unary {
                        operator: found
                    } if *found == operator
                )
            })
            .collect()
    }

    fn invocations(graph: &ExpressionGraph) -> Vec<&ExpressionNode> {
        graph
            .nodes
            .iter()
            .filter(|node| {
                matches!(
                    node.expression_kind,
                    JavaExpressionKind::MethodInvocation(_)
                        | JavaExpressionKind::ConstructorInvocation(_)
                )
            })
            .collect()
    }

    /// Operand node at one index (§11.1: the index is the source order).
    fn operand<'g>(
        graph: &'g ExpressionGraph,
        node: &ExpressionNode,
        index: usize,
    ) -> &'g ExpressionNode {
        let id = node
            .operands
            .get(index)
            .unwrap_or_else(|| panic!("{} has no operand {index}", node.id.as_str()));
        graph
            .node(id)
            .unwrap_or_else(|| panic!("operand {id:?} is not in the graph"))
    }

    // -- Constant (§20.1) ---------------------------------------------------

    #[test]
    fn materialized_constants_become_literal_nodes() {
        // `bipush 7; ireturn`, `ldc "s"`, `aconst_null`.
        let graph = graph_of(&[0x10, 0x07, 0xAC], "()I");
        let literal = graph
            .nodes
            .iter()
            .find(|node| {
                matches!(
                    node.expression_kind,
                    JavaExpressionKind::Literal(JavaConstantSemantic::Int(7))
                )
            })
            .expect("literal 7 expected");
        assert_eq!(graph.roots, vec![literal.id.clone()]);
        assert!(literal.side_effects.is_pure() && literal.operands.is_empty());

        // `aconst_null; areturn` is a literal too, never a residual.
        let graph = graph_of(&[0x01, 0xB0], "()Ljava/lang/Object;");
        assert!(
            graph.nodes.iter().any(|node| matches!(
                node.expression_kind,
                JavaExpressionKind::Literal(JavaConstantSemantic::Null)
            )),
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
    }

    #[test]
    fn long_and_double_constants_are_literal_nodes() {
        // `lconst_1; lreturn` and `dconst_0; dreturn`.
        let graph = graph_of(&[0x0A, 0xAD], "()J");
        assert!(
            graph.nodes.iter().any(|node| matches!(
                node.expression_kind,
                JavaExpressionKind::Literal(JavaConstantSemantic::Long(1))
            )),
            "{:?}",
            kinds(&graph)
        );
        let graph = graph_of(&[0x0E, 0xAF], "()D");
        assert!(
            graph.nodes.iter().any(|node| matches!(
                node.expression_kind,
                JavaExpressionKind::Literal(JavaConstantSemantic::Double(0.0))
            )),
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
    }

    #[test]
    fn string_constant_pool_entries_become_string_literals() {
        let graph = graph_from(
            |builder| {
                let text = builder.utf8("hello");
                let string = builder.push(CpEntry::String(text));
                vec![0x12, string as u8, 0xB0]
            },
            "()Ljava/lang/String;",
        );
        assert!(
            graph.nodes.iter().any(|node| matches!(
                &node.expression_kind,
                JavaExpressionKind::Literal(JavaConstantSemantic::String(text)) if text == "hello"
            )),
            "{:?}",
            kinds(&graph)
        );
    }

    fn graph_from(
        prepare: impl FnOnce(&mut ClassBuilder) -> Vec<u8>,
        descriptor: &str,
    ) -> ExpressionGraph {
        let input = input_with(prepare, descriptor);
        recovered(&input, ExpressionRecoveryOptions::default())
    }

    // -- Arithmetic (§20.1) -------------------------------------------------

    #[test]
    fn arithmetic_operands_keep_ir_order() {
        // `7 * a`: the left operand is the value pushed first (§11.1).
        let graph = graph_of(&[0x10, 0x07, 0x1A, 0x68, 0xAC], "(I)I");
        let products = binary_nodes(&graph, JavaOperator::Multiply);
        assert_eq!(products.len(), 1, "{:?}", kinds(&graph));
        let product = products[0];
        assert_eq!(product.operands.len(), 2);
        assert_eq!(graph.roots, vec![product.id.clone()], "{:?}", kinds(&graph));
        assert!(matches!(
            operand(&graph, product, 0).expression_kind,
            JavaExpressionKind::Literal(JavaConstantSemantic::Int(7))
        ));
        assert!(matches!(
            operand(&graph, product, 1).expression_kind,
            JavaExpressionKind::VariableReference { .. }
        ));
    }

    #[test]
    fn operator_table_covers_every_arithmetic_and_shift_opcode() {
        let cases: [(u8, JavaOperator); 11] = [
            (0x60, JavaOperator::Add),
            (0x64, JavaOperator::Subtract),
            (0x68, JavaOperator::Multiply),
            (0x6C, JavaOperator::Divide),
            (0x70, JavaOperator::Remainder),
            (0x7E, JavaOperator::BitAnd),
            (0x80, JavaOperator::BitOr),
            (0x82, JavaOperator::BitXor),
            (0x78, JavaOperator::LeftShift),
            (0x7A, JavaOperator::RightShift),
            (0x7C, JavaOperator::UnsignedRightShift),
        ];
        for (opcode, operator) in cases {
            let graph = graph_of(&[0x1A, 0x1B, opcode, 0xAC], "(II)I");
            let nodes = binary_nodes(&graph, operator);
            assert_eq!(nodes.len(), 1, "{operator:?} → {:?}", kinds(&graph));
            assert_eq!(nodes[0].operands.len(), 2, "{operator:?}");
            assert_eq!(graph.residual_nodes(), 0, "{operator:?}");
        }
    }

    #[test]
    fn floating_division_is_a_binary_expression() {
        // Regression: `fdiv` (0x6E) was once missing from the lifting
        // table, which made the recovery publish a residual for `a / b`.
        let graph = graph_of(&[0x22, 0x23, 0x6E, 0xAE], "(FF)F");
        assert_eq!(
            binary_nodes(&graph, JavaOperator::Divide).len(),
            1,
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
    }

    #[test]
    fn unary_negation_is_a_unary_node() {
        let graph = graph_of(&[0x1A, 0x74, 0xAC], "(I)I");
        let negated = unary_nodes(&graph, JavaOperator::UnaryMinus);
        assert_eq!(negated.len(), 1, "{:?}", kinds(&graph));
        assert_eq!(negated[0].operands.len(), 1);
        assert!(negated[0].side_effects.is_pure());
    }

    // -- Comparison (§20.1) -------------------------------------------------

    #[test]
    fn a_typed_comparison_value_is_deferred_not_guessed() {
        // `dcmpg` produces the int the *branch* completes (§8.3): the
        // operands stay, the Java shape is handed over explicitly.
        let graph = graph_of(&[0x26, 0x28, 0x98, 0xAC], "(DD)I");
        let residual = graph
            .nodes
            .iter()
            .filter(|node| node.is_residual())
            .collect::<Vec<_>>();
        assert_eq!(residual.len(), 1, "{:?}", kinds(&graph));
        assert_eq!(residual[0].operands.len(), 2, "both comparisons stay");
        assert_eq!(
            residual[0].status,
            SemanticNodeStatus::Partial,
            "a deferred node is not a failure"
        );
        assert!(!residual[0].uncertainty.is_empty(), "§12: a reason travels");
    }

    #[test]
    fn branch_operands_survive_without_fabricating_an_operator() {
        // `if_icmplt` on its own belongs to control flow (JRX-M4-005):
        // §8.3 only spells `<` for a merge the ternary premises prove,
        // and this body has no merge at all.
        let graph = graph_inferred(&[0x1A, 0x1B, 0xA1, 0x00, 0x03, 0x04, 0xAC], "(II)I");
        assert!(
            binary_nodes(&graph, JavaOperator::LessThan).is_empty(),
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
    }

    #[test]
    fn instanceof_keeps_the_tested_type_from_the_constant_pool() {
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                vec![0x2A, 0xC1, cp2(cls)[0], cp2(cls)[1], 0xAC]
            },
            "(Ljava/lang/Object;)Z",
        );
        let tested = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::InstanceOf { .. }))
            .unwrap_or_else(|| panic!("instanceof expected: {:?}", kinds(&graph)));
        assert_eq!(tested.operands.len(), 1);
        assert_eq!(tested.status, SemanticNodeStatus::Complete);
    }

    // -- Logical (§20.1) ----------------------------------------------------

    #[test]
    fn short_circuit_conditions_are_left_to_control_flow() {
        // `return a && b;` compiles to two returns: nothing merges here,
        // and the stage must not turn the bit-level `iand` into `&&`.
        let graph = graph_inferred(&[0x1A, 0x99, 0x00, 0x05, 0x1B, 0xAC, 0x03, 0xAC], "(ZZ)Z");
        assert!(
            binary_nodes(&graph, JavaOperator::LogicalAnd).is_empty(),
            "{:?}",
            kinds(&graph)
        );
        assert!(
            binary_nodes(&graph, JavaOperator::BitAnd).is_empty(),
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
    }

    // -- Field (§20.1) ------------------------------------------------------

    #[test]
    fn static_field_access_names_the_field_and_stays_impure() {
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Test");
                let nat = builder.name_and_type("f", "I");
                let field = builder.push(CpEntry::Fieldref(cls, nat));
                let [hi, lo] = cp2(field);
                vec![0xB2, hi, lo, 0xAC]
            },
            "()I",
        );
        let read = graph
            .nodes
            .iter()
            .find(|node| matches!(&node.expression_kind, JavaExpressionKind::FieldAccess { name, .. } if name == "f"))
            .unwrap_or_else(|| panic!("field read expected: {:?}", kinds(&graph)));
        assert!(read.operands.is_empty(), "a static read has no receiver");
        // §7.5 row 4: a field read is never duplicated across use sites.
        assert!(!read.side_effects.is_pure());
        assert_eq!(read.inlining, InliningDecision::Inline, "used once");
    }

    #[test]
    fn instance_field_access_keeps_the_receiver() {
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("f", "I");
                let field = builder.push(CpEntry::Fieldref(cls, nat));
                let [hi, lo] = cp2(field);
                vec![0x2A, 0xB4, hi, lo, 0xAC]
            },
            "(LFoo;)I",
        );
        let read = graph
            .nodes
            .iter()
            .find(|node| matches!(&node.expression_kind, JavaExpressionKind::FieldAccess { name, target, .. } if name == "f" && target.is_some()))
            .unwrap_or_else(|| panic!("receiver-qualified read expected: {:?}", kinds(&graph)));
        assert_eq!(read.operands.len(), 1);
    }

    #[test]
    fn field_write_is_an_assignment_on_the_field() {
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Test");
                let nat = builder.name_and_type("f", "I");
                let field = builder.push(CpEntry::Fieldref(cls, nat));
                let [hi, lo] = cp2(field);
                vec![0x1A, 0xB3, hi, lo, 0x1A, 0xAC]
            },
            "(I)I",
        );
        let written = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Assignment))
            .unwrap_or_else(|| panic!("assignment expected: {:?}", kinds(&graph)));
        assert_eq!(written.operands.len(), 2);
        assert!(matches!(
            operand(&graph, written, 0).expression_kind,
            JavaExpressionKind::FieldAccess { .. }
        ));
        assert!(
            written
                .side_effects
                .effects
                .contains(&SideEffectKind::FieldWrite)
        );
    }

    // -- Array (§20.1) ------------------------------------------------------

    #[test]
    fn array_read_keeps_array_then_index() {
        let graph = graph_of(&[0x2A, 0x1B, 0x2E, 0xAC], "([II)I");
        let read = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::ArrayAccess))
            .unwrap_or_else(|| panic!("array read expected: {:?}", kinds(&graph)));
        assert_eq!(read.operands.len(), 2);
        assert!(matches!(
            operand(&graph, read, 0).expression_kind,
            JavaExpressionKind::VariableReference { .. }
        ));
        assert!(!read.side_effects.is_pure(), "§7.5 row 5");
    }

    #[test]
    fn array_length_is_an_expression_not_a_statement() {
        // Regression: `arraylength` (0xBE) was once unmapped in lifting.
        let graph = graph_of(&[0x2A, 0xBE, 0xAC], "([I)I");
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
        assert_eq!(graph.roots.len(), 1, "{:?}", kinds(&graph));
    }

    #[test]
    fn array_creation_keeps_its_dimension() {
        let graph = graph_of(&[0x10, 0x04, 0xBC, 0x0A, 0xB0], "()[I");
        let created = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::NewArray { .. }))
            .unwrap_or_else(|| panic!("array creation expected: {:?}", kinds(&graph)));
        assert_eq!(created.operands.len(), 1);
        assert!(!created.side_effects.is_pure(), "new is impure");
    }

    // -- Invocation (§20.1) -------------------------------------------------

    #[test]
    fn static_call_keeps_descriptor_argument_order() {
        // `Foo.bar(a, b)`: the descriptor order is the push order (§11.1).
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("bar", "(II)I");
                let method = builder.methodref(cls, nat);
                let [hi, lo] = cp2(method);
                vec![0x1A, 0x1B, 0xB8, hi, lo, 0xAC]
            },
            "(II)I",
        );
        let calls = invocations(&graph);
        assert_eq!(calls.len(), 1, "{:?}", kinds(&graph));
        let call = calls[0];
        let JavaExpressionKind::MethodInvocation(semantics) = &call.expression_kind else {
            panic!("a call expected: {:?}", call.expression_kind);
        };
        assert_eq!(semantics.method.name, "bar");
        assert_eq!(semantics.invocation_kind, InvocationKind::Static);
        assert_eq!(semantics.surface, InvocationSurface::Call);
        assert!(
            semantics.receiver.is_none(),
            "a static call has no receiver"
        );
        assert_eq!(semantics.arguments.len(), 2);
        assert_eq!(
            call.operands, semantics.arguments,
            "push order is source order"
        );
        assert_eq!(graph.roots, vec![call.id.clone()], "{:?}", kinds(&graph));
    }

    #[test]
    fn instance_call_keeps_the_receiver_before_the_arguments() {
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("bar", "(I)I");
                let method = builder.methodref(cls, nat);
                let [hi, lo] = cp2(method);
                vec![0x2A, 0x1B, 0xB6, hi, lo, 0xAC]
            },
            "(LFoo;I)I",
        );
        let calls = invocations(&graph);
        assert_eq!(calls.len(), 1, "{:?}", kinds(&graph));
        let JavaExpressionKind::MethodInvocation(semantics) = &calls[0].expression_kind else {
            panic!("a call expected: {:?}", calls[0].expression_kind);
        };
        assert_eq!(semantics.invocation_kind, InvocationKind::Virtual);
        let receiver = semantics.receiver.clone().expect("receiver expected");
        assert_eq!(calls[0].operands.first(), Some(&receiver));
        assert_eq!(semantics.arguments.len(), 1);
    }

    #[test]
    fn a_repeated_side_effectful_value_is_never_inlined() {
        // `Foo f = Foo.get(); f.bar(); f.baz();`: one value feeds two
        // statements, and §7.5 forbids duplicating an effectful
        // expression into both call sites.
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                let get = builder.name_and_type("get", "()LFoo;");
                let get_ref = builder.methodref(cls, get);
                let bar = builder.name_and_type("bar", "()V");
                let bar_ref = builder.methodref(cls, bar);
                let baz = builder.name_and_type("baz", "()V");
                let baz_ref = builder.methodref(cls, baz);
                let [gh, gl] = cp2(get_ref);
                let [bh, bl] = cp2(bar_ref);
                let [zh, zl] = cp2(baz_ref);
                vec![
                    0xB8, gh, gl, 0x4C, 0x2B, 0xB6, bh, bl, 0x2B, 0xB6, zh, zl, 0xB1,
                ]
            },
            "()V",
        );
        let shared = graph
            .nodes
            .iter()
            .filter(|node| node.use_count >= 2 && !node.side_effects.is_pure())
            .collect::<Vec<_>>();
        assert!(
            !shared.is_empty(),
            "a value shared by both statements expected: {:?}",
            kinds(&graph)
        );
        assert!(
            shared.iter().all(|node| matches!(
                node.expression_kind,
                JavaExpressionKind::MethodInvocation(_)
            )),
            "the shared value is the call, not a store: {:?}",
            kinds(&graph)
        );
        assert!(
            shared
                .iter()
                .all(|node| node.inlining == InliningDecision::Prohibited),
            "§7.5: an effectful value used twice is never copied"
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
    }

    #[test]
    fn two_calls_never_share_one_expression() {
        // `Foo.bar() + Foo.bar()` is two calls, not one call twice: the
        // stage must not merge the two invocations into one node (§11.4).
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("bar", "()I");
                let method = builder.methodref(cls, nat);
                let [hi, lo] = cp2(method);
                vec![0xB8, hi, lo, 0xB8, hi, lo, 0x60, 0xAC]
            },
            "()I",
        );
        let calls = invocations(&graph);
        assert_eq!(calls.len(), 2, "{:?}", kinds(&graph));
        assert_ne!(calls[0].id, calls[1].id, "distinct values, distinct nodes");
        let sums = binary_nodes(&graph, JavaOperator::Add);
        assert_eq!(sums.len(), 1, "{:?}", kinds(&graph));
        assert_eq!(
            sums[0].operands,
            vec![calls[0].id.clone(), calls[1].id.clone()],
            "{:?}",
            kinds(&graph)
        );
    }

    // -- Construction (§20.1) -----------------------------------------------

    #[test]
    fn new_and_init_fold_into_one_object_creation() {
        // `new Foo()` is `new` plus its `<init>` (JRX-M4-003 §8.8).
        let graph = graph_from(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("<init>", "()V");
                let init = builder.methodref(cls, nat);
                let [ch, cl] = cp2(cls);
                let [ih, il] = cp2(init);
                vec![0xBB, ch, cl, 0x59, 0xB7, ih, il, 0xB0]
            },
            "()Ljava/lang/Object;",
        );
        let created = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::NewObject { .. }))
            .unwrap_or_else(|| panic!("object creation expected: {:?}", kinds(&graph)));
        assert!(
            created.operands.is_empty(),
            "a no-argument creation has no operand expression"
        );
        assert_eq!(graph.roots, vec![created.id.clone()], "{:?}", kinds(&graph));
        assert!(
            invocations(&graph).is_empty(),
            "the folded <init> is not a separate call: {:?}",
            kinds(&graph)
        );
    }

    // -- Conversion (§20.1) -------------------------------------------------

    #[test]
    fn narrowing_conversion_becomes_an_explicit_cast() {
        let graph = graph_of(&[0x1E, 0x88, 0xAC], "(J)I");
        let cast = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Cast { .. }))
            .unwrap_or_else(|| panic!("cast expected: {:?}", kinds(&graph)));
        assert!(
            matches!(
                cast.expression_kind,
                JavaExpressionKind::Cast { explicit: true, .. }
            ),
            "narrowing is written"
        );
        assert_eq!(cast.status, SemanticNodeStatus::Complete);
    }

    #[test]
    fn widening_conversion_is_not_written_at_all() {
        // `(long) i` is `i` in Java: the operand explains the result (§9.4).
        let graph = graph_of(&[0x1A, 0x85, 0xAD], "(I)J");
        assert!(
            graph
                .nodes
                .iter()
                .all(|node| !matches!(node.expression_kind, JavaExpressionKind::Cast { .. })),
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.nodes.len(), 1, "{:?}", kinds(&graph));
    }

    #[test]
    fn widening_the_operands_owe_is_written() {
        // `(double) i / l`: nothing brings `double` to the division, so
        // dropping the conversions would print an `int` division that
        // assigns zero (§9.4 read with JLS 15.17.1).
        let graph = graph_of(&[0x1A, 0x87, 0x1F, 0x8A, 0x6F, 0xAF], "(IJ)D");
        let casts: Vec<&ExpressionNode> = graph
            .nodes
            .iter()
            .filter(|node| matches!(node.expression_kind, JavaExpressionKind::Cast { .. }))
            .collect();
        assert_eq!(
            casts.len(),
            2,
            "both operands need their cast: {:?}",
            kinds(&graph)
        );
        assert!(
            casts.iter().all(|node| matches!(
                node.expression_kind,
                JavaExpressionKind::Cast { explicit: true, .. }
            )),
            "a cast Java has to write is explicit: {:?}",
            kinds(&graph)
        );
    }

    #[test]
    fn widening_a_promoted_operand_stays_unwritten() {
        // `(long) i + l` is `i + l`: the sibling already supplies `long`, so
        // binary numeric promotion performs the widening for us (§9.4 row 2).
        let graph = graph_of(&[0x1A, 0x85, 0x1F, 0x61, 0xAD], "(IJ)J");
        assert!(
            graph
                .nodes
                .iter()
                .all(|node| !matches!(node.expression_kind, JavaExpressionKind::Cast { .. })),
            "{:?}",
            kinds(&graph)
        );
    }

    #[test]
    fn widening_the_shifted_value_carries_is_written() {
        // `(long) i << 3` (lshl, 0x79): the shift distance is an `int` however
        // the source spelled it, so only the left operand can bring `long`
        // (JLS 15.19). Printing `i << 3` shifts in `int` and overflows.
        let graph = graph_of(&[0x1A, 0x85, 0x08, 0x79, 0xAD], "(I)J");
        let cast = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Cast { .. }))
            .unwrap_or_else(|| panic!("the shifted value keeps its cast: {:?}", kinds(&graph)));
        assert!(
            matches!(
                cast.expression_kind,
                JavaExpressionKind::Cast { explicit: true, .. }
            ),
            "{:?}",
            kinds(&graph)
        );
    }

    #[test]
    fn implicit_narrowing_stays_approximate() {
        // `i2b` is only implicit in an assignment context, which this
        // stage cannot see, so it is kept and marked (§9.3, §16.2 rule 3).
        let graph = graph_of(&[0x1A, 0x91, 0xAC], "(I)I");
        let cast = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Cast { .. }))
            .unwrap_or_else(|| panic!("implicit cast expected: {:?}", kinds(&graph)));
        assert_eq!(cast.status, SemanticNodeStatus::Approximate);
        assert!(!cast.uncertainty.is_empty(), "§12: the reason travels");
    }

    #[test]
    fn boxing_is_not_assumed_to_be_written() {
        // `Integer.valueOf(i)` proves a boxed value, not a source-level
        // box operation (§9.5: "not because valueOf appears").
        let input = input_with(
            |builder| {
                let cls = builder.class("java/lang/Integer");
                let nat = builder.name_and_type("valueOf", "(I)Ljava/lang/Integer;");
                let method = builder.methodref(cls, nat);
                let [hi, lo] = cp2(method);
                vec![0x1A, 0xB8, hi, lo, 0xB0]
            },
            "(I)Ljava/lang/Integer;",
        );
        let outcome = outcome(&input);
        let result = outcome.result.expect("a box is still a recovered body");
        let graph = result.graph.as_ref().expect("graph expected");
        assert!(
            invocations(graph).is_empty(),
            "the box call is folded away: {:?}",
            kinds(graph)
        );
        assert_eq!(graph.nodes.len(), 1, "{:?}", kinds(graph));
        assert_ne!(
            result.status,
            ExpressionRecoveryStatus::Complete,
            "an inferred box is never laundered into Complete (§16.2)"
        );
    }

    // -- Conditional (§20.1) ------------------------------------------------

    #[test]
    fn a_pure_merge_becomes_a_conditional_expression() {
        // `int r = a != 0 ? 1 : 2;`: javac tests the guard with `ifne`,
        // puts the `true` arm at the branch target and lets the `false`
        // arm fall through, so the merge is a phi over two effect-free
        // values — exactly the case §12.2 allows this stage to spell.
        let graph = graph_framed(
            &[
                0x1A, 0x9A, 0x00, 0x08, 0x05, 0x3D, 0xA7, 0x00, 0x05, 0x04, 0x3D, 0x1C, 0xAC,
            ],
            &[DeclaredFrame::Same(9), DeclaredFrame::AppendIntLocal(11)],
            "(II)I",
        );
        let conditional = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Conditional))
            .unwrap_or_else(|| panic!("ternary expected: {:?}", kinds(&graph)));
        assert_eq!(conditional.operands.len(), 3, "guard, then, else");
        assert_eq!(conditional.status, SemanticNodeStatus::Complete);
        assert!(
            graph.deferred_conditionals.is_empty(),
            "§12.2 premises hold"
        );
        // §8.3: `a` is an `int`, so the guard is the relation the branch
        // carries (`!= 0`), never the bare value.
        let guard = graph
            .nodes
            .iter()
            .find(|node| node.id == conditional.operands[0])
            .expect("guard node");
        assert_eq!(
            guard.expression_kind,
            JavaExpressionKind::Binary {
                operator: JavaOperator::NotEqual
            },
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(guard.operands.len(), 2, "the tested value and a zero");
    }

    #[test]
    fn a_boolean_guard_keeps_the_value_it_was_written_as() {
        // `int r = flag ? 1 : 2;`: the tested value is a `boolean`
        // parameter, so `ifne` *is* truth and §8.3 forbids inventing
        // `flag != 0` — the guard node is the very expression that
        // produced `flag` (§6.3).
        let graph = graph_framed(
            &[
                0x1A, 0x9A, 0x00, 0x08, 0x05, 0x3C, 0xA7, 0x00, 0x05, 0x04, 0x3C, 0x1B, 0xAC,
            ],
            &[DeclaredFrame::Same(9), DeclaredFrame::AppendIntLocal(11)],
            "(Z)I",
        );
        let conditional = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Conditional))
            .unwrap_or_else(|| panic!("ternary expected: {:?}", kinds(&graph)));
        let guard = graph
            .nodes
            .iter()
            .find(|node| node.id == conditional.operands[0])
            .expect("guard node");
        assert!(
            matches!(
                guard.expression_kind,
                JavaExpressionKind::VariableReference { .. }
            ),
            "the guard must stay the boolean itself: {:?}",
            kinds(&graph)
        );
    }

    #[test]
    fn a_three_way_comparison_folds_into_the_tested_relation() {
        // `long a; int r = a != 1L ? 1 : 2;` compiles to `lcmp` + `ifne`:
        // the guard value is a comparison whose own operands carry the
        // source's relation, and §8.3 asks for that relation back. A long
        // has no NaN, so the reading the branch itself tests is the one
        // spelled, which is how every other guard here reads a branch.
        let graph = graph_framed(
            &[
                0x1E, 0x0A, 0x94, 0x9A, 0x00, 0x08, 0x04, 0x3D, 0xA7, 0x00, 0x05, 0x05, 0x3D, 0x1C,
                0xAC,
            ],
            &[DeclaredFrame::Same(11), DeclaredFrame::AppendIntLocal(13)],
            "(J)I",
        );
        let conditional = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Conditional))
            .unwrap_or_else(|| panic!("the merge folds: {:?}", kinds(&graph)));
        assert!(
            graph.deferred_conditionals.is_empty(),
            "{:?}",
            graph.deferred_conditionals
        );
        let guard = graph
            .nodes
            .iter()
            .find(|node| node.id == conditional.operands[0])
            .expect("guard node");
        assert_eq!(
            guard.expression_kind,
            JavaExpressionKind::Binary {
                operator: JavaOperator::NotEqual
            },
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(guard.operands.len(), 2, "both sides of lcmp");
    }

    #[test]
    fn a_two_operand_branch_guard_reads_both_sides_of_the_relation() {
        // `int r = a < b ? 1 : 2;`: `if_icmplt` pops two values and tests
        // the first against the second, so the opcode carries both the
        // operator and its operands — and §8.3 spells the guard from them
        // rather than inventing a comparison against an implicit zero.
        let graph = graph_framed(
            &[
                0x1A, 0x1B, 0xA1, 0x00, 0x08, 0x05, 0x3D, 0xA7, 0x00, 0x05, 0x04, 0x3D, 0x1C, 0xAC,
            ],
            &[DeclaredFrame::Same(10), DeclaredFrame::AppendIntLocal(12)],
            "(II)I",
        );
        let conditional = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Conditional))
            .unwrap_or_else(|| panic!("ternary expected: {:?}", kinds(&graph)));
        assert!(
            graph.deferred_conditionals.is_empty(),
            "§12.2 premises hold"
        );
        let guard = graph
            .nodes
            .iter()
            .find(|node| node.id == conditional.operands[0])
            .expect("guard node");
        assert_eq!(
            guard.expression_kind,
            JavaExpressionKind::Binary {
                operator: JavaOperator::LessThan
            },
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(guard.operands.len(), 2, "both sides of the relation");
        for operand in &guard.operands {
            let node = graph
                .nodes
                .iter()
                .find(|candidate| candidate.id == *operand)
                .expect("guard operand");
            assert!(
                matches!(
                    node.expression_kind,
                    JavaExpressionKind::VariableReference { .. }
                ),
                "the pair form has no zero literal: {:?}",
                node.expression_kind
            );
        }
    }

    #[test]
    fn a_null_test_spells_the_reference_against_the_null_it_compares_to() {
        // `int r = a == null ? 1 : 2;`: `ifnull` pops the reference and
        // compares it against a null the IR never carries, so §8.3 has to
        // add the `null` operand back — `a ? 1 : 2` would not compile.
        let graph = graph_framed(
            &[
                0x2A, 0xC6, 0x00, 0x08, 0x05, 0x3C, 0xA7, 0x00, 0x05, 0x04, 0x3C, 0x1B, 0xAC,
            ],
            &[DeclaredFrame::Same(9), DeclaredFrame::AppendIntLocal(11)],
            "(Ljava/lang/Object;)I",
        );
        let conditional = graph
            .nodes
            .iter()
            .find(|node| matches!(node.expression_kind, JavaExpressionKind::Conditional))
            .unwrap_or_else(|| panic!("ternary expected: {:?}", kinds(&graph)));
        assert!(
            graph.deferred_conditionals.is_empty(),
            "§12.2 premises hold"
        );
        let guard = graph
            .nodes
            .iter()
            .find(|node| node.id == conditional.operands[0])
            .expect("guard node");
        assert_eq!(
            guard.expression_kind,
            JavaExpressionKind::Binary {
                operator: JavaOperator::Equal
            },
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(guard.operands.len(), 2, "the reference and the null");
        let literal = graph
            .nodes
            .iter()
            .find(|node| node.id == guard.operands[1])
            .expect("null literal");
        assert_eq!(
            literal.expression_kind,
            JavaExpressionKind::Literal(JavaConstantSemantic::Null),
            "the branch's implicit null becomes the literal Java wrote"
        );
    }

    #[test]
    fn an_impure_merge_is_left_to_control_flow() {
        // One arm is a call: folding it into `cond ? f() : 7` would move
        // the call across a branch, so it is deferred with its reason (§12.3).
        let graph = graph_from_framed(
            |builder| {
                let cls = builder.class("Foo");
                let nat = builder.name_and_type("bar", "()I");
                let method = builder.methodref(cls, nat);
                let [hi, lo] = cp2(method);
                vec![
                    0x1A, 0x9A, 0x00, 0x0A, 0xB8, hi, lo, 0x3D, 0xA7, 0x00, 0x06, 0x10, 0x07, 0x3D,
                    0x1C, 0xAC,
                ]
            },
            &[DeclaredFrame::Same(11), DeclaredFrame::AppendIntLocal(14)],
            "(II)I",
        );
        assert!(
            graph
                .nodes
                .iter()
                .all(|node| !matches!(node.expression_kind, JavaExpressionKind::Conditional)),
            "{:?}",
            kinds(&graph)
        );
        assert_eq!(graph.deferred_conditionals.len(), 1, "the merge travels");
        assert!(
            graph
                .deferred_conditionals
                .iter()
                .any(|deferred| deferred.reason.contains("side effects")),
            "{:?}",
            graph.deferred_conditionals
        );
    }

    // -- String (§20.1) -----------------------------------------------------

    #[test]
    fn string_builder_chain_becomes_one_concatenation() {
        // `"x" + i` as javac 8 writes it: `new`/`<init>`/two `append`
        // calls/`toString` is one expression, not six statements (§13.1).
        let graph = graph_from(
            |builder| {
                let sb = builder.class("java/lang/StringBuilder");
                let init_nat = builder.name_and_type("<init>", "()V");
                let init = builder.methodref(sb, init_nat);
                let append_text_nat = builder
                    .name_and_type("append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;");
                let append_text = builder.methodref(sb, append_text_nat);
                let append_int_nat =
                    builder.name_and_type("append", "(I)Ljava/lang/StringBuilder;");
                let append_int = builder.methodref(sb, append_int_nat);
                let to_string_nat = builder.name_and_type("toString", "()Ljava/lang/String;");
                let to_string = builder.methodref(sb, to_string_nat);
                let text = builder.utf8("x");
                let literal = builder.push(CpEntry::String(text));
                let [sbh, sbl] = cp2(sb);
                let [ih, il] = cp2(init);
                let [th, tl] = cp2(append_text);
                let [xh, xl] = cp2(append_int);
                let [sh, sl] = cp2(to_string);
                vec![
                    0xBB,
                    sbh,
                    sbl,
                    0x59,
                    0xB7,
                    ih,
                    il,
                    0x12,
                    literal as u8,
                    0xB6,
                    th,
                    tl,
                    0x1A,
                    0xB6,
                    xh,
                    xl,
                    0xB6,
                    sh,
                    sl,
                    0xB0,
                ]
            },
            "(I)Ljava/lang/String;",
        );
        assert!(
            invocations(&graph).is_empty(),
            "the builder chain is folded: {:?}",
            kinds(&graph)
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
        let adds = binary_nodes(&graph, JavaOperator::Add);
        assert!(
            !adds.is_empty(),
            "a `+` chain expected: {:?}",
            kinds(&graph)
        );
        assert_eq!(graph.roots.len(), 1, "{:?}", kinds(&graph));
    }

    #[test]
    fn indy_makeconcat_recipe_becomes_concatenation_parts() {
        // Java 9+ spells `"x" + i` as one `invokedynamic` on
        // `makeConcatWithConstants` with the recipe `"x\u0001"`. The
        // bootstrap is read statically and never executed (§13.2, §14.6).
        let graph = graph_from(
            |builder| {
                let factory = builder.class("java/lang/invoke/StringConcatFactory");
                let bootstrap_nat = builder.name_and_type(
                    "makeConcatWithConstants",
                    "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;\
                     Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;",
                );
                let bootstrap = builder.methodref(factory, bootstrap_nat);
                let handle = builder.push(CpEntry::MethodHandle(6, bootstrap));
                let recipe_text = builder.utf8("x\u{0001}");
                let recipe = builder.push(CpEntry::String(recipe_text));
                builder.attribute(
                    "BootstrapMethods",
                    bootstrap_payload(&[(handle, &[recipe])]),
                );
                let site_nat = builder.name_and_type("makeConcat", "(I)Ljava/lang/String;");
                let site = builder.push(CpEntry::InvokeDynamic(0, site_nat));
                let [sh, sl] = cp2(site);
                vec![0x1A, 0xBA, sh, sl, 0x00, 0x00, 0xB0]
            },
            "(I)Ljava/lang/String;",
        );
        assert_eq!(graph.residual_nodes(), 0, "{:?}", kinds(&graph));
        assert!(
            !binary_nodes(&graph, JavaOperator::Add).is_empty(),
            "the recipe becomes a `+` chain: {:?}",
            kinds(&graph)
        );
    }

    /// `BootstrapMethods` payload: one entry per bootstrap method.
    fn bootstrap_payload(entries: &[(u16, &[u16])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(entries.len() as u16).to_be_bytes());
        for (reference, arguments) in entries {
            out.extend_from_slice(&reference.to_be_bytes());
            out.extend_from_slice(&(arguments.len() as u16).to_be_bytes());
            for argument in arguments.iter() {
                out.extend_from_slice(&argument.to_be_bytes());
            }
        }
        out
    }

    // -- Lambda and method references (§20.1, P2 capability) ---------------

    /// One `LambdaMetafactory` call site spelled the way javac writes it:
    /// the SAM method type first, then the implementation handle, then the
    /// instantiated type (evidence: `Lambdas.class` constants #51, #52 and
    /// #54, and the `applyAsInt` site of `byLength()`). `body` is the
    /// implementation handle as `(owner, name, descriptor, kind)`.
    fn metafactory_site(
        builder: &mut ClassBuilder,
        site_name: &str,
        site_descriptor: &str,
        sam_descriptor: &str,
        body: (&str, &str, &str, u8),
    ) -> Vec<u8> {
        let (body_owner, body_name, body_descriptor, handle_kind) = body;
        let factory = builder.class("java/lang/invoke/LambdaMetafactory");
        let bootstrap_nat = builder.name_and_type(
            "metafactory",
            "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;\
             Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodType;\
             Ljava/lang/invoke/MethodHandle;Ljava/lang/invoke/MethodType;)\
             Ljava/lang/invoke/CallSite;",
        );
        let bootstrap_ref = builder.methodref(factory, bootstrap_nat);
        let bootstrap = builder.push(CpEntry::MethodHandle(6, bootstrap_ref));
        let sam_text = builder.utf8(sam_descriptor);
        let sam_type = builder.push(CpEntry::MethodType(sam_text));
        let body_class = builder.class(body_owner);
        let body_nat = builder.name_and_type(body_name, body_descriptor);
        let body_ref = builder.methodref(body_class, body_nat);
        let implementation = builder.push(CpEntry::MethodHandle(handle_kind, body_ref));
        let instantiated_text = builder.utf8(body_descriptor);
        let instantiated = builder.push(CpEntry::MethodType(instantiated_text));
        builder.attribute(
            "BootstrapMethods",
            bootstrap_payload(&[(bootstrap, &[sam_type, implementation, instantiated])]),
        );
        dynamic_call_code(builder, site_name, site_descriptor)
    }

    /// `invokedynamic` on the call site, then the returned object is
    /// handed back: one dynamic value and nothing else in the body. The
    /// instruction is five bytes wide, the two trailing zeros being the
    /// `attributes` JVMS 6.5 requires an invokedynamic to carry.
    fn dynamic_call_code(
        builder: &mut ClassBuilder,
        site_name: &str,
        site_descriptor: &str,
    ) -> Vec<u8> {
        let site_nat = builder.name_and_type(site_name, site_descriptor);
        let site = builder.push(CpEntry::InvokeDynamic(0, site_nat));
        let [sh, sl] = cp2(site);
        vec![0xBA, sh, sl, 0x00, 0x00, 0xB0]
    }

    /// The stage's reading of one dynamic body, with the outcome kept so
    /// the published status and findings can be asserted too.
    fn dynamic_outcome(
        prepare: impl FnOnce(&mut ClassBuilder) -> Vec<u8>,
        descriptor: &str,
        options: ExpressionRecoveryOptions,
    ) -> (ExpressionRecoveryResult, Vec<String>) {
        let input = input_with(prepare, descriptor);
        let outcome = outcome_with(
            &input,
            options,
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        let codes = outcome
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.clone())
            .collect();
        let result = outcome
            .result
            .unwrap_or_else(|| panic!("stage must publish a result: {codes:?}"));
        (result, codes)
    }

    #[test]
    fn a_recognized_lambda_site_stays_an_explicit_dynamic_invocation() {
        // `Runnable task() { return () -> { ... }; }`: the bootstrap is
        // recognized as LambdaMetafactory, the implementation handle names
        // a synthetic `lambda$*` method, so the site is published with that
        // name so the AST layer can graft the recovered body inline (§14.5).
        let (result, codes) = dynamic_outcome(
            |builder| {
                metafactory_site(
                    builder,
                    "run",
                    "()Ljava/lang/Runnable;",
                    "()V",
                    ("Lambdas", "lambda$task$0", "()V", 6),
                )
            },
            "()Ljava/lang/Runnable;",
            ExpressionRecoveryOptions::default(),
        );
        assert_eq!(result.status, ExpressionRecoveryStatus::Approximate);
        let graph = result.graph.as_ref().expect("graph expected");
        let calls = invocations(graph);
        assert_eq!(calls.len(), 1, "{:?}", kinds(graph));
        let JavaExpressionKind::MethodInvocation(semantics) = &calls[0].expression_kind else {
            panic!("a call expected: {:?}", calls[0].expression_kind);
        };
        assert_eq!(semantics.invocation_kind, InvocationKind::Dynamic);
        assert_eq!(semantics.surface, InvocationSurface::Dynamic);
        assert_eq!(semantics.method.name, "lambda$task$0");
        assert_eq!(calls[0].status, SemanticNodeStatus::Approximate);
        assert!(
            codes.iter().any(|code| code == codes::RCV_EXPR_008),
            "the P2 boundary is reported: {codes:?}"
        );
    }

    #[test]
    fn a_method_reference_is_published_when_the_stage_allows_it() {
        // `Comparator.comparingInt(String::length)`: the implementation
        // handle names a real method, so the site is published as the
        // reference §14.3 lists instead of as an opaque dynamic call.
        let options = ExpressionRecoveryOptions {
            allow_lambda_recovery: true,
            ..ExpressionRecoveryOptions::default()
        };
        let (result, codes) = dynamic_outcome(
            |builder| {
                metafactory_site(
                    builder,
                    "applyAsInt",
                    "()Ljava/util/function/ToIntFunction;",
                    "(Ljava/lang/Object;)I",
                    ("java/lang/String", "length", "()I", 5),
                )
            },
            "()Ljava/util/function/ToIntFunction;",
            options,
        );
        assert_eq!(result.status, ExpressionRecoveryStatus::Approximate);
        let graph = result.graph.as_ref().expect("graph expected");
        let reference = graph
            .nodes
            .iter()
            .find(|node| {
                matches!(
                    node.expression_kind,
                    JavaExpressionKind::MethodReference { .. }
                )
            })
            .unwrap_or_else(|| panic!("reference expected: {:?}", kinds(graph)));
        let JavaExpressionKind::MethodReference { method } = &reference.expression_kind else {
            unreachable!()
        };
        assert_eq!(method.name, "length");
        assert_eq!(method.descriptor, "()I");
        assert_eq!(reference.status, SemanticNodeStatus::Approximate);
        assert!(
            invocations(graph).is_empty(),
            "the site is no longer an opaque call: {:?}",
            kinds(graph)
        );
        assert!(
            codes.iter().any(|code| code == codes::RCV_EXPR_008),
            "the reference is still flagged as inferred: {codes:?}"
        );
    }

    #[test]
    fn a_synthetic_body_is_never_published_as_a_method_reference() {
        // Even with lambda recovery enabled, `Owner::lambda$task$0` names
        // a member no Java file ever declared: the handle is a lambda
        // body, so the site keeps its dynamic form instead (§14.5 row 1).
        let options = ExpressionRecoveryOptions {
            allow_lambda_recovery: true,
            ..ExpressionRecoveryOptions::default()
        };
        let (result, _) = dynamic_outcome(
            |builder| {
                metafactory_site(
                    builder,
                    "run",
                    "()Ljava/lang/Runnable;",
                    "()V",
                    ("Lambdas", "lambda$task$0", "()V", 6),
                )
            },
            "()Ljava/lang/Runnable;",
            options,
        );
        let graph = result.graph.as_ref().expect("graph expected");
        assert!(
            !kinds(graph)
                .iter()
                .any(|kind| kind.starts_with("MethodReference")),
            "{:?}",
            kinds(graph)
        );
        assert_eq!(invocations(graph).len(), 1, "{:?}", kinds(graph));
    }

    #[test]
    fn an_unrecognized_bootstrap_keeps_the_call_dynamic_and_partial() {
        // A bootstrap this recovery does not know is described, never
        // executed, and the method stays Partial (§14.5 rows 5 and 7).
        let (result, codes) = dynamic_outcome(
            |builder| {
                let factory = builder.class("com/example/CustomBootstrap");
                let bootstrap_nat = builder.name_and_type(
                    "create",
                    "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;\
                     Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;",
                );
                let bootstrap_ref = builder.methodref(factory, bootstrap_nat);
                let bootstrap = builder.push(CpEntry::MethodHandle(6, bootstrap_ref));
                builder.attribute("BootstrapMethods", bootstrap_payload(&[(bootstrap, &[])]));
                dynamic_call_code(builder, "build", "()Ljava/lang/Runnable;")
            },
            "()Ljava/lang/Runnable;",
            ExpressionRecoveryOptions::default(),
        );
        assert_eq!(result.status, ExpressionRecoveryStatus::Partial);
        let graph = result.graph.as_ref().expect("graph expected");
        assert_eq!(invocations(graph).len(), 1, "{:?}", kinds(graph));
        assert!(
            codes.iter().any(|code| code == codes::RCV_EXPR_009),
            "the unknown bootstrap is reported: {codes:?}"
        );
    }

    #[test]
    fn a_call_site_without_bootstrap_metadata_is_missing_not_guessed() {
        // The InvokeDynamic entry is readable but no `BootstrapMethods`
        // attribute describes it: §14.5 row 6 makes the site metadata
        // incomplete, so the call is kept and the method stays Partial.
        let (result, codes) = dynamic_outcome(
            |builder| dynamic_call_code(builder, "run", "()Ljava/lang/Runnable;"),
            "()Ljava/lang/Runnable;",
            ExpressionRecoveryOptions::default(),
        );
        assert_eq!(result.status, ExpressionRecoveryStatus::Partial);
        let graph = result.graph.as_ref().expect("graph expected");
        let calls = invocations(graph);
        assert_eq!(calls.len(), 1, "{:?}", kinds(graph));
        let JavaExpressionKind::MethodInvocation(semantics) = &calls[0].expression_kind else {
            unreachable!()
        };
        assert_eq!(semantics.invocation_kind, InvocationKind::Dynamic);
        assert!(
            codes.iter().any(|code| code == codes::RCV_EXPR_009),
            "the missing attribute is reported: {codes:?}"
        );
    }

    // -- Assignment and increments (§20.1) ----------------------------------

    #[test]
    fn iinc_becomes_a_pre_increment() {
        // `iinc` writes the updated slot, so its value is `++x`; `x++`
        // would be the previous value and is never guessed (§15.1). The
        // slot is a parameter here: incrementing a slot the frame never
        // declared would be a verification question, not an
        // expression-recovery one.
        let graph = graph_of(&[0x84, 0x01, 0x01, 0x1B, 0xAC], "(II)I");
        let incremented = unary_nodes(&graph, JavaOperator::PreIncrement);
        assert_eq!(incremented.len(), 1, "{:?}", kinds(&graph));
        assert_eq!(incremented[0].operands.len(), 1);
    }

    #[test]
    fn a_copy_propagated_load_does_not_duplicate_the_expression() {
        // M3 rewrites `iload`s of an unchanged slot to the value they
        // read, so a dead read must not become a second `a` (§5.3).
        let graph = graph_of(&[0x1A, 0x1B, 0x60, 0xAC], "(II)I");
        let variables = graph
            .nodes
            .iter()
            .filter(|node| {
                matches!(
                    node.expression_kind,
                    JavaExpressionKind::VariableReference { .. }
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(variables.len(), 2, "{:?}", kinds(&graph));
        assert_eq!(graph.roots.len(), 1, "{:?}", kinds(&graph));
        let slots: Vec<u16> = graph.local_slots.values().copied().collect();
        assert_eq!(slots, vec![0, 1], "the variable stage gets the slots");
    }

    #[test]
    fn mixed_precedence_keeps_its_parentheses() {
        // `(a + 1) * 7`: the add is a lower-precedence child of a
        // multiply, so the parentheses are required (§10.3).
        let graph = graph_of(&[0x1A, 0x04, 0x60, 0x10, 0x07, 0x68, 0xAC], "(I)I");
        let adds = binary_nodes(&graph, JavaOperator::Add);
        assert_eq!(adds.len(), 1, "{:?}", kinds(&graph));
        assert!(
            graph.parenthesized.contains(&adds[0].id),
            "the nested add must stay parenthesized: {:?}",
            graph.parenthesized
        );
    }

    // -- Resources, status and validation (§18, §19, §17) -------------------

    #[test]
    fn the_depth_budget_degrades_the_deepest_operand() {
        // `((a + 1) + 2) + 3` with a depth of two: the values past the
        // budget become residuals that keep their operands (§19.1).
        let body = [0x1A, 0x04, 0x60, 0x03, 0x60, 0x02, 0x60, 0xAC];
        let limits = RecoveryLimits {
            max_expression_depth: 2,
            ..RecoveryLimits::default()
        };
        let input = input(&body, "(I)I");
        let outcome = outcome_with(
            &input,
            ExpressionRecoveryOptions::default(),
            limits,
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        let result = outcome.result.expect("a bounded run still publishes");
        assert_eq!(result.status, ExpressionRecoveryStatus::Partial);
        let graph = result.graph.as_ref().expect("graph expected");
        assert!(graph.residual_nodes() >= 1, "{:?}", kinds(graph));
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_EXPR_002),
            "§19.1: the boundary says so: {:?}",
            outcome
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.as_str())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_node_budget_stops_the_stage_without_losing_results() {
        let body = [0x1A, 0x1B, 0x60, 0x1C, 0x64, 0x1D, 0x68, 0xAC];
        let limits = RecoveryLimits {
            max_ast_nodes: 2,
            ..RecoveryLimits::default()
        };
        let input = input(&body, "(IIII)I");
        let outcome = outcome_with(
            &input,
            ExpressionRecoveryOptions::default(),
            limits,
            u64::from(u32::MAX),
            CancellationToken::default(),
        );
        let result = outcome.result.expect("the published part stays");
        assert_eq!(result.status, ExpressionRecoveryStatus::Partial);
        assert!(!result.graph.expect("graph").nodes.is_empty());
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_RES_001),
            "the budget is reported: {:?}",
            outcome
                .diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.as_str())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_cancelled_request_is_not_a_failure() {
        let input = input(&[0x1A, 0x1B, 0x60, 0xAC], "(II)I");
        let token = CancellationToken::new();
        token.cancel();
        let outcome = outcome_with(
            &input,
            ExpressionRecoveryOptions::default(),
            RecoveryLimits::default(),
            u64::from(u32::MAX),
            token,
        );
        assert_eq!(outcome.status, RecoveryStatus::Cancelled);
        assert!(outcome.result.is_some(), "§18.1: results stay published");
        assert!(
            outcome
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == codes::RCV_CAN_001),
        );
    }

    #[test]
    fn an_input_without_ssa_is_not_consumed() {
        // §4.3 rule 2: the stage's only admissible input is the SSA
        // value graph, so its absence is a failure, not a silent empty
        // graph.
        let mut input = input(&[0x1A, 0x1B, 0x60, 0xAC], "(II)I");
        input.ssa = None;
        let outcome = outcome(&input);
        assert_eq!(outcome.status, RecoveryStatus::Failed);
        assert!(outcome.result.is_none(), "a failed stage publishes nothing");
    }

    #[test]
    fn the_same_input_yields_the_same_graph() {
        // Frozen plan decision 5: node order and identities are content-
        // derived, so a second run is byte-for-byte the first.
        let body = [0x1A, 0x04, 0x60, 0x10, 0x07, 0x68, 0xAC];
        let first = graph_of(&body, "(I)I");
        let second = graph_of(&body, "(I)I");
        assert_eq!(first, second);
        let ids = |graph: &ExpressionGraph| -> Vec<String> {
            graph
                .nodes
                .iter()
                .map(|node| node.id.as_str().to_string())
                .collect()
        };
        assert_eq!(ids(&first), ids(&second));
    }

    #[test]
    fn the_validator_accepts_the_published_graph_and_rejects_a_broken_one() {
        let options = ExpressionRecoveryOptions::default();
        let graph = graph_of(&[0x1A, 0x04, 0x60, 0x10, 0x07, 0x68, 0xAC], "(I)I");
        let clean = ExpressionValidator::new(&graph, &options).validate();
        assert!(clean.valid, "errors {:?}", clean.errors);

        // A root the nodes do not agree with is a graph-level error.
        let mut wrong_roots = graph.clone();
        let duplicate = wrong_roots
            .roots
            .first()
            .cloned()
            .expect("the fixture has a root");
        wrong_roots.roots.push(duplicate);
        let broken = ExpressionValidator::new(&wrong_roots, &options).validate();
        assert!(!broken.valid, "§17.1: derived views must agree");

        // An operand that names no node is a dangling reference.
        let mut dangling = graph.clone();
        let victim = dangling
            .nodes
            .iter()
            .position(|node| {
                dangling
                    .nodes
                    .iter()
                    .any(|other| other.id != node.id && other.operands.contains(&node.id))
            })
            .expect("the fixture nests expressions");
        dangling.nodes.remove(victim);
        let broken = ExpressionValidator::new(&dangling, &options).validate();
        assert!(!broken.valid, "§17.1: references must resolve");
    }
}
