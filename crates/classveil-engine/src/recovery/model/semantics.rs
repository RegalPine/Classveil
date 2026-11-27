//! Java language-level carriers for expressions, statements, control
//! flow, variables and scopes (JRX-M4-002 §7–§10).
//!
//! These are the *semantic* shapes produced by recovery, deliberately
//! separate from both the JVM IR and the Java AST: an AST cannot be
//! built from an IR, and a semantic model must not smuggle AST nodes
//! backwards into analysis. Structural recovery algorithms live in the
//! dedicated modules (M4-B … M4-F); this module only fixes the data.

use serde::Serialize;

use super::identity::{
    JavaControlId, JavaDeclarationId, JavaExpressionId, JavaScopeId, JavaStatementId,
    JavaVariableId,
};
use super::provenance::{SemanticNodeStatus, SemanticOrigin, SemanticUncertainty, SourceOrigin};
use super::types::JavaTypeRef;

/// A compile-time constant value carried by a node.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum JavaConstantSemantic {
    /// `int` constant (also carries `boolean`/`byte`/`char`/`short`
    /// values widened per JVMS 4.4).
    Int(i32),
    /// `char` constant.
    ///
    /// The JVM has no character verification type - `char` loads as `int`
    /// (JVMS 2.3.6) - so the distinction only survives in the descriptor of the
    /// method or field that consumes the value. Recovery records it here once a
    /// call's declared parameter says `char`, so source generation can write
    /// `'\''` rather than `39` (JRX-M4-003 §8.9, §13.1).
    Char(char),
    /// `long` constant.
    Long(i64),
    /// `float` constant, raw value preserved.
    Float(f32),
    /// `double` constant, raw value preserved.
    Double(f64),
    /// String constant.
    String(String),
    /// `true`/`false` literal.
    Bool(bool),
    /// Class literal constant.
    Class(JavaTypeRef),
    /// The `null` constant.
    Null,
    /// Constant pool slot not readable as a value.
    Unknown,
}

impl JavaConstantSemantic {
    /// Whether the constant is fully understood.
    pub fn is_unknown(&self) -> bool {
        matches!(self, Self::Unknown)
    }
}

/// Expression classification (JRX-M4-002 §7.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum JavaExpressionKind {
    /// Literal or constant value.
    Literal(JavaConstantSemantic),
    /// Reference to a named variable.
    VariableReference {
        /// Resolved variable, when identity is known.
        variable: Option<JavaVariableId>,
        /// Name as written in the recovered source, when known.
        name: Option<String>,
    },
    /// `this`
    ThisReference,
    /// `super`
    SuperReference,
    /// Field selection.
    FieldAccess {
        /// Owner expression, `None` when implicit.
        target: Option<JavaExpressionId>,
        /// Declaring type as the constant pool names it, `None` when the
        /// access is implicit (`this.field`) or unresolved. A static
        /// access needs it to spell `ClassName.field` (JRX-M4-003 §8.5),
        /// and an instance access needs it to tell an own-field read from
        /// a cross-class read.
        owner: Option<JavaTypeRef>,
        /// Field declaration, when resolved.
        field: Option<JavaDeclarationId>,
        /// Field name.
        name: String,
        /// Whether the access is `super.field`.
        is_super: bool,
    },
    /// Array element access `a[i]`.
    ArrayAccess,
    /// Method invocation.
    MethodInvocation(JavaInvocationSemantic),
    /// Constructor invocation `new T(...)`.
    ConstructorInvocation(JavaInvocationSemantic),
    /// `new T(...)` object creation.
    NewObject {
        /// Created type.
        created: JavaTypeRef,
        /// Constructor invocation, when paired.
        arguments: Vec<JavaExpressionId>,
    },
    /// Array creation.
    NewArray {
        /// Created array type.
        created: JavaTypeRef,
        /// Dimension expressions, empty for initializer form.
        dimensions: Vec<JavaExpressionId>,
        /// Initializer elements, when present.
        initializer: Vec<JavaExpressionId>,
    },
    /// Unary operator expression.
    Unary {
        /// Operator applied.
        operator: JavaOperator,
    },
    /// Binary operator expression.
    Binary {
        /// Operator applied.
        operator: JavaOperator,
    },
    /// Simple assignment.
    Assignment,
    /// Compound assignment (`+=`, `&=`, ...).
    CompoundAssignment {
        /// Operator applied.
        operator: JavaOperator,
    },
    /// Cast expression.
    Cast {
        /// Target type.
        target: JavaTypeRef,
        /// Whether the conversion is explicit in source.
        explicit: bool,
    },
    /// Conditional (ternary) expression.
    Conditional,
    /// `instanceof` (including pattern form).
    InstanceOf {
        /// Tested type.
        tested: JavaTypeRef,
        /// Pattern variable, when the form binds one.
        pattern_variable: Option<JavaVariableId>,
    },
    /// Lambda expression (P2 capability, JRX-M4-003 §15).
    Lambda {
        /// Captured free variables.
        captures: Vec<JavaExpressionId>,
        /// Functional interface, when known.
        functional_interface: Option<JavaTypeRef>,
    },
    /// Method reference (P2 capability).
    MethodReference {
        /// Referenced method.
        method: JavaMethodReference,
    },
    /// Class literal `T.class`.
    ClassLiteral {
        /// Literal type.
        literal_type: JavaTypeRef,
    },
    /// Array initializer `{a, b}`.
    ArrayInitializer,
    /// Explicitly parenthesized sub-expression (preserved per policy).
    Parenthesized,
    /// Expression the recovery could not represent.
    Unknown,
}

