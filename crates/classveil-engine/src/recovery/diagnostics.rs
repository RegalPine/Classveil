//! Recovery diagnostics (JRX-M4-001 §10, JRX-M4-011 §17).
//!
//! Recovery keeps a separate diagnostic track from the class-file and
//! analysis layers: findings are located by stage, method, AST node and
//! bytecode offset. Codes follow the frozen `CV-RCV-*` table registered
//! in `docs/engineering/error-codes.md`, grouped by the eleven recovery
//! stages. User-facing messages that quote an existing `CV-VAL-*` or
//! `CV-ANL-*` code must keep it verbatim (contract §8): such findings
//! are carried here with `source_code` set and the upstream code as the
//! diagnostic code, never re-assigned a private meaning.

use serde::Serialize;

use crate::classfile::diagnostics::DiagnosticSeverity;

use super::RecoveryStatus;

/// Stable recovery diagnostic codes.
pub mod codes {
    // Semantic preparation / M3 adaptation (JRX-M4-002 §13)
    /// Required M3 artifact is missing for the requested recovery stage.
    pub const RCV_ADAPT_001: &str = "CV-RCV-ADAPT-001";
    /// M3 analysis failed; method body recovery is refused.
    pub const RCV_ADAPT_002: &str = "CV-RCV-ADAPT-002";
    /// M3 reported unsupported semantics; method-level degradation.
    pub const RCV_ADAPT_003: &str = "CV-RCV-ADAPT-003";
    /// Type conclusion below exact confidence; annotation emitted.
    ///
    /// Reserved by the adaptation layer for the type-confidence
    /// annotation M4-F/M4-H emit; metadata that contradicts what Java can
    /// express is an input problem and uses `RCV_ADAPT_008` instead.
    pub const RCV_ADAPT_004: &str = "CV-RCV-ADAPT-004";
    /// An upstream finding was translated into the recovery track.
    pub const RCV_ADAPT_005: &str = "CV-RCV-ADAPT-005";
    /// A generic signature text could not be parsed statically.
    pub const RCV_ADAPT_006: &str = "CV-RCV-ADAPT-006";
    /// Inner-class / nest membership evidence is inconsistent.
    pub const RCV_ADAPT_007: &str = "CV-RCV-ADAPT-007";
    /// Recovery input is invalid and cannot enter the pipeline.
    pub const RCV_ADAPT_008: &str = "CV-RCV-ADAPT-008";

    // Expression recovery (JRX-M4-003)
    /// Expression graph could not be built for this value.
    pub const RCV_EXPR_001: &str = "CV-RCV-EXPR-001";
    /// Expression depth budget exhausted.
    pub const RCV_EXPR_002: &str = "CV-RCV-EXPR-002";
    /// Expression cycle detected; recovery stopped.
    pub const RCV_EXPR_003: &str = "CV-RCV-EXPR-003";
    /// Inlining was refused to preserve evaluation semantics.
    pub const RCV_EXPR_004: &str = "CV-RCV-EXPR-004";
    /// Parentheses were inserted conservatively.
    pub const RCV_EXPR_005: &str = "CV-RCV-EXPR-005";
    /// Type conversion restored as approximate.
    pub const RCV_EXPR_006: &str = "CV-RCV-EXPR-006";
    /// String concatenation pattern not recognized.
    pub const RCV_EXPR_007: &str = "CV-RCV-EXPR-007";
    /// Lambda or method reference pattern not recognized.
    pub const RCV_EXPR_008: &str = "CV-RCV-EXPR-008";
    /// Unknown `invokedynamic` call site preserved dynamically.
    pub const RCV_EXPR_009: &str = "CV-RCV-EXPR-009";
    /// Conditional expression recovery refused (side effects).
    pub const RCV_EXPR_010: &str = "CV-RCV-EXPR-010";

