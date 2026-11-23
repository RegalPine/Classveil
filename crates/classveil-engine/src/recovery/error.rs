//! Recovery errors (JRX-M4-001 §18, frozen plan decision 3).
//!
//! Only fatal internal or environmental failures are errors. Missing
//! metadata, unsupported language structures and approximate results are
//! values of the recovery (`RecoveryStatus` plus diagnostics), never
//! errors, and must never be laundered into a `Complete` outcome or
//! reported as class illegality.

use thiserror::Error;

use crate::EngineError;

/// One fatal recovery failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RecoveryError {
    /// A recovery input precondition is not satisfied (adapter level).
    #[error("recovery input not ready: {reason}")]
    InputNotReady {
        /// Which precondition failed.
        reason: String,
    },

    /// A recovery resource budget was exhausted.
    #[error("recovery resource limit exceeded: {resource}")]
    ResourceLimitExceeded {
        /// Name of the exhausted budget.
        resource: String,
    },

    /// The recovery was cancelled through the cooperative token.
    #[error("recovery cancelled")]
    Cancelled,

    /// The tool does not support this language structure (never "class
    /// invalid").
    #[error("unsupported structure for recovery: {feature}")]
    Unsupported {
        /// Unsupported feature description.
        feature: String,
    },

    /// A recovery model or artifact invariant is violated.
    #[error("recovery invariant violated: {detail}")]
    InvariantViolation {
        /// Invariant description.
        detail: String,
    },

    /// A required upstream artifact is unavailable.
    #[error("recovery artifact missing: {detail}")]
    ArtifactMissing {
        /// What is missing.
        detail: String,
    },

    /// An internal consistency error that must never fire.
    #[error("recovery internal error: {detail}")]
    Internal {
        /// Failing subsystem description.
        detail: String,
    },
}

impl RecoveryError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InputNotReady { .. } => "CV-RCV-ADAPT-008",
            Self::ResourceLimitExceeded { .. } => "CV-RCV-RES-001",
            Self::Cancelled => "CV-RCV-CAN-001",
            Self::Unsupported { .. } => "CV-RCV-ADAPT-003",
            Self::InvariantViolation { .. } => "CV-RCV-AST-004",
            Self::ArtifactMissing { .. } => "CV-RCV-ADAPT-001",
            Self::Internal { .. } => "CV-RCV-INT-001",
        }
    }

    /// Whether this error expresses tool uncertainty rather than a
    /// specification violation (frozen M2 decision 6 continues here).
    pub fn is_uncertainty(&self) -> bool {
        matches!(
            self,
            Self::Unsupported { .. } | Self::ArtifactMissing { .. }
        )
    }
}

impl From<RecoveryError> for EngineError {
    fn from(error: RecoveryError) -> Self {
        match error {
            RecoveryError::ResourceLimitExceeded { resource } => {
                EngineError::ResourceLimitExceeded { resource }
            }
            RecoveryError::Cancelled => EngineError::Cancelled,
            other => EngineError::SemanticRecoveryFailed {
                reason: other.to_string(),
            },
        }
    }
}

impl From<crate::analysis::AnalysisError> for RecoveryError {
    /// Analysis errors become recovery artifact problems: recovery never
    /// repairs an upstream failure (contract §2, §8).
    fn from(error: crate::analysis::AnalysisError) -> Self {
        match error {
            crate::analysis::AnalysisError::Cancelled => Self::Cancelled,
            crate::analysis::AnalysisError::ResourceLimitExceeded { resource } => {
                Self::ResourceLimitExceeded { resource }
            }
            crate::analysis::AnalysisError::Unsupported { feature } => {
                Self::Unsupported { feature }
            }
            other => Self::ArtifactMissing {
                detail: other.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(RecoveryError::Cancelled.code(), "CV-RCV-CAN-001");
        assert_eq!(
            RecoveryError::ResourceLimitExceeded {
                resource: "recovery_total_allocation".into(),
            }
            .code(),
            "CV-RCV-RES-001"
        );
        assert_eq!(
            RecoveryError::InvariantViolation {
                detail: "dangling reference".into(),
            }
            .code(),
            "CV-RCV-AST-004"
        );
        assert_eq!(
            RecoveryError::InputNotReady {
                reason: "no IR".into(),
            }
            .code(),
            "CV-RCV-ADAPT-008"
        );
    }

    #[test]
    fn uncertainty_is_distinguished_from_failure() {
        assert!(
            RecoveryError::Unsupported {
                feature: "jsr/ret".into(),
            }
            .is_uncertainty()
        );
        assert!(!RecoveryError::Cancelled.is_uncertainty());
        assert!(
            !RecoveryError::Internal {
                detail: "unreachable".into(),
            }
            .is_uncertainty()
        );
    }

    #[test]
    fn budget_and_cancel_map_to_dedicated_engine_variants() {
        let resource: EngineError = RecoveryError::ResourceLimitExceeded {
            resource: "recovery_ast_nodes".into(),
        }
        .into();
        assert!(matches!(
            resource,
            EngineError::ResourceLimitExceeded { .. }
        ));
        let cancelled: EngineError = RecoveryError::Cancelled.into();
        assert!(matches!(cancelled, EngineError::Cancelled));
        let other: EngineError = RecoveryError::Unsupported {
            feature: "record".into(),
        }
        .into();
        assert!(matches!(other, EngineError::SemanticRecoveryFailed { .. }));
    }

    #[test]
    fn analysis_errors_degrade_to_artifact_problems() {
        let error: RecoveryError =
            crate::analysis::AnalysisError::NonConvergence { iterations: 8 }.into();
        assert_eq!(
            error,
            RecoveryError::ArtifactMissing {
                detail: "dataflow did not converge after 8 iterations".into(),
            }
        );
        assert_eq!(error.code(), "CV-RCV-ADAPT-001");
        let cancelled: RecoveryError = crate::analysis::AnalysisError::Cancelled.into();
        assert_eq!(cancelled, RecoveryError::Cancelled);
    }
}
