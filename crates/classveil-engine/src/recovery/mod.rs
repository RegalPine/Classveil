//! Java Source Recovery subsystem (JRX-M4-001).
//!
//! Turns the frozen M1 class model, M2 semantic contract and M3 analysis
//! artifacts into Java language semantics and, finally, Java source text.
//! Recovery never re-parses bytecode, never re-verifies frames and never
//! executes the target program or its bootstrap methods (JRX-M4-001 §4,
//! §18; docs/engineering/m3-m4-contract.md §9).
//!
//! Pipeline (JRX-M4-001 §8.1): R0 input validation, R1 semantic
//! preparation, R2 expressions, R3 statements, R4 control-flow
//! structuring, R5 exception structuring, R6 variables and scopes,
//! R7 AST construction, R8 AST validation, R9 source generation,
//! R10 quality assessment. Each stage publishes an explicit artifact;
//! no shared mutable state crosses a stage boundary (§8.3).
//!
//! Module map (frozen plan decision 1; later commits fill the modules):
//!
//! | module | specification | commit |
//! |---|---|---|
//! | [`model`] | JRX-M4-002 Java Semantic Model | M4-A |
//! | [`adapter`] | JRX-M4-002 §13 M3 → semantic model mapping | M4-A |
//! | [`expression`] | JRX-M4-003 | M4-B |
//! | [`statement`] | JRX-M4-004 | M4-C |
//! | `control_flow` | JRX-M4-005 | M4-D |
//! | `exception` | JRX-M4-006 | M4-E |
//! | `variable` | JRX-M4-007 | M4-F |
//! | `ast` | JRX-M4-008 | M4-G |
//! | `generator` | JRX-M4-009 | M4-H |
//! | `quality` | JRX-M4-010 | M4-I |
//! | `orchestration` | JRX-M4-011 | M4-J |

pub mod adapter;
pub mod ast;
pub mod control_flow;
pub mod diagnostics;
pub mod error;
pub mod exception;
pub mod expression;
pub mod generator;
pub mod limits;
pub mod model;
pub mod orchestration;
pub mod quality;
pub mod statement;
pub mod variable;

use serde::Serialize;

pub use diagnostics::{RecoveryDiagnostic, RecoveryDiagnosticContext, RecoveryStage, codes};
pub use error::RecoveryError;
pub use limits::{RecoveryBudget, RecoveryLimits, RecoveryStatistics};
pub use model::{
    JavaSemanticModel, SemanticModelStatus, SemanticNodeStatus, SemanticUncertainty,
    UncertaintyReason,
};

use crate::classfile::diagnostics::ClassDiagnostic;

/// Recovery capability status (JRX-M4-001 §9.2).
///
/// Distinct from [`crate::analysis::AnalysisStatus`]: recovery adds
/// `Approximate` (result relies on reasonable inference) and
/// `Cancelled`, and has no `Unknown`/`Skipped` — missing evidence is
/// expressed locally as `SemanticUncertainty` instead of a stage status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum RecoveryStatus {
    /// Recovery completed within the declared support scope.
    Complete,
    /// Only part of the structure was recovered.
    Partial,
    /// Result depends on inference; it is not an exact restoration.
    Approximate,
    /// Input involves language structures that are not supported.
    Unsupported,
    /// The recovery run itself failed.
    Failed,
    /// The task was cancelled; downstream stages stop (JRX-M4-001 §8.4).
    Cancelled,
}

impl RecoveryStatus {
    /// Aggregation rank, frozen plan decision 2:
    /// Failed > Unsupported > Partial > Approximate > Complete.
    ///
    /// `Cancelled` ranks between `Partial` and `Unsupported` so a
    /// cancellation is never laundered by other stage statuses, while a
    /// genuine capability gap or failure still dominates it.
    fn rank(self) -> u8 {
        match self {
            Self::Complete => 0,
            Self::Approximate => 1,
            Self::Partial => 2,
            Self::Cancelled => 3,
            Self::Unsupported => 4,
            Self::Failed => 5,
        }
    }

    /// Aggregates stage statuses (JRX-M4-001 §8.4, §9.3).
    ///
    /// An empty iteration yields `Unsupported`: with no executed stage
    /// there is no evidence of any recovered capability. Partial and
    /// Approximate results are never laundered into `Complete`.
    pub fn aggregate(statuses: impl IntoIterator<Item = Self>) -> Self {
        statuses
            .into_iter()
            .max_by_key(|status| status.rank())
            .unwrap_or(Self::Unsupported)
    }

    /// Whether downstream stages may consume the artifact at all.
    ///
    /// `Complete`, `Approximate` and `Partial` artifacts stay usable
    /// (with annotations); `Unsupported`, `Failed` and `Cancelled` stop
    /// the dependent work (JRX-M4-001 §8.4).
    pub fn is_consumable(self) -> bool {
        matches!(self, Self::Complete | Self::Approximate | Self::Partial)
    }

