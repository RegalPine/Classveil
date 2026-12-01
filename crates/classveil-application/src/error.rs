//! Application-layer errors and user-facing mapping (WF-005).
//!
//! Application converts lower-layer errors at explicit boundaries while
//! preserving the original error chain. User-facing information is kept
//! separate from internal diagnostics; CLI and Desktop share this mapping.

use classveil_domain::DomainError;
use classveil_engine::EngineError;
use thiserror::Error;

/// Application use-case and orchestration failures.
#[derive(Debug, Error)]
pub enum ApplicationError {
    /// The requested operation failed.
    #[error("Application operation failed")]
    OperationFailed,

    /// The operation was cancelled by the user.
    #[error("Application operation was cancelled")]
    Cancelled,

    /// The operation exceeded its time budget.
    #[error("Application operation timed out")]
    TimedOut,

    /// A domain rule failed; the original error is preserved.
    #[error("Domain operation failed: {0}")]
    Domain(#[from] DomainError),

    /// An engine operation failed; the original error is preserved.
    #[error("Engine operation failed: {0}")]
    Engine(#[from] EngineError),

    /// A port implemented by Infrastructure failed. The concrete adapter
    /// error stays erased so Application never depends on Infrastructure,
    /// while the full error chain remains accessible for diagnostics.
    #[error("External capability failed during {operation}")]
    PortFailed {
        /// Name of the failing operation.
        operation: String,
        /// Original adapter error, preserved as the error source.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    /// A request failed validation (§15.2 Validation).
    #[error("Validation failed: {reason}")]
    Validation {
        /// Human-readable validation failure.
        reason: String,
    },

    /// A referenced entity does not exist (§15.2 NotFound).
    #[error("{entity} not found: {id}")]
    NotFound {
        /// Entity kind, e.g. "project".
        entity: &'static str,
        /// Identifier that was looked up.
        id: String,
    },

    /// The operation conflicts with current state (§15.2 Conflict).
    #[error("Conflict: {reason}")]
    Conflict {
        /// Human-readable conflict description.
        reason: String,
    },

    /// A repository (session store port) failed (§15.2 Repository).
    #[error("Repository operation failed during {operation}")]
    Repository {
        /// Failing repository operation.
        operation: String,
        /// Underlying adapter error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    /// An artifact storage operation failed (§15.2 Storage).
    #[error("Storage operation failed during {operation}")]
    Storage {
        /// Failing storage operation.
        operation: String,
        /// Underlying adapter error.
        #[source]
        source: Box<dyn std::error::Error + Send + Sync>,
    },

    /// The task runtime rejected work (§15.2 Runtime).
    #[error("Runtime unavailable: {reason}")]
    Runtime {
        /// Human-readable runtime condition, e.g. "queue full".
        reason: String,
    },

    /// A resource limit was hit (§15.2 ResourceLimited).
    #[error("Resource limit reached: {reason}")]
    ResourceLimited {
        /// Which limit triggered.
        reason: String,
    },

    /// An unclassified internal failure (§15.2 Internal).
    #[error("Internal error: {reason}")]
    Internal {
        /// Internal description (never leaked verbatim to users).
        reason: String,
    },
}

impl ApplicationError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    ///
    /// Wrapped lower-layer errors keep their original code so diagnostics
    /// can identify the root failure category.
    pub fn code(&self) -> &'static str {
        match self {
            Self::OperationFailed => "CV-APP-OPS-001",
            Self::Cancelled => "CV-APP-OPS-002",
            Self::TimedOut => "CV-APP-OPS-003",
            Self::Domain(source) => source.code(),
            Self::Engine(source) => source.code(),
            Self::PortFailed { .. } => "CV-APP-PRT-001",
            Self::Validation { .. } => "CV-APP-VAL-001",
            Self::NotFound { .. } => "CV-APP-NOT-001",
            Self::Conflict { .. } => "CV-APP-CNF-001",
            Self::Repository { .. } => "CV-APP-REPO-001",
            Self::Storage { .. } => "CV-APP-STO-001",
            Self::Runtime { .. } => "CV-APP-RUN-001",
            Self::ResourceLimited { .. } => "CV-APP-RES-001",
            Self::Internal { .. } => "CV-APP-INT-001",
        }
    }

    /// Whether a retry could plausibly succeed (§15.3 retryable flag).
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Runtime { .. } | Self::Repository { .. } | Self::TimedOut
        )
    }