impl JavaExpressionKind {
    /// Whether the *shape* of the expression can be side-effect free,
    /// assuming all of its operands are as well.
    ///
    /// Conservative by omission: field reads, array reads, invocations,
    /// allocations, assignments and increments are all reported impure,
    /// matching the inlining decision table (JRX-M4-003 §7.5) which
    /// forbids duplicating such values across multiple use sites.
    pub fn is_pure_shape(&self) -> bool {
        match self {
            Self::Literal(constant) => !constant.is_unknown(),
            Self::VariableReference { .. } | Self::ThisReference | Self::SuperReference => true,
            Self::Unary { operator } => !matches!(
                operator,
                JavaOperator::PreIncrement
                    | JavaOperator::PostIncrement
                    | JavaOperator::PreDecrement
                    | JavaOperator::PostDecrement
            ),
            Self::Binary { .. } | Self::Cast { .. } | Self::Parenthesized => true,
            _ => false,
        }
    }

    /// Stable tag for reports.
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Literal(_) => "literal",
            Self::VariableReference { .. } => "variable",
            Self::ThisReference => "this",
            Self::SuperReference => "super",
            Self::FieldAccess { .. } => "field",
            Self::ArrayAccess => "array-access",
            Self::MethodInvocation(_) => "invoke",
            Self::ConstructorInvocation(_) => "construct",
            Self::NewObject { .. } => "new",
            Self::NewArray { .. } => "new-array",
            Self::Unary { .. } => "unary",
            Self::Binary { .. } => "binary",
            Self::Assignment => "assign",
            Self::CompoundAssignment { .. } => "compound-assign",
            Self::Cast { .. } => "cast",
            Self::Conditional => "conditional",
            Self::InstanceOf { .. } => "instanceof",
            Self::Lambda { .. } => "lambda",
            Self::MethodReference { .. } => "method-reference",
            Self::ClassLiteral { .. } => "class-literal",
            Self::ArrayInitializer => "array-initializer",
            Self::Parenthesized => "parenthesized",
            Self::Unknown => "unknown",
        }
    }
}

/// Java operators recoverable into source syntax (JRX-M4-002 §7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JavaOperator {
    /// `+`
    Add,
    /// `-`
    Subtract,
    /// `*`
    Multiply,
    /// `/`
    Divide,
    /// `%`
    Remainder,
    /// `&`
    BitAnd,
    /// `|`
    BitOr,
    /// `^`
    BitXor,
    /// `<<`
    LeftShift,
    /// `>>`
    RightShift,
    /// `>>>`
    UnsignedRightShift,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `<`
    LessThan,
    /// `<=`
    LessThanOrEqual,
    /// `>`
    GreaterThan,
    /// `>=`
    GreaterThanOrEqual,
    /// `&&`
    LogicalAnd,
    /// `||`
    LogicalOr,
    /// `+` (unary)
    UnaryPlus,
    /// `-` (unary)
    UnaryMinus,
    /// `!`
    LogicalNot,
    /// `~`
    BitwiseNot,
    /// `++x`
    PreIncrement,
    /// `x++`
    PostIncrement,
    /// `--x`
    PreDecrement,
    /// `x--`
    PostDecrement,
    /// `=`
    Assign,
    /// `+=`
    AddAssign,
    /// `-=`
    SubtractAssign,
    /// `*=`
    MultiplyAssign,
    /// `/=`
    DivideAssign,
    /// `%=`
    RemainderAssign,
    /// `&=`
    BitAndAssign,
    /// `|=`
    BitOrAssign,
    /// `^=`
    BitXorAssign,
    /// `<<=`
    LeftShiftAssign,
    /// `>>=`
    RightShiftAssign,
    /// `>>>=`
    UnsignedRightShiftAssign,
}