    /// Maps the M3 analysis status space into the recovery status space
    /// (frozen plan decision 4, contract §2).
    ///
    /// `Unknown` collapses to `Partial` because recovery expresses
    /// missing evidence through `SemanticUncertainty`, not a status;
    /// `Skipped` means "not executed" and therefore no capability.
    pub fn from_analysis(status: crate::analysis::AnalysisStatus) -> Self {
        use crate::analysis::AnalysisStatus as A;
        match status {
            A::Complete => Self::Complete,
            A::Partial | A::Unknown => Self::Partial,
            A::Unsupported => Self::Unsupported,
            A::Failed => Self::Failed,
            A::Skipped => Self::Unsupported,
        }
    }
}

/// Unified outcome of one recovery stage (JRX-M4-001 §9, §19).
///
/// The invariant enforced by the constructors: a non-`Complete` outcome
/// always carries at least one diagnostic, and `result` is absent only
/// when no consistent artifact remains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RecoveryOutcome<T> {
    /// Aggregate status of this outcome.
    pub status: RecoveryStatus,
    /// The produced artifact, absent when nothing consistent remains.
    pub result: Option<T>,
    /// Structured findings (never empty on non-Complete).
    pub diagnostics: Vec<RecoveryDiagnostic>,
    /// Resource and shape statistics.
    pub statistics: RecoveryStatistics,
}

impl<T> RecoveryOutcome<T> {
    /// A complete outcome carrying its result.
    pub fn complete(result: T, statistics: RecoveryStatistics) -> Self {
        Self {
            status: RecoveryStatus::Complete,
            result: Some(result),
            diagnostics: Vec::new(),
            statistics,
        }
    }

    /// A partial outcome keeping the consistent prefix of results.
    pub fn partial(result: T, reason: RecoveryDiagnostic, statistics: RecoveryStatistics) -> Self {
        Self::with_status(
            RecoveryStatus::Partial,
            Some(result),
            vec![reason],
            statistics,
        )
    }

    /// An approximate outcome: usable but inference-based.
    pub fn approximate(
        result: T,
        reason: RecoveryDiagnostic,
        statistics: RecoveryStatistics,
    ) -> Self {
        Self::with_status(
            RecoveryStatus::Approximate,
            Some(result),
            vec![reason],
            statistics,
        )
    }

    /// An outcome carrying an artifact plus attached findings.
    pub fn with_status(
        status: RecoveryStatus,
        result: Option<T>,
        diagnostics: Vec<RecoveryDiagnostic>,
        statistics: RecoveryStatistics,
    ) -> Self {
        Self {
            status,
            result,
            diagnostics,
            statistics,
        }
    }

    /// A capability boundary: the artifact is not produced at all.
    pub fn unsupported(reason: RecoveryDiagnostic, statistics: RecoveryStatistics) -> Self {
        Self::with_status(RecoveryStatus::Unsupported, None, vec![reason], statistics)
    }

    /// A failed stage, keeping any consistent partial artifact.
    pub fn failed(reason: RecoveryDiagnostic, statistics: RecoveryStatistics) -> Self {
        Self::with_status(RecoveryStatus::Failed, None, vec![reason], statistics)
    }

    /// A cancellation stop (JRX-M4-011: cancelled is not failed).
    pub fn cancelled(statistics: RecoveryStatistics) -> Self {
        let diagnostic = RecoveryDiagnostic::informational(
            RecoveryStatus::Cancelled,
            RecoveryStage::Cancellation,
            codes::RCV_CAN_001,
            "recovery cancelled at stage boundary; partial results preserved",
        );
        Self::with_status(
            RecoveryStatus::Cancelled,
            None,
            vec![diagnostic],
            statistics,
        )
    }

    /// Maps the carried artifact, preserving status and findings.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> RecoveryOutcome<U> {
        RecoveryOutcome {
            status: self.status,
            result: self.result.map(f),
            diagnostics: self.diagnostics,
            statistics: self.statistics,
        }
    }

    /// Adds findings without changing status or artifact.
    pub fn extend_diagnostics(&mut self, extra: impl IntoIterator<Item = RecoveryDiagnostic>) {
        self.diagnostics.extend(extra);
    }

    /// Downgrades to at most `status`, keeping findings and artifact
    /// (JRX-M4-001 §9.3: upstream partiality must stay visible).
    pub fn degrade_to(&mut self, status: RecoveryStatus) {
        if status.rank() > self.status.rank() {
            self.status = status;
        }
    }
}

