//! Analysis-stage errors (JRX-M3-001 §13).
//!
//! Fatal internal or environmental failures are structured values mapped
//! to `CV-ANL-*` codes and converted into [`EngineError`]. Missing
//! metadata (Unknown) and unsupported semantics (Unsupported) are values
//! of the analysis, not errors, and must never be reported as class
//! illegality or laundered into Complete results.

use thiserror::Error;

use crate::EngineError;

/// One fatal analysis failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AnalysisError {
    /// An analysis input precondition is not satisfied (adapter level).
    #[error("analysis input not ready: {reason}")]
    InputNotReady {
        /// Which precondition failed.
        reason: String,
    },

    /// An analysis resource budget was exhausted.
    #[error("analysis resource limit exceeded: {resource}")]
    ResourceLimitExceeded {
        /// Name of the exhausted budget.
        resource: String,
    },

    /// The analysis was cancelled through the cooperative token.
    #[error("analysis cancelled")]
    Cancelled,

    /// The tool does not support these semantics (never "class invalid").
    #[error("unsupported semantics for analysis: {feature}")]
    Unsupported {
        /// Unsupported feature description.
        feature: String,
    },

    /// Required upstream facts (frames, types, metadata) are unavailable.
    #[error("analysis metadata missing: {detail}")]
    MetadataMissing {
        /// What is missing.
        detail: String,
    },

    /// A control flow target is not a valid instruction boundary.
    #[error("invalid control flow target {target} (code length {code_length})")]
    InvalidControlFlowTarget {
        /// Computed absolute target offset.
        target: i64,
        /// Declared Code length.
        code_length: u32,
    },

    /// A graph or model invariant is violated by the current structure.
    #[error("analysis invariant violated: {detail}")]
    InvariantViolation {
        /// Invariant description.
        detail: String,
    },

    /// A fixed-point analysis failed to converge within budget.
    #[error("dataflow did not converge after {iterations} iterations")]
    NonConvergence {
        /// Iterations executed before giving up.
        iterations: u32,
    },

    /// An internal consistency error that must never fire.
    #[error("analysis internal error: {detail}")]
    Internal {
        /// Failing subsystem description.
        detail: String,
    },
}

impl AnalysisError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InputNotReady { .. } => "CV-ANL-ORCH-002",
            Self::ResourceLimitExceeded { .. } => "CV-ANL-RES-001",
            Self::Cancelled => "CV-ANL-CANCEL-001",
            Self::Unsupported { .. } => "CV-ANL-LIFT-002",
            Self::MetadataMissing { .. } => "CV-ANL-TYPE-001",
            Self::InvalidControlFlowTarget { .. } => "CV-ANL-CFG-001",
            Self::InvariantViolation { .. } => "CV-ANL-CFG-002",
            Self::NonConvergence { .. } => "CV-ANL-DF-001",
            Self::Internal { .. } => "CV-ANL-INT-001",
        }
    }

    /// Whether this error expresses tool uncertainty rather than a
    /// specification violation (frozen M2 decision 6 continues here).
    pub fn is_uncertainty(&self) -> bool {
        matches!(
            self,
            Self::Unsupported { .. } | Self::MetadataMissing { .. }
        )
    }
}

impl From<AnalysisError> for EngineError {
    fn from(error: AnalysisError) -> Self {
        match error {
            AnalysisError::ResourceLimitExceeded { resource } => {
                EngineError::ResourceLimitExceeded { resource }
            }
            AnalysisError::Cancelled => EngineError::Cancelled,
            other => EngineError::SemanticRecoveryFailed {
                reason: other.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(AnalysisError::Cancelled.code(), "CV-ANL-CANCEL-001");
        assert_eq!(
            AnalysisError::InvalidControlFlowTarget {
                target: 999,
                code_length: 40,
            }
            .code(),
            "CV-ANL-CFG-001"
        );
        assert_eq!(
            AnalysisError::NonConvergence { iterations: 256 }.code(),
            "CV-ANL-DF-001"
        );
    }

    #[test]
    fn uncertainty_is_distinguished_from_failure() {
        assert!(
            AnalysisError::Unsupported {
                feature: "jsr".into()
            }
            .is_uncertainty()
        );
        assert!(!AnalysisError::Cancelled.is_uncertainty());
        assert!(
            !AnalysisError::InvariantViolation {
                detail: "bad".into()
            }
            .is_uncertainty()
        );
    }

    #[test]
    fn budget_and_cancel_map_to_dedicated_engine_variants() {
        let resource: EngineError = AnalysisError::ResourceLimitExceeded {
            resource: "analysis_total_allocation".into(),
        }
        .into();
        assert!(matches!(
            resource,
            EngineError::ResourceLimitExceeded { .. }
        ));
        let cancelled: EngineError = AnalysisError::Cancelled.into();
        assert!(matches!(cancelled, EngineError::Cancelled));
    }
}