impl JavaOperator {
    /// Source spelling.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::BitAnd => "&",
            Self::BitOr => "|",
            Self::BitXor => "^",
            Self::LeftShift => "<<",
            Self::RightShift => ">>",
            Self::UnsignedRightShift => ">>>",
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::LessThan => "<",
            Self::LessThanOrEqual => "<=",
            Self::GreaterThan => ">",
            Self::GreaterThanOrEqual => ">=",
            Self::LogicalAnd => "&&",
            Self::LogicalOr => "||",
            Self::UnaryPlus => "+",
            Self::UnaryMinus => "-",
            Self::LogicalNot => "!",
            Self::BitwiseNot => "~",
            Self::PreIncrement | Self::PostIncrement => "++",
            Self::PreDecrement | Self::PostDecrement => "--",
            Self::Assign => "=",
            Self::AddAssign => "+=",
            Self::SubtractAssign => "-=",
            Self::MultiplyAssign => "*=",
            Self::DivideAssign => "/=",
            Self::RemainderAssign => "%=",
            Self::BitAndAssign => "&=",
            Self::BitOrAssign => "|=",
            Self::BitXorAssign => "^=",
            Self::LeftShiftAssign => "<<=",
            Self::RightShiftAssign => ">>=",
            Self::UnsignedRightShiftAssign => ">>>=",
        }
    }

    /// Whether the operator assigns to a left-hand side.
    pub fn is_assignment(self) -> bool {
        matches!(
            self,
            Self::Assign
                | Self::AddAssign
                | Self::SubtractAssign
                | Self::MultiplyAssign
                | Self::DivideAssign
                | Self::RemainderAssign
                | Self::BitAndAssign
                | Self::BitOrAssign
                | Self::BitXorAssign
                | Self::LeftShiftAssign
                | Self::RightShiftAssign
                | Self::UnsignedRightShiftAssign
        )
    }

    /// Whether the operator short-circuits.
    pub fn is_short_circuit(self) -> bool {
        matches!(self, Self::LogicalAnd | Self::LogicalOr)
    }

    /// Whether the operator is unary.
    pub fn is_unary(self) -> bool {
        matches!(
            self,
            Self::UnaryPlus
                | Self::UnaryMinus
                | Self::LogicalNot
                | Self::BitwiseNot
                | Self::PreIncrement
                | Self::PostIncrement
                | Self::PreDecrement
                | Self::PostDecrement
        )
    }
}

/// Evaluation order claim of an expression (JRX-M4-002 §7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EvaluationOrder {
    /// Java left-to-right operand order.
    LeftToRight,
    /// Order fixed explicitly by the recovery (IR order preserved).
    Explicit,
    /// Order not established; the expression must not be reordered.
    Unknown,
}

/// Value category of an expression (JRX-M4-002 §7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ValueCategory {
    /// A value.
    Value,
    /// A variable (assignable).
    Variable,
    /// A method reference (not a value).
    MethodReference,
    /// Not determined.
    Unknown,
}

/// Value semantics of an expression (JRX-M4-002 §7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct JavaExpressionProperties {
    /// Whether evaluating the expression can be observed.
    pub has_side_effect: Option<bool>,
    /// Whether evaluating the expression can throw.
    pub may_throw: Option<bool>,
    /// Operand evaluation order.
    pub evaluation_order: EvaluationOrder,
    /// Value category.
    pub value_category: ValueCategory,
}

impl Default for JavaExpressionProperties {
    /// The conservative default: nothing is assumed pure, order is not
    /// established.
    fn default() -> Self {
        Self {
            has_side_effect: None,
            may_throw: None,
            evaluation_order: EvaluationOrder::Unknown,
            value_category: ValueCategory::Unknown,
        }
    }
}

impl JavaExpressionProperties {
    /// Properties of a pure, total value expression.
    pub fn pure() -> Self {
        Self {
            has_side_effect: Some(false),
            may_throw: Some(false),
            evaluation_order: EvaluationOrder::LeftToRight,
            value_category: ValueCategory::Value,
        }
    }

    /// Whether side effects are known to be absent.
    pub fn is_side_effect_free(&self) -> bool {
        self.has_side_effect == Some(false)
    }
}

/// A resolved method target of an invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaMethodReference {
    /// Declaring owner type.
    pub owner: Option<JavaTypeRef>,
    /// Method name as in the constant pool.
    pub name: String,
    /// JVM method descriptor.
    pub descriptor: String,
    /// Matching declaration in the model, when resolved.
    pub declaration_id: Option<JavaDeclarationId>,
}

/// JVM invocation flavour mapped onto a Java call site (JRX-M4-002 §7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InvocationKind {
    /// `invokestatic`
    Static,
    /// `invokevirtual`
    Virtual,
    /// `invokeinterface`
    Interface,
    /// `invokespecial`
    Special,
    /// `invokedynamic` (bootstrap methods are never executed)
    Dynamic,
}