    /// Map to the shared user-facing presentation model.
    ///
    /// Internal details (error chains, paths, algorithm state) are never
    /// copied into user messages; they belong to structured diagnostics.
    pub fn to_user_facing(&self) -> UserFacingError {
        match self {
            Self::Cancelled => UserFacingError {
                code: self.code().into(),
                title: "Operation cancelled".into(),
                message: "The operation was cancelled.".into(),
                recoverable: true,
                suggestion: None,
            },
            Self::TimedOut => UserFacingError {
                code: self.code().into(),
                title: "Operation timed out".into(),
                message: "The operation exceeded its time limit.".into(),
                recoverable: true,
                suggestion: Some("Retry with a smaller input or a higher time limit.".into()),
            },
            Self::Domain(source) => UserFacingError {
                code: source.code().into(),
                title: "Invalid request".into(),
                message: source.to_string(),
                recoverable: true,
                suggestion: None,
            },
            Self::Engine(source) => UserFacingError {
                code: source.code().into(),
                title: "Analysis failed".into(),
                message: "The input could not be fully analyzed.".into(),
                recoverable: !matches!(source, EngineError::ResourceLimitExceeded { .. }),
                suggestion: Some("See the diagnostics report for details.".into()),
            },
            Self::OperationFailed | Self::PortFailed { .. } => UserFacingError {
                code: self.code().into(),
                title: "Operation failed".into(),
                message: "The operation could not be completed.".into(),
                recoverable: true,
                suggestion: Some("See the diagnostics report for details.".into()),
            },
            Self::Validation { reason } => UserFacingError {
                code: self.code().into(),
                title: "Invalid request".into(),
                message: reason.clone(),
                recoverable: true,
                suggestion: None,
            },
            Self::NotFound { entity, id } => UserFacingError {
                code: self.code().into(),
                title: "Not found".into(),
                message: format!("The {entity} '{id}' does not exist."),
                recoverable: true,
                suggestion: None,
            },
            Self::Conflict { reason } => UserFacingError {
                code: self.code().into(),
                title: "Conflict".into(),
                message: reason.clone(),
                recoverable: true,
                suggestion: None,
            },
            Self::Runtime { reason } => UserFacingError {
                code: self.code().into(),
                title: "Runtime unavailable".into(),
                message: reason.clone(),
                recoverable: true,
                suggestion: Some("Retry shortly.".into()),
            },
            Self::ResourceLimited { reason } => UserFacingError {
                code: self.code().into(),
                title: "Resource limit reached".into(),
                message: reason.clone(),
                recoverable: true,
                suggestion: Some("Retry with a smaller input or a higher limit.".into()),
            },
            Self::Repository { .. } | Self::Storage { .. } | Self::Internal { .. } => {
                UserFacingError {
                    code: self.code().into(),
                    title: "Operation failed".into(),
                    // Internal reasons are never surfaced verbatim (§15.3).
                    message: "The operation could not be completed.".into(),
                    recoverable: true,
                    suggestion: Some("See the diagnostics report for details.".into()),
                }
            }
        }
    }
}

/// Execution context attached to errors at task/pipeline boundaries.
#[derive(Debug, Clone, Default)]
pub struct ErrorContext {
    /// Operation being executed.
    pub operation: String,
    /// Owning task identifier, when inside a task.
    pub task_id: Option<String>,
    /// Related artifact identifier, when applicable.
    pub artifact_id: Option<String>,
    /// Pipeline stage name, when inside a pipeline.
    pub stage: Option<String>,
    /// Component that produced the error.
    pub component: Option<String>,
}

/// User-visible error presentation shared by CLI and Desktop.
#[derive(Debug, Clone)]
pub struct UserFacingError {
    /// Stable error code.
    pub code: String,
    /// Short title.
    pub title: String,
    /// User-readable message without internal details.
    pub message: String,
    /// Whether the application can continue normally.
    pub recoverable: bool,
    /// Optional next-step hint.
    pub suggestion: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(ApplicationError::OperationFailed.code(), "CV-APP-OPS-001");
        assert_eq!(ApplicationError::Cancelled.code(), "CV-APP-OPS-002");
        assert_eq!(ApplicationError::TimedOut.code(), "CV-APP-OPS-003");
    }

    #[test]
    fn domain_conversion_preserves_source_and_code() {
        let domain = DomainError::ValidationFailed {
            reason: "empty name".into(),
        };
        let error = ApplicationError::from(domain);
        assert_eq!(error.code(), "CV-DOM-VAL-001");
        let source = error.source().expect("domain source preserved");
        assert!(source.downcast_ref::<DomainError>().is_some());
    }

    #[test]
    fn engine_conversion_preserves_source_and_code() {
        let engine = EngineError::InvalidClassFile;
        let error = ApplicationError::from(engine);
        assert_eq!(error.code(), "CV-ENG-FMT-001");
        let source = error.source().expect("engine source preserved");
        assert!(source.downcast_ref::<EngineError>().is_some());
    }

    #[test]
    fn port_failure_preserves_erased_chain() {
        let io = std::io::Error::new(std::io::ErrorKind::NotFound, "missing file");
        let error = ApplicationError::PortFailed {
            operation: "artifact_store".into(),
            source: Box::new(io),
        };
        assert_eq!(error.code(), "CV-APP-PRT-001");
        let source = error.source().expect("port source preserved");
        let io_source = source.downcast_ref::<std::io::Error>().expect("typed io");
        assert_eq!(io_source.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn cancellation_and_timeout_are_distinct() {
        assert_ne!(
            ApplicationError::Cancelled.code(),
            ApplicationError::TimedOut.code()
        );
        let user = ApplicationError::Cancelled.to_user_facing();
        assert!(user.recoverable);
        assert_eq!(user.code, "CV-APP-OPS-002");
    }

    #[test]
    fn user_facing_does_not_leak_engine_internals() {
        let engine = EngineError::SemanticRecoveryFailed {
            reason: "internal phi node mismatch at pc 42".into(),
        };
        let user = ApplicationError::from(engine).to_user_facing();
        assert!(!user.message.contains("phi node"));
        assert_eq!(user.code, "CV-ENG-SEM-001");
    }

    #[test]
    fn error_context_defaults_are_empty() {
        let context = ErrorContext::default();
        assert!(context.task_id.is_none());
        assert!(context.stage.is_none());
    }
}