    // Statement recovery (JRX-M4-004)
    /// IR sequence could not be turned into statements.
    pub const RCV_STMT_001: &str = "CV-RCV-STMT-001";
    /// Statement order could not be established.
    pub const RCV_STMT_002: &str = "CV-RCV-STMT-002";
    /// Assignment could not be proven safe as a compound assignment.
    pub const RCV_STMT_003: &str = "CV-RCV-STMT-003";
    /// Declaration placement deferred or degraded.
    pub const RCV_STMT_004: &str = "CV-RCV-STMT-004";
    /// Synthetic statement preserved per policy.
    pub const RCV_STMT_005: &str = "CV-RCV-STMT-005";
    /// Statement budget exhausted.
    pub const RCV_STMT_006: &str = "CV-RCV-STMT-006";
    /// Normalization rule preconditions were not met.
    pub const RCV_STMT_007: &str = "CV-RCV-STMT-007";
    /// Unreachable or dangling statement removed is refused.
    pub const RCV_STMT_008: &str = "CV-RCV-STMT-008";

    // Control flow structuring (JRX-M4-005)
    /// Region could not be structured.
    pub const RCV_CTRL_001: &str = "CV-RCV-CTRL-001";
    /// Irreducible region degraded with labels.
    pub const RCV_CTRL_002: &str = "CV-RCV-CTRL-002";
    /// Irreducible region left unstructured.
    pub const RCV_CTRL_003: &str = "CV-RCV-CTRL-003";
    /// Loop form degraded to a weaker construct.
    pub const RCV_CTRL_004: &str = "CV-RCV-CTRL-004";
    /// Switch grouping could not be reconstructed.
    pub const RCV_CTRL_005: &str = "CV-RCV-CTRL-005";
    /// `break`/`continue` target required a label.
    pub const RCV_CTRL_006: &str = "CV-RCV-CTRL-006";
    /// `break`/`continue` target could not be resolved.
    pub const RCV_CTRL_007: &str = "CV-RCV-CTRL-007";
    /// Short-circuit condition pattern not recognized.
    pub const RCV_CTRL_008: &str = "CV-RCV-CTRL-008";
    /// Edge coverage incomplete; some CFG edge is unassigned.
    pub const RCV_CTRL_009: &str = "CV-RCV-CTRL-009";
    /// Region depth budget exhausted.
    pub const RCV_CTRL_010: &str = "CV-RCV-CTRL-010";
    /// Region count budget exhausted.
    pub const RCV_CTRL_011: &str = "CV-RCV-CTRL-011";

    // Exception structuring (JRX-M4-006)
    /// Protected region could not be associated with handlers.
    pub const RCV_EXC_001: &str = "CV-RCV-EXC-001";
    /// Handler ordering is approximate.
    pub const RCV_EXC_002: &str = "CV-RCV-EXC-002";
    /// `finally` cleanup merged only approximately.
    pub const RCV_EXC_003: &str = "CV-RCV-EXC-003";
    /// `finally` cleanup kept as explicit duplicated structure.
    pub const RCV_EXC_004: &str = "CV-RCV-EXC-004";
    /// `try`-with-resources pattern not recognized.
    pub const RCV_EXC_005: &str = "CV-RCV-EXC-005";
    /// Suppression semantics could not be proven.
    pub const RCV_EXC_006: &str = "CV-RCV-EXC-006";
    /// `synchronized` region not fully provable on all exits.
    pub const RCV_EXC_007: &str = "CV-RCV-EXC-007";
    /// Legacy `jsr`-based `finally` is unsupported.
    pub const RCV_EXC_008: &str = "CV-RCV-EXC-008";
    /// Exception variable binding is unresolved.
    pub const RCV_EXC_009: &str = "CV-RCV-EXC-009";
    /// Rethrow could not be distinguished from a wrapped throw.
    pub const RCV_EXC_010: &str = "CV-RCV-EXC-010";
    /// Handler region count budget exhausted.
    pub const RCV_EXC_011: &str = "CV-RCV-EXC-011";
    /// Exception structure validation failed.
    pub const RCV_EXC_012: &str = "CV-RCV-EXC-012";