impl InvocationKind {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Static => "invokestatic",
            Self::Virtual => "invokevirtual",
            Self::Interface => "invokeinterface",
            Self::Special => "invokespecial",
            Self::Dynamic => "invokedynamic",
        }
    }
}

/// Invocation semantics of an expression (JRX-M4-002 §7.4).
///
/// The JVM flavour and the Java syntax are *both* kept: `invokespecial`
/// may be a constructor call, a `super` call or a private call, and the
/// recovery decides which — the opcode alone never does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaInvocationSemantic {
    /// Receiver expression, `None` for static calls and implicit `this`.
    pub receiver: Option<JavaExpressionId>,
    /// Resolved target.
    pub method: JavaMethodReference,
    /// Arguments in source order (left to right).
    pub arguments: Vec<JavaExpressionId>,
    /// JVM invocation flavour.
    pub invocation_kind: InvocationKind,
    /// Java surface form decided by recovery.
    pub surface: InvocationSurface,
}

/// Java surface form of an invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum InvocationSurface {
    /// `receiver.name(args)` or `name(args)`.
    Call,
    /// `super.name(args)`.
    SuperCall,
    /// `super(args)` / `this(args)` initializer.
    ChainedInitializer,
    /// `new T(args)` (constructor form).
    NewInstance,
    /// Dynamic call site preserved as-is (unknown `invokedynamic`).
    Dynamic,
    /// Not decided yet.
    Unknown,
}

impl InvocationSurface {
    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::SuperCall => "super-call",
            Self::ChainedInitializer => "chained-initializer",
            Self::NewInstance => "new-instance",
            Self::Dynamic => "dynamic",
            Self::Unknown => "unknown",
        }
    }
}

/// One recovered expression node (JRX-M4-002 §7.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaExpressionSemantic {
    /// Stable identity.
    pub expression_id: JavaExpressionId,
    /// Classification.
    pub expression_kind: JavaExpressionKind,
    /// Result type, `Unknown` when not established.
    pub expression_type: JavaTypeRef,
    /// Operand expressions in source order.
    pub operands: Vec<JavaExpressionId>,
    /// Value semantics.
    pub properties: JavaExpressionProperties,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
    /// Local uncertainties (JRX-M4-002 §12.3).
    pub uncertainty: Vec<SemanticUncertainty>,
}

impl JavaExpressionSemantic {
    /// Builds a node, defaulting the conservative properties.
    pub fn new(
        expression_id: JavaExpressionId,
        expression_kind: JavaExpressionKind,
        expression_type: JavaTypeRef,
        operands: Vec<JavaExpressionId>,
        origin: SemanticOrigin,
        status: SemanticNodeStatus,
    ) -> Self {
        Self {
            expression_id,
            expression_kind,
            expression_type,
            operands,
            properties: JavaExpressionProperties::default(),
            origin,
            status,
            uncertainty: Vec::new(),
        }
    }

    /// Bytecode offsets implied by the node's provenance.
    pub fn bytecode_offsets(&self) -> Vec<u32> {
        self.origin
            .sources
            .iter()
            .filter_map(SourceOrigin::bytecode_offset)
            .collect()
    }
}

/// Statement classification (JRX-M4-002 §8.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum JavaStatementKind {
    /// A block of statements.
    Block,
    /// An expression statement (evaluation for its effects).
    Expression,
    /// A local variable declaration.
    VariableDeclaration,
    /// `if` / `if`-`else`.
    If {
        /// Whether an `else` branch exists.
        has_else: bool,
    },
    /// `switch` statement or expression.
    Switch {
        /// Whether the form is a switch expression.
        is_expression: bool,
    },
    /// One `case` / `default` group of a `switch` (JLS 14.11); a child of
    /// `Switch`, never a statement of its own.
    SwitchCase {
        /// JVM case keys, in jump-table order.
        keys: Vec<i32>,
        /// Jump-table positions whose key is not a Java constant, kept rather
        /// than dropped (§10.4). No key and no unknown marks the `default`
        /// arm (JLS 14.11).
        unknown: Vec<u32>,
    },
    /// `while` loop.
    While,
    /// `do ... while` loop.
    DoWhile,
    /// `for` loop.
    For,
    /// Enhanced `for` loop.
    EnhancedFor,
    /// `return`.
    Return {
        /// Whether the method's declared return type is non-void.
        carries_value: bool,
    },
    /// `throw`.
    Throw,
    /// `break`.
    Break,
    /// `continue`.
    Continue,
    /// Labeled statement.
    Labeled,
    /// `try` statement.
    Try,
    /// `synchronized` statement.
    Synchronized,
    /// `assert` statement.
    Assert,
    /// Empty statement `;`.
    Empty,
    /// Statement the recovery could not represent.
    Unknown,
}

