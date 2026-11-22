//! Analysis diagnostics (JRX-M3-001 §13).
//!
//! Reuses the unified [`ClassDiagnostic`] model; analysis findings add
//! method / block / bytecode-offset / stage location context. Codes
//! follow the frozen `CV-ANL-*` table registered in
//! `docs/engineering/error-codes.md`, grouped by the JRX-M3-001 §13.1
//! error categories.

use crate::classfile::diagnostics::{ClassDiagnostic, DiagnosticSeverity};

/// Stable analysis diagnostic codes (JRX-M3-001 §13.1 categories).
pub mod codes {
    // Control flow graph
    /// Invalid control flow target (not an instruction boundary).
    pub const ANL_CFG_001: &str = "CV-ANL-CFG-001";
    /// Block partitioning invariant violated.
    pub const ANL_CFG_002: &str = "CV-ANL-CFG-002";
    /// Handler region invariant violated.
    pub const ANL_CFG_003: &str = "CV-ANL-CFG-003";
    /// Exceptional edge construction failed.
    pub const ANL_CFG_004: &str = "CV-ANL-CFG-004";

    // Dominance
    /// Dominance invariant violated.
    pub const ANL_DOM_001: &str = "CV-ANL-DOM-001";
    /// Post-dominance undecidable (no normal exit).
    pub const ANL_DOM_002: &str = "CV-ANL-DOM-002";

    // Loop analysis
    /// Irreducible control flow detected.
    pub const ANL_LOOP_001: &str = "CV-ANL-LOOP-001";
    /// Loop structure invariant violated.
    pub const ANL_LOOP_002: &str = "CV-ANL-LOOP-002";

    // Method IR
    /// IR structure invalid (dangling reference or bad shape).
    pub const ANL_IR_001: &str = "CV-ANL-IR-001";

    // Bytecode lifting
    /// Instruction cannot be lifted safely.
    pub const ANL_LIFT_001: &str = "CV-ANL-LIFT-001";
    /// Semantics unsupported for lifting (e.g. jsr/ret).
    pub const ANL_LIFT_002: &str = "CV-ANL-LIFT-002";

    // SSA
    /// SSA construction failed.
    pub const ANL_SSA_001: &str = "CV-ANL-SSA-001";
    /// Phi placement invariant violated.
    pub const ANL_SSA_002: &str = "CV-ANL-SSA-002";

    // Def-use
    /// Def-use chain invariant violated.
    pub const ANL_DEFUSE_001: &str = "CV-ANL-DEFUSE-001";

    // Data flow
    /// Fixed-point analysis did not converge within budget.
    pub const ANL_DF_001: &str = "CV-ANL-DF-001";
    /// Lattice operation constraint violated.
    pub const ANL_DF_002: &str = "CV-ANL-DF-002";

    // Type analysis
    /// Type information cannot be propagated reliably.
    pub const ANL_TYPE_001: &str = "CV-ANL-TYPE-001";
    /// Type conclusion below exact confidence.
    pub const ANL_TYPE_002: &str = "CV-ANL-TYPE-002";

    // Orchestration
    /// Stage failed; downstream stages isolated.
    pub const ANL_ORCH_001: &str = "CV-ANL-ORCH-001";
    /// Stage dependency misorder.
    pub const ANL_ORCH_002: &str = "CV-ANL-ORCH-002";

    // Resources
    /// Analysis resource budget exhausted (Partial preserved).
    pub const ANL_RES_001: &str = "CV-ANL-RES-001";

    // Cancellation
    /// Analysis cancelled at a stage boundary.
    pub const ANL_CAN_001: &str = "CV-ANL-CANCEL-001";

    // Internal
    /// Internal consistency error (must never fire).
    pub const ANL_INT_001: &str = "CV-ANL-INT-001";
}

/// Analysis pipeline stage (JRX-M3-001 §13.2 `analysis_stage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub enum AnalysisStage {
    /// Input adaptation.
    Input,
    /// CFG construction.
    Cfg,
    /// Dominance analysis.
    Dominance,
    /// Loop analysis.
    Loop,
    /// Bytecode lifting to IR.
    Lifting,
    /// SSA construction.
    Ssa,
    /// Def-use indexing.
    DefUse,
    /// Data-flow solving.
    Dataflow,
    /// Type propagation.
    TypeAnalysis,
    /// Orchestration and aggregation.
    Orchestration,
}

impl AnalysisStage {
    /// Stable lowercase stage name for diagnostic context.
    pub fn name(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::Cfg => "cfg",
            Self::Dominance => "dominance",
            Self::Loop => "loop",
            Self::Lifting => "lifting",
            Self::Ssa => "ssa",
            Self::DefUse => "def-use",
            Self::Dataflow => "dataflow",
            Self::TypeAnalysis => "type-analysis",
            Self::Orchestration => "orchestration",
        }
    }
}

/// Location context attached to analysis diagnostics (JRX-M3-001 §13.2).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalysisDiagnosticContext<'a> {
    /// Method label `Class.name:descriptor`.
    pub method: Option<&'a str>,
    /// Start offset of the basic block involved.
    pub block_offset: Option<u32>,
    /// Bytecode offset of the instruction involved.
    pub bytecode_offset: Option<u32>,
    /// Pipeline stage that produced the finding.
    pub stage: Option<AnalysisStage>,
}

impl AnalysisDiagnosticContext<'_> {
    /// Renders the context into the unified diagnostic `context` field.
    fn render(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(stage) = self.stage {
            parts.push(format!("stage={}", stage.name()));
        }
        if let Some(method) = self.method {
            parts.push(format!("method={method}"));
        }
        if let Some(block) = self.block_offset {
            parts.push(format!("block@{block}"));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }

    /// Builds a diagnostic carrying this location context.
    pub fn diagnostic(
        &self,
        severity: DiagnosticSeverity,
        code: &str,
        message: impl Into<String>,
    ) -> ClassDiagnostic {
        ClassDiagnostic {
            severity,
            code: code.to_string(),
            message: message.into(),
            byte_offset: None,
            code_offset: self.bytecode_offset,
            context: self.render(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_names_are_stable() {
        assert_eq!(AnalysisStage::Cfg.name(), "cfg");
        assert_eq!(AnalysisStage::TypeAnalysis.name(), "type-analysis");
        assert_eq!(AnalysisStage::Orchestration.name(), "orchestration");
    }

    #[test]
    fn diagnostic_carries_location() {
        let context = AnalysisDiagnosticContext {
            method: Some("Test.m:()V"),
            block_offset: Some(12),
            bytecode_offset: Some(17),
            stage: Some(AnalysisStage::Cfg),
        };
        let diagnostic =
            context.diagnostic(DiagnosticSeverity::Error, codes::ANL_CFG_001, "bad target");
        assert_eq!(diagnostic.code, "CV-ANL-CFG-001");
        assert_eq!(diagnostic.code_offset, Some(17));
        let rendered = diagnostic.context.expect("context rendered");
        assert!(rendered.contains("stage=cfg"));
        assert!(rendered.contains("method=Test.m:()V"));
        assert!(rendered.contains("block@12"));
    }

    #[test]
    fn empty_context_renders_none() {
        let context = AnalysisDiagnosticContext::default();
        assert!(context.render().is_none());
    }
}