    // Variable and scope recovery (JRX-M4-007)
    /// Variable identity could not be established.
    pub const RCV_VAR_001: &str = "CV-RCV-VAR-001";
    /// Slot lifetime ambiguity across regions.
    pub const RCV_VAR_002: &str = "CV-RCV-VAR-002";
    /// Variable name was synthesized deterministically.
    pub const RCV_VAR_003: &str = "CV-RCV-VAR-003";
    /// Variable name collision was resolved.
    pub const RCV_VAR_004: &str = "CV-RCV-VAR-004";
    /// Variable type remains unknown.
    pub const RCV_VAR_005: &str = "CV-RCV-VAR-005";
    /// Scope boundary is approximate.
    pub const RCV_VAR_006: &str = "CV-RCV-VAR-006";
    /// Declaration placement is approximate.
    pub const RCV_VAR_007: &str = "CV-RCV-VAR-007";
    /// Definite assignment could not be proven.
    pub const RCV_VAR_008: &str = "CV-RCV-VAR-008";
    /// Parameter name recovery degraded.
    pub const RCV_VAR_009: &str = "CV-RCV-VAR-009";
    /// Debug metadata conflicts with analysis facts.
    pub const RCV_VAR_010: &str = "CV-RCV-VAR-010";
    /// Variable is referenced outside any recoverable scope.
    pub const RCV_VAR_011: &str = "CV-RCV-VAR-011";

    // AST construction (JRX-M4-008)
    /// Semantic node cannot be represented in the AST.
    pub const RCV_AST_001: &str = "CV-RCV-AST-001";
    /// AST reference integrity violated.
    pub const RCV_AST_002: &str = "CV-RCV-AST-002";
    /// AST node budget exhausted.
    pub const RCV_AST_003: &str = "CV-RCV-AST-003";
    /// AST invariant violated.
    pub const RCV_AST_004: &str = "CV-RCV-AST-004";
    /// Feature is not legal for the selected target version.
    pub const RCV_AST_005: &str = "CV-RCV-AST-005";
    /// Scope binding could not be attached to a node.
    pub const RCV_AST_006: &str = "CV-RCV-AST-006";
    /// Provenance mapping is many-to-many constrained.
    pub const RCV_AST_007: &str = "CV-RCV-AST-007";

    // Source generation (JRX-M4-009)
    /// Source generation failed for one unit.
    pub const RCV_GEN_001: &str = "CV-RCV-GEN-001";
    /// Output line budget exhausted.
    pub const RCV_GEN_002: &str = "CV-RCV-GEN-002";
    /// Import resolution degraded (wildcard or qualification).
    pub const RCV_GEN_003: &str = "CV-RCV-GEN-003";
    /// Naming collision in generated source.
    pub const RCV_GEN_004: &str = "CV-RCV-GEN-004";
    /// Partial generation policy applied to a failed member.
    pub const RCV_GEN_005: &str = "CV-RCV-GEN-005";
    /// Target version gate applied; syntax degraded.
    pub const RCV_GEN_006: &str = "CV-RCV-GEN-006";
    /// Generated source mapping entry is missing.
    pub const RCV_GEN_007: &str = "CV-RCV-GEN-007";

    // Quality assessment (JRX-M4-010)
    /// Quality dimension could not be evaluated.
    pub const RCV_QUAL_001: &str = "CV-RCV-QUAL-001";
    /// Semantic gate violation (proven semantic error).
    pub const RCV_QUAL_002: &str = "CV-RCV-QUAL-002";
    /// Quality evidence is incomplete.
    pub const RCV_QUAL_003: &str = "CV-RCV-QUAL-003";
    /// Structural fidelity below the accepted threshold.
    pub const RCV_QUAL_004: &str = "CV-RCV-QUAL-004";
    /// Compilability verification failed or is unavailable.
    pub const RCV_QUAL_005: &str = "CV-RCV-QUAL-005";

    // Orchestration (JRX-M4-011)
    /// Recovery stage dependency is not satisfied.
    pub const RCV_ORCH_001: &str = "CV-RCV-ORCH-001";
    /// Result aggregation rule violated.
    pub const RCV_ORCH_002: &str = "CV-RCV-ORCH-002";
    /// Single-method failure isolated from the class result.
    pub const RCV_ORCH_003: &str = "CV-RCV-ORCH-003";
    /// Request scope has nothing to recover.
    pub const RCV_ORCH_004: &str = "CV-RCV-ORCH-004";
    /// Task state transition is illegal.
    pub const RCV_ORCH_005: &str = "CV-RCV-ORCH-005";
    /// Non-Complete class result carried no stage finding; the aggregation
    /// cites the approximation itself (§15.2: a status is never silent).
    pub const RCV_ORCH_006: &str = "CV-RCV-ORCH-006";