impl JavaStatementKind {
    /// Whether the kind is a control-flow statement.
    pub fn is_control(&self) -> bool {
        matches!(
            self,
            Self::If { .. }
                | Self::Switch { .. }
                | Self::While
                | Self::DoWhile
                | Self::For
                | Self::EnhancedFor
                | Self::Break
                | Self::Continue
                | Self::Labeled
        )
    }

    /// Stable tag for reports.
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Expression => "expression",
            Self::VariableDeclaration => "declaration",
            Self::If { .. } => "if",
            Self::Switch { .. } => "switch",
            Self::SwitchCase { .. } => "switch-case",
            Self::While => "while",
            Self::DoWhile => "do-while",
            Self::For => "for",
            Self::EnhancedFor => "enhanced-for",
            Self::Return { .. } => "return",
            Self::Throw => "throw",
            Self::Break => "break",
            Self::Continue => "continue",
            Self::Labeled => "labeled",
            Self::Try => "try",
            Self::Synchronized => "synchronized",
            Self::Assert => "assert",
            Self::Empty => "empty",
            Self::Unknown => "unknown",
        }
    }
}

/// One recovered statement node (JRX-M4-002 §8.1).
///
/// Expressions are never statements: the statement keeps the expression
/// it wraps, so `a + b;` and `return a + b;` stay distinguishable (§8.3).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaStatementSemantic {
    /// Stable identity.
    pub statement_id: JavaStatementId,
    /// Classification.
    pub statement_kind: JavaStatementKind,
    /// Nested statements, in execution order (§8.4).
    pub children: Vec<JavaStatementId>,
    /// Expressions used by the statement, in evaluation order.
    pub expressions: Vec<JavaExpressionId>,
    /// Variables declared by the statement, when any.
    pub declared: Vec<JavaVariableId>,
    /// Control structure this statement belongs to, when nested.
    pub control: Option<JavaControlId>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
    /// Local uncertainties.
    pub uncertainty: Vec<SemanticUncertainty>,
}

impl JavaStatementSemantic {
    /// Builds a statement node.
    pub fn new(
        statement_id: JavaStatementId,
        statement_kind: JavaStatementKind,
        origin: SemanticOrigin,
        status: SemanticNodeStatus,
    ) -> Self {
        Self {
            statement_id,
            statement_kind,
            children: Vec::new(),
            expressions: Vec::new(),
            declared: Vec::new(),
            control: None,
            origin,
            status,
            uncertainty: Vec::new(),
        }
    }
}

/// One recovered basic block as a Java block (JRX-M4-002 §8.4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaBlockSemantic {
    /// Block identity (a statement identity of `Block` kind).
    pub block_id: JavaStatementId,
    /// Statements in execution order.
    pub statements: Vec<JavaStatementId>,
    /// Lexical scope of the block.
    pub scope_id: Option<JavaScopeId>,
    /// CFG blocks merged into this Java block.
    pub source_blocks: Vec<String>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

/// Control structure classification (JRX-M4-002 §9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JavaControlKind {
    /// `if` / `if`-`else`
    Conditional,
    /// `switch`
    Switch,
    /// `while`
    WhileLoop,
    /// `do ... while`
    DoWhileLoop,
    /// `for`
    ForLoop,
    /// enhanced `for`
    EnhancedForLoop,
    /// Labeled block.
    LabeledBlock,
    /// `break` transfer.
    BreakTransfer,
    /// `continue` transfer.
    ContinueTransfer,
}

impl JavaControlKind {
    /// Whether the construct establishes a loop target: `continue` may
    /// only address these (JRX-M4-005 §12).
    pub fn is_loop(self) -> bool {
        matches!(
            self,
            Self::WhileLoop | Self::DoWhileLoop | Self::ForLoop | Self::EnhancedForLoop
        )
    }

    /// Whether a `break` may address the construct without a label.
    ///
    /// Java allows this only for loops, `switch` and labeled blocks;
    /// an `if` is never a `break` target (§12).
    pub fn accepts_break(self) -> bool {
        self.is_loop() || matches!(self, Self::Switch | Self::LabeledBlock)
    }

    /// Stable tag for reports.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Conditional => "if",
            Self::Switch => "switch",
            Self::WhileLoop => "while",
            Self::DoWhileLoop => "do-while",
            Self::ForLoop => "for",
            Self::EnhancedForLoop => "enhanced-for",
            Self::LabeledBlock => "labeled-block",
            Self::BreakTransfer => "break",
            Self::ContinueTransfer => "continue",
        }
    }
}

