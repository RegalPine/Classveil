//! IR & Analysis subsystem (JRX-M3-001).
//!
//! Builds method-level control flow graphs, dominance and loop facts,
//! a traceable stackless IR lifted from bytecode, SSA with phi nodes,
//! def-use chains, a generic data-flow framework, JVM verification type
//! propagation and an orchestration facade on top of them.
//!
//! M3 consumes the M1 bytecode model and the M2 frozen semantic contract
//! only (JRX-M3-PLAN-001 §6.1, docs/engineering/m2-m3-contract.md): it
//! never re-defines parsing, verification types, frame states or stack
//! effects, never executes target code and never repairs upstream errors.
//! Analysis outcomes always distinguish Complete / Partial / Unsupported /
//! Unknown / Failed / Skipped (JRX-M3-001 §9).

pub mod cfg;
pub mod cfg_builder;
pub mod dataflow;
pub mod defuse;
pub mod diagnostics;
pub mod dominance;
pub mod error;
pub mod ir;
pub mod lifting;
pub mod limits;
pub mod loop_;
pub mod orchestration;
pub mod ssa;
pub mod type_analysis;

use serde::Serialize;

pub use cfg::ControlFlowGraph;
pub use cfg_builder::build_cfg;
pub use diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
pub use dominance::{
    DominanceInfo, DominatorTree, PostDominatorTree, compute_dominance, compute_post_dominance,
};
pub use error::AnalysisError;
pub use ir::{
    IrBlock, IrOperation, IrTerminator, IrValue, Lifted, MethodIR, SourceMapping, ValueId,
};
pub use lifting::lift_method;
pub use limits::{AnalysisBudget, AnalysisLimits, CancellationToken};

/// Unified analysis result status (JRX-M3-001 §9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum AnalysisStatus {
    /// Analysis completed within the declared scope.
    Complete,
    /// Some results are usable but parts did not complete.
    Partial,
    /// Input contains semantics the implementation does not support.
    Unsupported,
    /// Evidence is insufficient to reach a conclusion.
    Unknown,
    /// The analysis run itself failed.
    Failed,
    /// Analysis was not executed per policy.
    Skipped,
}

impl AnalysisStatus {
    /// Aggregation rank: higher wins. Frozen plan decision 2:
    /// Failed > Unsupported > Partial > Unknown > Complete > Skipped.
    fn rank(self) -> u8 {
        match self {
            Self::Skipped => 0,
            Self::Complete => 1,
            Self::Unknown => 2,
            Self::Partial => 3,
            Self::Unsupported => 4,
            Self::Failed => 5,
        }
    }

    /// Aggregates per-stage statuses (JRX-M3-001 §9.2). An empty
    /// iteration yields `Skipped`; partial results are never laundered
    /// into `Complete`.
    pub fn aggregate(statuses: impl IntoIterator<Item = Self>) -> Self {
        statuses
            .into_iter()
            .max_by_key(|status| status.rank())
            .unwrap_or(Self::Skipped)
    }
}

/// Per-analysis statistics for diagnostics and budgets (JRX-M3-001 §9.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AnalysisStatistics {
    /// Basic blocks produced or touched.
    pub blocks: u32,
    /// CFG edges produced or touched.
    pub edges: u32,
    /// SSA values produced.
    pub ssa_values: u32,
    /// Fixed-point iterations executed.
    pub iterations: u32,
    /// Bytes charged to the analysis allocation budget.
    pub charged_bytes: u64,
}

/// Unified analysis outcome wrapper (JRX-M3-001 §9.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnalysisOutcome<T> {
    /// Aggregate status of this outcome.
    pub status: AnalysisStatus,
    /// The produced artifact, absent when nothing consistent remains.
    pub result: Option<T>,
    /// Structured findings (never empty on Partial/Failed).
    pub diagnostics: Vec<crate::classfile::diagnostics::ClassDiagnostic>,
    /// Resource and shape statistics.
    pub statistics: AnalysisStatistics,
}

impl<T> AnalysisOutcome<T> {
    /// A complete outcome carrying its result.
    pub fn complete(result: T, statistics: AnalysisStatistics) -> Self {
        Self {
            status: AnalysisStatus::Complete,
            result: Some(result),
            diagnostics: Vec::new(),
            statistics,
        }
    }

    /// A partial outcome keeping the consistent prefix of results.
    pub fn partial(
        result: T,
        reason: crate::classfile::diagnostics::ClassDiagnostic,
        statistics: AnalysisStatistics,
    ) -> Self {
        Self {
            status: AnalysisStatus::Partial,
            result: Some(result),
            diagnostics: vec![reason],
            statistics,
        }
    }

    /// An outcome carrying results plus attached findings.
    pub fn with_status(
        status: AnalysisStatus,
        result: Option<T>,
        diagnostics: Vec<crate::classfile::diagnostics::ClassDiagnostic>,
        statistics: AnalysisStatistics,
    ) -> Self {
        Self {
            status,
            result,
            diagnostics,
            statistics,
        }
    }

    /// Maps the carried result, preserving status and findings.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> AnalysisOutcome<U> {
        AnalysisOutcome {
            status: self.status,
            result: self.result.map(f),
            diagnostics: self.diagnostics,
            statistics: self.statistics,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregation_follows_frozen_priority() {
        use AnalysisStatus::*;
        assert_eq!(
            AnalysisStatus::aggregate([Complete, Partial, Unknown]),
            Partial
        );
        assert_eq!(
            AnalysisStatus::aggregate([Partial, Unsupported, Complete]),
            Unsupported
        );
        assert_eq!(
            AnalysisStatus::aggregate([Unknown, Unsupported, Skipped]),
            Unsupported
        );
        assert_eq!(
            AnalysisStatus::aggregate([Complete, Failed, Unsupported]),
            Failed
        );
        assert_eq!(AnalysisStatus::aggregate([Complete, Skipped]), Complete);
        assert_eq!(AnalysisStatus::aggregate([]), Skipped);
    }

    #[test]
    fn partial_outcome_keeps_result_and_reason() {
        let outcome = AnalysisOutcome::partial(
            7u32,
            crate::classfile::diagnostics::ClassDiagnostic::new(
                crate::classfile::diagnostics::DiagnosticSeverity::Warning,
                codes::ANL_RES_001,
                "budget exhausted",
            ),
            AnalysisStatistics::default(),
        );
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        assert_eq!(outcome.result, Some(7));
        assert_eq!(outcome.diagnostics.len(), 1);
    }

    #[test]
    fn map_preserves_status() {
        let outcome: AnalysisOutcome<u32> =
            AnalysisOutcome::complete(2, AnalysisStatistics::default());
        let mapped = outcome.map(|v| v * 10);
        assert_eq!(mapped.status, AnalysisStatus::Complete);
        assert_eq!(mapped.result, Some(20));
    }
}