    // Resources (frozen plan decision 5)
    /// Recovery resource budget exhausted (Partial preserved).
    pub const RCV_RES_001: &str = "CV-RCV-RES-001";

    // Cancellation
    /// Recovery cancelled at a stage boundary.
    pub const RCV_CAN_001: &str = "CV-RCV-CAN-001";

    // Internal
    /// Internal consistency error (must never fire).
    pub const RCV_INT_001: &str = "CV-RCV-INT-001";

    // Semantic model consistency (JRX-M4-002 §15, not a pipeline stage)
    /// Identity integrity violated.
    pub const RCV_MDL_001: &str = "CV-RCV-MDL-001";
    /// Type integrity violated.
    pub const RCV_MDL_002: &str = "CV-RCV-MDL-002";
    /// Declaration integrity violated.
    pub const RCV_MDL_003: &str = "CV-RCV-MDL-003";
    /// Expression integrity violated.
    pub const RCV_MDL_004: &str = "CV-RCV-MDL-004";
    /// Statement integrity violated.
    pub const RCV_MDL_005: &str = "CV-RCV-MDL-005";
    /// Scope integrity violated.
    pub const RCV_MDL_006: &str = "CV-RCV-MDL-006";
    /// Control integrity violated.
    pub const RCV_MDL_007: &str = "CV-RCV-MDL-007";
    /// Provenance information missing.
    pub const RCV_MDL_008: &str = "CV-RCV-MDL-008";
    /// Uncertainty is not propagated.
    pub const RCV_MDL_009: &str = "CV-RCV-MDL-009";
}

/// Recovery pipeline stage owning a diagnostic (JRX-M4-011 §17.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum RecoveryStage {
    /// R0/R1 input validation and semantic preparation.
    Adapt,
    /// R2 expression recovery.
    Expression,
    /// R3 statement recovery.
    Statement,
    /// R4 control-flow structuring.
    ControlFlow,
    /// R5 exception structuring.
    Exception,
    /// R6 variable and scope recovery.
    Variable,
    /// R7 AST construction.
    Ast,
    /// R9 source generation.
    Generation,
    /// R10 quality assessment.
    Quality,
    /// Orchestration and aggregation.
    Orchestration,
    /// Cancellation handling.
    Cancellation,
}

impl RecoveryStage {
    /// Stable lowercase stage name for diagnostic context.
    pub fn name(self) -> &'static str {
        match self {
            Self::Adapt => "adapt",
            Self::Expression => "expr",
            Self::Statement => "stmt",
            Self::ControlFlow => "ctrl",
            Self::Exception => "exc",
            Self::Variable => "var",
            Self::Ast => "ast",
            Self::Generation => "gen",
            Self::Quality => "qual",
            Self::Orchestration => "orch",
            Self::Cancellation => "can",
        }
    }

    /// Every stage, in pipeline order.
    pub fn all() -> [Self; 11] {
        [
            Self::Adapt,
            Self::Expression,
            Self::Statement,
            Self::ControlFlow,
            Self::Exception,
            Self::Variable,
            Self::Ast,
            Self::Generation,
            Self::Quality,
            Self::Orchestration,
            Self::Cancellation,
        ]
    }

    /// Pipeline rank of the stage (R0 adaptation first).
    pub fn order(self) -> u8 {
        match self {
            Self::Adapt => 0,
            Self::Expression => 1,
            Self::Statement => 2,
            Self::ControlFlow => 3,
            Self::Exception => 4,
            Self::Variable => 5,
            Self::Ast => 6,
            Self::Generation => 7,
            Self::Quality => 8,
            Self::Orchestration => 9,
            Self::Cancellation => 10,
        }
    }
}