/// One recovered control structure (JRX-M4-002 §9.3).
///
/// This is the Java-level control view; it is *not* the M3 CFG, and the
/// CFG blocks it was derived from stay recorded for traceability.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaControlSemantic {
    /// Stable identity.
    pub control_id: JavaControlId,
    /// Classification.
    pub control_kind: JavaControlKind,
    /// Controlling condition, when the kind has one.
    pub condition: Option<JavaExpressionId>,
    /// Body statements.
    pub body: Vec<JavaStatementId>,
    /// Enclosing control structure.
    pub parent_control: Option<JavaControlId>,
    /// CFG blocks contributing to this structure.
    pub source_blocks: Vec<String>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

/// `break`/`continue` target (JRX-M4-002 §9.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaControlTransfer {
    /// Transfer kind.
    pub transfer_kind: ControlTransferKind,
    /// Control structure the transfer targets; must exist.
    pub target_control_id: JavaControlId,
    /// Label, present only when an unlabeled transfer cannot express
    /// the target (§9.4: never guess an unlabeled transfer).
    pub label: Option<String>,
    /// Owning statement.
    pub statement_id: JavaStatementId,
}

/// Transfer kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ControlTransferKind {
    /// `break`
    Break,
    /// `continue`
    Continue,
}

/// Variable classification (JRX-M4-002 §10.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum JavaVariableKind {
    /// Instance or static field.
    Field,
    /// Formal parameter.
    Parameter,
    /// Local variable.
    Local,
    /// `catch` parameter.
    CatchParameter,
    /// `try`-with-resources variable.
    Resource,
    /// Enhanced `for` variable.
    EnhancedFor,
    /// Pattern-bound variable.
    Pattern,
    /// Compiler-synthesized variable.
    Synthetic,
}

/// One recovered variable (JRX-M4-002 §10.2).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaVariableSemantic {
    /// Stable variable identity.
    pub variable_id: JavaVariableId,
    /// Backing declaration, when one was emitted.
    pub declaration_id: Option<JavaDeclarationId>,
    /// Name as recovered, `None` when not yet resolved (M4-F).
    pub name: Option<String>,
    /// Variable type; never guessed (§10.5).
    pub variable_type: JavaTypeRef,
    /// The `LocalVariableTypeTable` signature the type was spelled from, when
    /// one parsed: the import plan reads the qualified names it mentions, which
    /// the rendered display has already dropped (§4.6, §8.3).
    pub signature: Option<String>,
    /// Whether `name` is one the recovery minted because the debug metadata
    /// stated none. A desugared construct is only recognisable as the
    /// compiler's text through this: the same bytecode carries an iterator loop
    /// the author spelled and the one JLS 14.14.2 writes (§11.7).
    pub name_is_synthetic: bool,
    /// Classification.
    pub variable_kind: JavaVariableKind,
    /// Scope the variable belongs to.
    pub scope_id: Option<JavaScopeId>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Node status.
    pub status: SemanticNodeStatus,
}

impl JavaVariableSemantic {
    /// Builds a variable node.
    pub fn new(
        variable_id: JavaVariableId,
        variable_kind: JavaVariableKind,
        variable_type: JavaTypeRef,
        origin: SemanticOrigin,
        status: SemanticNodeStatus,
    ) -> Self {
        Self {
            variable_id,
            declaration_id: None,
            name: None,
            variable_type,
            signature: None,
            name_is_synthetic: false,
            variable_kind,
            scope_id: None,
            origin,
            status,
        }
    }
}

/// Scope classification (JRX-M4-002 §10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ScopeKind {
    /// Class body scope.
    Class,
    /// Method body scope.
    Method,
    /// Constructor body scope.
    Constructor,
    /// Lexical block scope.
    Block,
    /// Loop scope.
    Loop,
    /// `catch` block scope.
    Catch,
    /// `try`-with-resources scope.
    TryResource,
    /// Lambda body scope.
    Lambda,
    /// Pattern scope.
    Pattern,
}

/// One recovered lexical scope (§10.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JavaScopeSemantic {
    /// Stable identity.
    pub scope_id: JavaScopeId,
    /// Enclosing scope; `None` only for the outermost scope.
    pub parent_scope: Option<JavaScopeId>,
    /// Declarations introduced here.
    pub declarations: Vec<JavaDeclarationId>,
    /// Child scopes.
    pub children: Vec<JavaScopeId>,
    /// Classification.
    pub scope_kind: ScopeKind,
}

