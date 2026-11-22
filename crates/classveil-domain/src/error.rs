//! Domain-layer errors (WF-005).
//!
//! Domain errors express domain constraints only. They must never carry
//! database, operating-system or UI error types.

use thiserror::Error;

/// Domain rule and state constraint failures.
#[derive(Debug, Error)]
pub enum DomainError {
    /// A domain input or invariant validation failed.
    #[error("Domain validation failed: {reason}")]
    ValidationFailed {
        /// Human-readable constraint description.
        reason: String,
    },

    /// The domain object is in an invalid state for the requested operation.
    #[error("Invalid domain state: {reason}")]
    InvalidState {
        /// Human-readable state description.
        reason: String,
    },
}

impl DomainError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    /// Codes never change when Rust types are renamed.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ValidationFailed { .. } => "CV-DOM-VAL-001",
            Self::InvalidState { .. } => "CV-DOM-STA-001",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_are_stable() {
        let validation = DomainError::ValidationFailed {
            reason: "empty project name".into(),
        };
        let state = DomainError::InvalidState {
            reason: "task already finished".into(),
        };
        assert_eq!(validation.code(), "CV-DOM-VAL-001");
        assert_eq!(state.code(), "CV-DOM-STA-001");
    }

    #[test]
    fn display_contains_reason() {
        let error = DomainError::ValidationFailed {
            reason: "empty project name".into(),
        };
        assert!(error.to_string().contains("empty project name"));
    }
}