/// One structured recovery finding (JRX-M4-011 §17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryDiagnostic {
    /// Severity, reusing the unified class-file scale.
    pub severity: DiagnosticSeverity,
    /// Stable code (`CV-RCV-*`, or an upstream code when translated).
    pub code: String,
    /// Stage that produced the finding.
    pub stage: RecoveryStage,
    /// Human-readable description.
    pub message: String,
    /// Method label `Class.name:descriptor`, when method-scoped.
    pub method: Option<String>,
    /// AST node identifier, when node-scoped.
    pub ast_node: Option<String>,
    /// Bytecode offset of the originating instruction.
    pub bytecode_offset: Option<u32>,
    /// Status the finding was produced under, for state audits.
    pub status: Option<RecoveryStatus>,
    /// Upstream code preserved verbatim when this is a translation.
    pub source_code: Option<String>,
}

impl RecoveryDiagnostic {
    /// Creates an error-severity finding for a stage.
    pub fn new(stage: RecoveryStage, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Error,
            code: code.into(),
            stage,
            message: message.into(),
            method: None,
            ast_node: None,
            bytecode_offset: None,
            status: None,
            source_code: None,
        }
    }

    /// Creates a warning-severity finding (partial or approximate result).
    pub fn warning(
        stage: RecoveryStage,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: DiagnosticSeverity::Warning,
            ..Self::new(stage, code, message)
        }
    }

    /// Creates an informational finding (policy applied, nothing wrong).
    pub fn info(stage: RecoveryStage, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            severity: DiagnosticSeverity::Info,
            ..Self::new(stage, code, message)
        }
    }

    /// Creates an informational finding recording a status transition.
    pub fn informational(
        status: RecoveryStatus,
        stage: RecoveryStage,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status: Some(status),
            ..Self::info(stage, code, message)
        }
    }

    /// Attaches the owning method label.
    #[must_use]
    pub fn with_method(mut self, method: impl Into<String>) -> Self {
        self.method = Some(method.into());
        self
    }

    /// Attaches an AST node identifier.
    #[must_use]
    pub fn with_ast_node(mut self, node: impl Into<String>) -> Self {
        self.ast_node = Some(node.into());
        self
    }

    /// Attaches a bytecode offset.
    #[must_use]
    pub fn with_bytecode_offset(mut self, offset: u32) -> Self {
        self.bytecode_offset = Some(offset);
        self
    }

    /// Overrides the severity (kept separate from the code semantics).
    #[must_use]
    pub fn with_severity(mut self, severity: DiagnosticSeverity) -> Self {
        self.severity = severity;
        self
    }

    /// Preserves an upstream code verbatim when this finding is a
    /// translation of an M1/M2/M3 diagnostic (contract §8: M4 must not
    /// redefine the meaning of upstream codes).
    #[must_use]
    pub fn with_source_code(mut self, code: impl Into<String>) -> Self {
        self.source_code = Some(code.into());
        self
    }

    /// Whether this finding blocks a `Complete` result.
    pub fn is_blocking(&self) -> bool {
        matches!(
            self.severity,
            DiagnosticSeverity::Fatal | DiagnosticSeverity::Error
        )
    }
}

/// Location context builder for stage diagnostics (mirrors the
/// `AnalysisDiagnosticContext` shape of contract §8).
///
/// There is no `Default`: a diagnostic without an explicit stage would
/// silently attribute findings to whichever stage happens to be the
/// enum's first variant.
#[derive(Debug, Clone)]
pub struct RecoveryDiagnosticContext<'a> {
    /// Stage producing the finding.
    pub stage: RecoveryStage,
    /// Method label.
    pub method: Option<&'a str>,
    /// Bytecode offset of the instruction involved.
    pub bytecode_offset: Option<u32>,
    /// AST or semantic node identifier involved.
    pub node_id: Option<&'a str>,
}