/// A method body: the arena of recovered nodes for one method
/// (JRX-M4-002 §3.1 `JavaMethodBodySemantic`).
///
/// Recovery stages fill the arenas in place; the identifiers are the
/// only handles other layers may store, so removing a node never leaves
/// a stale index behind (§3.3 rule 5).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JavaMethodBodySemantic {
    /// Owning method.
    pub method_id: super::identity::JavaMethodId,
    /// Entry block, when statements were recovered.
    pub entry_block: Option<JavaStatementId>,
    /// Recovered blocks, in CFG order.
    pub blocks: Vec<JavaBlockSemantic>,
    /// Recovered statements.
    pub statements: Vec<JavaStatementSemantic>,
    /// Recovered expressions.
    pub expressions: Vec<JavaExpressionSemantic>,
    /// Recovered control structures.
    pub controls: Vec<JavaControlSemantic>,
    /// Recovered scopes.
    pub scopes: Vec<JavaScopeSemantic>,
    /// Recovered variables.
    pub variables: Vec<JavaVariableSemantic>,
    /// `break`/`continue` transfers with resolved targets.
    pub transfers: Vec<JavaControlTransfer>,
    /// Evidence.
    pub origin: SemanticOrigin,
    /// Aggregate status of the body.
    pub status: SemanticNodeStatus,
    /// Body-level uncertainties.
    pub uncertainty: Vec<SemanticUncertainty>,
}

impl JavaMethodBodySemantic {
    /// An empty body for a method that has not been recovered yet.
    pub fn empty(method_id: super::identity::JavaMethodId) -> Self {
        Self {
            method_id,
            entry_block: None,
            blocks: Vec::new(),
            statements: Vec::new(),
            expressions: Vec::new(),
            controls: Vec::new(),
            scopes: Vec::new(),
            variables: Vec::new(),
            transfers: Vec::new(),
            origin: SemanticOrigin::synthetic(),
            status: SemanticNodeStatus::Partial,
            uncertainty: Vec::new(),
        }
    }

    /// Whether any statement was recovered.
    pub fn has_statements(&self) -> bool {
        !self.statements.is_empty()
    }

    /// Whether the identifier names a node owned by this body.
    ///
    /// Used by the provenance checks so a record can be rejected when it
    /// points at nothing (JRX-M4-002 §14.2); reference-only identifiers
    /// (operand, child, scope back-references) are resolved through the
    /// arenas themselves, not through the id lists.
    pub fn contains_node(&self, id: &str) -> bool {
        self.entry_block
            .as_ref()
            .is_some_and(|block| block.as_str() == id)
            || self
                .blocks
                .iter()
                .any(|block| block.block_id.as_str() == id)
            || self
                .statements
                .iter()
                .any(|statement| statement.statement_id.as_str() == id)
            || self
                .expressions
                .iter()
                .any(|expression| expression.expression_id.as_str() == id)
            || self
                .controls
                .iter()
                .any(|control| control.control_id.as_str() == id)
            || self
                .scopes
                .iter()
                .any(|scope| scope.scope_id.as_str() == id)
            || self
                .variables
                .iter()
                .any(|variable| variable.variable_id.as_str() == id)
            || self
                .transfers
                .iter()
                .any(|transfer| transfer.statement_id.as_str() == id)
    }