/// Translates an M1/M2/M3 [`ClassDiagnostic`] into the recovery track
/// (JRX-M4-011 §17: user-facing messages keep referencing existing
/// `CV-ANL-*` / `CV-VAL-*` codes and never re-define their semantics).
pub fn translate_diagnostic(
    stage: RecoveryStage,
    diagnostic: &ClassDiagnostic,
) -> RecoveryDiagnostic {
    let message = match diagnostic.context.as_deref() {
        Some(context) => format!("{} [{context}]", diagnostic.message),
        None => diagnostic.message.clone(),
    };
    let mut translated = RecoveryDiagnostic::new(stage, diagnostic.code.clone(), message)
        .with_severity(diagnostic.severity);
    translated.method = None;
    translated.bytecode_offset = diagnostic.code_offset;
    translated.source_code = Some(diagnostic.code.clone());
    translated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::AnalysisStatus;
    use crate::classfile::diagnostics::DiagnosticSeverity;

    #[test]
    fn aggregation_follows_frozen_priority() {
        use RecoveryStatus::*;
        assert_eq!(
            RecoveryStatus::aggregate([Complete, Approximate, Partial]),
            Partial
        );
        assert_eq!(
            RecoveryStatus::aggregate([Partial, Unsupported, Complete]),
            Unsupported
        );
        assert_eq!(
            RecoveryStatus::aggregate([Approximate, Complete]),
            Approximate
        );
        assert_eq!(
            RecoveryStatus::aggregate([Complete, Failed, Unsupported]),
            Failed
        );
        assert_eq!(RecoveryStatus::aggregate([Complete, Cancelled]), Cancelled);
        assert_eq!(
            RecoveryStatus::aggregate([Cancelled, Unsupported]),
            Unsupported
        );
        assert_eq!(RecoveryStatus::aggregate([]), Unsupported);
    }

    #[test]
    fn analysis_status_maps_per_frozen_decision() {
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Complete),
            RecoveryStatus::Complete
        );
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Partial),
            RecoveryStatus::Partial
        );
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Unknown),
            RecoveryStatus::Partial
        );
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Unsupported),
            RecoveryStatus::Unsupported
        );
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Failed),
            RecoveryStatus::Failed
        );
        assert_eq!(
            RecoveryStatus::from_analysis(AnalysisStatus::Skipped),
            RecoveryStatus::Unsupported
        );
    }

    #[test]
    fn consumable_rule() {
        assert!(RecoveryStatus::Complete.is_consumable());
        assert!(RecoveryStatus::Approximate.is_consumable());
        assert!(RecoveryStatus::Partial.is_consumable());
        assert!(!RecoveryStatus::Unsupported.is_consumable());
        assert!(!RecoveryStatus::Failed.is_consumable());
        assert!(!RecoveryStatus::Cancelled.is_consumable());
    }

    #[test]
    fn non_complete_outcome_carries_diagnostics() {
        let outcome = RecoveryOutcome::partial(
            7u32,
            RecoveryDiagnostic::new(RecoveryStage::Expression, "CV-RCV-EXPR-001", "gap"),
            RecoveryStatistics::default(),
        );
        assert_eq!(outcome.status, RecoveryStatus::Partial);
        assert_eq!(outcome.result, Some(7));
        assert_eq!(outcome.diagnostics.len(), 1);
    }

    #[test]
    fn cancelled_outcome_is_not_failed() {
        let outcome: RecoveryOutcome<u32> =
            RecoveryOutcome::cancelled(RecoveryStatistics::default());
        assert_eq!(outcome.status, RecoveryStatus::Cancelled);
        assert_eq!(outcome.diagnostics[0].code, "CV-RCV-CAN-001");
        assert_eq!(outcome.diagnostics[0].stage, RecoveryStage::Cancellation);
    }

    #[test]
    fn map_preserves_status_and_findings() {
        let outcome = RecoveryOutcome::partial(
            2u32,
            RecoveryDiagnostic::new(RecoveryStage::Statement, "CV-RCV-STMT-001", "gap"),
            RecoveryStatistics::default(),
        );
        let mapped = outcome.map(|v| v * 10);
        assert_eq!(mapped.status, RecoveryStatus::Partial);
        assert_eq!(mapped.result, Some(20));
        assert_eq!(mapped.diagnostics.len(), 1);
    }

    #[test]
    fn degrade_never_upgrades() {
        let mut outcome = RecoveryOutcome::complete(1u32, RecoveryStatistics::default());
        outcome.degrade_to(RecoveryStatus::Approximate);
        assert_eq!(outcome.status, RecoveryStatus::Approximate);
        outcome.degrade_to(RecoveryStatus::Complete);
        assert_eq!(outcome.status, RecoveryStatus::Approximate);
        outcome.degrade_to(RecoveryStatus::Failed);
        assert_eq!(outcome.status, RecoveryStatus::Failed);
    }

    #[test]
    fn translation_keeps_upstream_code() {
        let source = ClassDiagnostic::new(DiagnosticSeverity::Warning, "CV-ANL-RES-001", "budget");
        let translated = translate_diagnostic(RecoveryStage::Adapt, &source);
        assert_eq!(translated.code, "CV-ANL-RES-001");
        assert_eq!(translated.source_code.as_deref(), Some("CV-ANL-RES-001"));
        assert_eq!(translated.stage, RecoveryStage::Adapt);
        assert_eq!(translated.severity, DiagnosticSeverity::Warning);
    }
}