impl RecoveryDiagnosticContext<'_> {
    /// Builds a diagnostic carrying this location context.
    pub fn build(
        &self,
        severity: DiagnosticSeverity,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> RecoveryDiagnostic {
        let diagnostic = RecoveryDiagnostic::new(self.stage, code, message);
        let diagnostic = RecoveryDiagnostic {
            severity,
            ..diagnostic
        };
        let diagnostic = match self.method {
            Some(method) => diagnostic.with_method(method),
            None => diagnostic,
        };
        let diagnostic = match self.node_id {
            Some(node) => diagnostic.with_ast_node(node),
            None => diagnostic,
        };
        match self.bytecode_offset {
            Some(offset) => diagnostic.with_bytecode_offset(offset),
            None => diagnostic,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_names_and_orders_are_stable() {
        assert_eq!(RecoveryStage::Adapt.name(), "adapt");
        assert_eq!(RecoveryStage::ControlFlow.name(), "ctrl");
        assert_eq!(RecoveryStage::Cancellation.name(), "can");
        assert!(
            RecoveryStage::all()
                .windows(2)
                .all(|w| w[0].order() < w[1].order())
        );
        assert_eq!(RecoveryStage::all().len(), 11);
    }

    #[test]
    fn codes_are_unique_and_prefixed() {
        let table = [
            codes::RCV_ADAPT_001,
            codes::RCV_ADAPT_008,
            codes::RCV_EXPR_001,
            codes::RCV_EXPR_010,
            codes::RCV_STMT_001,
            codes::RCV_STMT_008,
            codes::RCV_CTRL_001,
            codes::RCV_CTRL_011,
            codes::RCV_EXC_001,
            codes::RCV_EXC_012,
            codes::RCV_VAR_001,
            codes::RCV_VAR_011,
            codes::RCV_AST_001,
            codes::RCV_AST_007,
            codes::RCV_GEN_001,
            codes::RCV_GEN_007,
            codes::RCV_QUAL_001,
            codes::RCV_QUAL_005,
            codes::RCV_ORCH_001,
            codes::RCV_ORCH_005,
            codes::RCV_ORCH_006,
            codes::RCV_RES_001,
            codes::RCV_CAN_001,
            codes::RCV_INT_001,
            codes::RCV_MDL_001,
            codes::RCV_MDL_009,
        ];
        for code in table {
            assert!(
                code.starts_with("CV-RCV-"),
                "recovery codes must use the CV-RCV prefix: {code}"
            );
        }
        let mut sorted = table.to_vec();
        sorted.sort_unstable();
        let before = sorted.len();
        sorted.dedup();
        assert_eq!(before, sorted.len(), "diagnostic codes must be unique");
    }

    #[test]
    fn severity_presets() {
        let stage = RecoveryStage::Expression;
        assert_eq!(
            RecoveryDiagnostic::new(stage, codes::RCV_EXPR_001, "e").severity,
            DiagnosticSeverity::Error
        );
        assert_eq!(
            RecoveryDiagnostic::warning(stage, codes::RCV_EXPR_002, "e").severity,
            DiagnosticSeverity::Warning
        );
        assert_eq!(
            RecoveryDiagnostic::info(stage, codes::RCV_EXPR_005, "e").severity,
            DiagnosticSeverity::Info
        );
        assert!(RecoveryDiagnostic::new(stage, codes::RCV_EXPR_001, "e").is_blocking());
        assert!(!RecoveryDiagnostic::info(stage, codes::RCV_EXPR_005, "e").is_blocking());
    }

    #[test]
    fn context_attaches_location() {
        let context = RecoveryDiagnosticContext {
            stage: RecoveryStage::Statement,
            method: Some("Test.m:()V"),
            bytecode_offset: Some(17),
            node_id: Some("stmt:Test.m:()V@12#0"),
        };
        let diagnostic = context.build(
            DiagnosticSeverity::Warning,
            codes::RCV_STMT_002,
            "order not established",
        );
        assert_eq!(diagnostic.method.as_deref(), Some("Test.m:()V"));
        assert_eq!(diagnostic.bytecode_offset, Some(17));
        assert_eq!(diagnostic.stage, RecoveryStage::Statement);
        assert_eq!(diagnostic.severity, DiagnosticSeverity::Warning);
    }

    #[test]
    fn informational_records_status() {
        let diagnostic = RecoveryDiagnostic::informational(
            RecoveryStatus::Cancelled,
            RecoveryStage::Cancellation,
            codes::RCV_CAN_001,
            "cancelled",
        );
        assert_eq!(diagnostic.status, Some(RecoveryStatus::Cancelled));
        assert_eq!(diagnostic.code, "CV-RCV-CAN-001");
    }
}
