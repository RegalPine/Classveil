//! Engine-layer errors (WF-005).
//!
//! Engine errors describe Java analysis and source recovery failures.
//! Untrusted input must produce structured errors, never panics. Future
//! diagnostic context (class name, bytecode offset, constant pool index)
//! is attached via structured diagnostics, not concatenated strings.

use thiserror::Error;

/// Core engine failures.
#[derive(Debug, Error)]
pub enum EngineError {
    /// The input is not a valid Java class file.
    #[error("Invalid Java class file")]
    InvalidClassFile,

    /// Class file structure parsing failed.
    #[error("Class file parsing failed: {reason}")]
    ClassFileParseFailed {
        /// Parser-provided failure description.
        reason: String,
    },

    /// Bytecode decoding failed.
    #[error("Bytecode parsing failed: {reason}")]
    BytecodeParseFailed {
        /// Decoder-provided failure description.
        reason: String,
    },

    /// JVM semantic or source recovery failed.
    #[error("JVM semantic recovery failed: {reason}")]
    SemanticRecoveryFailed {
        /// Recovery-stage failure description.
        reason: String,
    },

    /// A resource budget (memory, time, size) was exceeded.
    #[error("Resource limit exceeded: {resource}")]
    ResourceLimitExceeded {
        /// Name of the exhausted resource budget.
        resource: String,
    },

    /// The engine operation was cancelled by the caller.
    #[error("Engine operation cancelled")]
    Cancelled,
}

impl EngineError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidClassFile => "CV-ENG-FMT-001",
            Self::ClassFileParseFailed { .. } => "CV-ENG-PAR-001",
            Self::BytecodeParseFailed { .. } => "CV-ENG-PAR-002",
            Self::SemanticRecoveryFailed { .. } => "CV-ENG-SEM-001",
            Self::ResourceLimitExceeded { .. } => "CV-ENG-RES-001",
            Self::Cancelled => "CV-ENG-CAN-001",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(EngineError::InvalidClassFile.code(), "CV-ENG-FMT-001");
        assert_eq!(
            EngineError::ClassFileParseFailed {
                reason: "bad magic".into()
            }
            .code(),
            "CV-ENG-PAR-001"
        );
        assert_eq!(
            EngineError::BytecodeParseFailed {
                reason: "unknown opcode".into()
            }
            .code(),
            "CV-ENG-PAR-002"
        );
        assert_eq!(
            EngineError::SemanticRecoveryFailed {
                reason: "unstructured flow".into()
            }
            .code(),
            "CV-ENG-SEM-001"
        );
        assert_eq!(
            EngineError::ResourceLimitExceeded {
                resource: "memory".into()
            }
            .code(),
            "CV-ENG-RES-001"
        );
        assert_eq!(EngineError::Cancelled.code(), "CV-ENG-CAN-001");
    }

    #[test]
    fn cancellation_is_distinct_from_failure() {
        let cancelled = EngineError::Cancelled;
        assert!(!matches!(
            cancelled,
            EngineError::SemanticRecoveryFailed { .. }
        ));
    }
}