    /// Number of nodes in the body (statistics and limit checks).
    pub fn node_count(&self) -> usize {
        self.blocks.len()
            + self.statements.len()
            + self.expressions.len()
            + self.controls.len()
            + self.scopes.len()
            + self.variables.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recovery::model::identity::SemanticIdBuilder;
    use crate::recovery::model::provenance::{
        InferenceKind, SemanticConfidence, UncertaintyReason,
    };

    fn unknown_type() -> JavaTypeRef {
        JavaTypeRef::unknown()
    }

    #[test]
    fn operator_classification() {
        assert!(JavaOperator::AddAssign.is_assignment());
        assert!(!JavaOperator::Add.is_assignment());
        assert!(JavaOperator::LogicalAnd.is_short_circuit());
        assert!(JavaOperator::PostIncrement.is_unary());
        assert_eq!(JavaOperator::UnsignedRightShiftAssign.symbol(), ">>>=");
        assert_eq!(JavaOperator::LogicalNot.symbol(), "!");
    }

    #[test]
    fn conservative_purity_never_assumes_effects_absent() {
        assert!(JavaExpressionKind::Literal(JavaConstantSemantic::Int(1)).is_pure_shape());
        assert!(!JavaExpressionKind::Literal(JavaConstantSemantic::Unknown).is_pure_shape());
        // Reads with observable or throwing behaviour are never pure shapes.
        assert!(!JavaExpressionKind::ArrayAccess.is_pure_shape());
        assert!(
            !JavaExpressionKind::FieldAccess {
                target: None,
                owner: None,
                field: None,
                name: "f".into(),
                is_super: false,
            }
            .is_pure_shape()
        );
        assert!(
            !JavaExpressionKind::Unary {
                operator: JavaOperator::PostIncrement,
            }
            .is_pure_shape()
        );
        assert!(
            JavaExpressionKind::Unary {
                operator: JavaOperator::LogicalNot,
            }
            .is_pure_shape()
        );
        assert!(!JavaExpressionKind::Assignment.is_pure_shape());
        assert!(!JavaExpressionKind::Unknown.is_pure_shape());
    }

    #[test]
    fn default_properties_are_conservative() {
        let properties = JavaExpressionProperties::default();
        assert_eq!(properties.evaluation_order, EvaluationOrder::Unknown);
        assert!(!properties.is_side_effect_free());
        let pure = JavaExpressionProperties::pure();
        assert!(pure.is_side_effect_free());
        assert_eq!(pure.has_side_effect, Some(false));
    }

    #[test]
    fn statement_and_control_tags_are_stable() {
        assert_eq!(JavaStatementKind::DoWhile.tag(), "do-while");
        assert!(
            JavaStatementKind::Switch {
                is_expression: false
            }
            .is_control()
        );
        assert!(!JavaStatementKind::Throw.is_control());
        assert_eq!(
            JavaExpressionKind::NewArray {
                created: unknown_type(),
                dimensions: Vec::new(),
                initializer: Vec::new(),
            }
            .tag(),
            "new-array"
        );
    }

    #[test]
    fn expression_nodes_reference_operands_by_id() {
        let ctx = "Test.m:()I";
        let left = SemanticIdBuilder::expression_id(ctx, 1);
        let right = SemanticIdBuilder::expression_id(ctx, 2);
        let sum_id = SemanticIdBuilder::expression_id(ctx, 3);
        let node = JavaExpressionSemantic::new(
            sum_id.clone(),
            JavaExpressionKind::Binary {
                operator: JavaOperator::Add,
            },
            unknown_type(),
            vec![left.clone(), right.clone()],
            SemanticOrigin::from_analysis(vec![SourceOrigin::ssa(ctx, 3)]),
            SemanticNodeStatus::Complete,
        );
        assert_eq!(node.operands, vec![left, right]);
        assert_eq!(node.expression_id, sum_id);
        assert!(node.bytecode_offsets().is_empty());
    }

    #[test]
    fn bytecode_offsets_are_extracted_from_provenance() {
        let node = JavaExpressionSemantic::new(
            SemanticIdBuilder::expression_id("Test.m:()I", 4),
            JavaExpressionKind::ThisReference,
            unknown_type(),
            Vec::new(),
            SemanticOrigin::from_analysis(vec![
                SourceOrigin::bytecode(17),
                SourceOrigin::bytecode(3),
            ]),
            SemanticNodeStatus::Complete,
        );
        // Provenance sources are stored sorted, so the extracted offsets
        // follow the deterministic order rather than the insertion order.
        assert_eq!(node.bytecode_offsets(), vec![3, 17]);
    }

    #[test]
    fn uncertainty_is_local_to_a_source() {
        let source = SourceOrigin::ssa("Test.m:()I", 1);
        let uncertainty = SemanticUncertainty::new(
            UncertaintyReason::AmbiguousType,
            "type unknown",
            vec![source.clone()],
        );
        let mut node = JavaExpressionSemantic::new(
            SemanticIdBuilder::expression_id("Test.m:()I", 1),
            JavaExpressionKind::ThisReference,
            unknown_type(),
            Vec::new(),
            SemanticOrigin::from_analysis(vec![source.clone()]),
            SemanticNodeStatus::Partial,
        );
        node.uncertainty.push(uncertainty);
        assert!(node.uncertainty[0].affects(&source));
        assert!(!node.uncertainty[0].affects(&SourceOrigin::bytecode(0)));
        assert_eq!(node.origin.confidence, SemanticConfidence::High);
    }

    #[test]
    fn empty_body_is_partial_not_complete() {
        let body = JavaMethodBodySemantic::empty(SemanticIdBuilder::method_id("Test", "m", "()V"));
        assert_eq!(body.status, SemanticNodeStatus::Partial);
        assert!(!body.has_statements());
        assert_eq!(body.node_count(), 0);
        assert_eq!(body.origin.inference, InferenceKind::Synthetic);
    }

    #[test]
    fn transfer_requires_a_target() {
        let transfer = JavaControlTransfer {
            transfer_kind: ControlTransferKind::Continue,
            target_control_id: SemanticIdBuilder::control_id("Test.m:()V", "while", 8),
            label: Some("outer".into()),
            statement_id: SemanticIdBuilder::statement_id("Test.m:()V", 12, 0),
        };
        assert_eq!(transfer.transfer_kind, ControlTransferKind::Continue);
        assert_eq!(transfer.label.as_deref(), Some("outer"));
    }
}
