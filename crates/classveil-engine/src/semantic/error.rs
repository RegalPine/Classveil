//! Semantic-stage errors (JRX-M2-001 §16.3, JRX-M2-009 §18).
//!
//! Evaluation-level failures are structured values. They distinguish
//! specification violations (the class is invalid), missing metadata
//! (the answer is Unknown) and unsupported semantics (the tool cannot
//! decide); the latter two must never be disguised as class illegality.
//! Codes follow the frozen `CV-SEM-*` table in
//! `docs/engineering/error-codes.md`.

use thiserror::Error;

use crate::EngineError;
use crate::classfile::diagnostics::{ClassDiagnostic, DiagnosticSeverity};

use super::diagnostics::codes;

/// One semantic evaluation or validation failure.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SemanticError {
    /// A semantic input precondition is not satisfied (adapter level).
    #[error("semantic input not ready: {reason}")]
    InputNotReady {
        /// Which precondition failed.
        reason: String,
    },

    /// A semantic resource budget was exhausted.
    #[error("semantic resource limit exceeded: {resource}")]
    ResourceLimitExceeded {
        /// Name of the exhausted budget.
        resource: String,
    },

    /// The tool does not support this semantics (never "class invalid").
    #[error("unsupported semantics: {feature}")]
    Unsupported {
        /// Unsupported feature description.
        feature: String,
    },

    /// Required metadata (e.g. class hierarchy) is unavailable.
    #[error("semantic metadata missing: {detail}")]
    MetadataMissing {
        /// What is missing.
        detail: String,
    },

    /// An instruction consumes more stack values than available.
    #[error("operand stack underflow: need {needed}, have {available}")]
    StackUnderflow {
        /// Required value count.
        needed: u32,
        /// Available value count.
        available: u32,
    },

    /// A push would exceed `max_stack` (slot accounting).
    #[error("operand stack overflow: need {required} slots, max_stack {max_stack}")]
    StackOverflow {
        /// Required slot count after the push.
        required: u32,
        /// Declared maximum.
        max_stack: u16,
    },

    /// A stack manipulation violates category rules (dup/swap/pop2).
    #[error("stack category mismatch: {detail}")]
    StackCategoryMismatch {
        /// Rule violation description.
        detail: String,
    },

    /// A popped value does not satisfy the instruction input type.
    #[error("stack type mismatch: expected {expected}, found {found}")]
    StackTypeMismatch {
        /// Expected verification type description.
        expected: String,
        /// Actual verification type description.
        found: String,
    },

    /// A local index is outside `max_locals`.
    #[error("local index {index} out of range (max_locals {max_locals})")]
    LocalIndexOutOfRange {
        /// Accessed slot index.
        index: u32,
        /// Declared maximum.
        max_locals: u16,
    },

    /// A local load/store does not match the stored verification type.
    #[error("local {index} type mismatch: expected {expected}, found {found}")]
    LocalTypeMismatch {
        /// Accessed slot index.
        index: u32,
        /// Expected verification type description.
        expected: String,
        /// Actual verification type description.
        found: String,
    },

    /// An unusable or second-slot local was accessed as a value.
    #[error("local {index} is not a readable value slot")]
    UnusableLocal {
        /// Accessed slot index.
        index: u32,
    },

    /// The local variable state breaks a structural invariant.
    #[error("local state invariant violated: {detail}")]
    LocalInvariantViolation {
        /// Invariant description.
        detail: String,
    },

    /// A verification type constraint is violated.
    #[error("verification type mismatch: expected {expected}, found {found}")]
    TypeMismatch {
        /// Expected verification type description.
        expected: String,
        /// Actual verification type description.
        found: String,
    },

    /// Instruction operands are invalid for its semantics.
    #[error("invalid instruction operand: {detail}")]
    InvalidOperand {
        /// Operand rule violation description.
        detail: String,
    },

    /// The instruction is not allowed at this class version.
    #[error("instruction version constraint violated: {detail}")]
    VersionConstraint {
        /// Version rule violation description.
        detail: String,
    },

    /// An undefined or reserved opcode reached semantic evaluation.
    #[error("undefined opcode 0x{opcode:02X} in semantic evaluation")]
    UndefinedOpcode {
        /// Raw opcode byte.
        opcode: u8,
    },

    /// A frame state or transition is invalid.
    #[error("invalid frame state: {detail}")]
    InvalidFrame {
        /// Frame rule violation description.
        detail: String,
    },

    /// A StackMapTable frame offset is illegal (boundary/order/range).
    #[error("stack map frame offset invalid: {detail}")]
    StackMapOffset {
        /// Offset rule violation description.
        detail: String,
    },

    /// A StackMapTable frame structure is illegal (chop/append/capacity).
    #[error("stack map frame structure invalid: {detail}")]
    StackMapStructure {
        /// Structure rule violation description.
        detail: String,
    },

    /// A verification_type_info entry is illegal (CP index / non-new offset).
    #[error("stack map verification type invalid: {detail}")]
    StackMapType {
        /// Type rule violation description.
        detail: String,
    },

    /// A declared frame is incompatible with the derived frame.
    #[error("stack map frame incompatible with derived state: {detail}")]
    StackMapMismatch {
        /// Compatibility violation description.
        detail: String,
    },

    /// A frame required by the version rules is missing.
    #[error("required stack map frame missing: {detail}")]
    StackMapMissing {
        /// Missing frame description.
        detail: String,
    },
}

impl SemanticError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InputNotReady { .. } => codes::SEM_ENG_001,
            Self::ResourceLimitExceeded { .. } => codes::SEM_ENG_002,
            Self::Unsupported { .. } => codes::SEM_UNS_001,
            Self::MetadataMissing { .. } => codes::SEM_META_001,
            Self::StackUnderflow { .. } => codes::SEM_STACK_001,
            Self::StackOverflow { .. } => codes::SEM_STACK_002,
            Self::StackCategoryMismatch { .. } => codes::SEM_STACK_003,
            Self::StackTypeMismatch { .. } => codes::SEM_STACK_004,
            Self::LocalIndexOutOfRange { .. } => codes::SEM_LOCAL_001,
            Self::LocalTypeMismatch { .. } => codes::SEM_LOCAL_002,
            Self::UnusableLocal { .. } => codes::SEM_LOCAL_003,
            Self::LocalInvariantViolation { .. } => codes::SEM_LOCAL_004,
            Self::TypeMismatch { .. } => codes::SEM_TYPE_001,
            Self::InvalidOperand { .. } => codes::SEM_INST_001,
            Self::VersionConstraint { .. } => codes::SEM_INST_002,
            Self::UndefinedOpcode { .. } => codes::SEM_INST_003,
            Self::InvalidFrame { .. } => codes::SEM_FRAME_001,
            Self::StackMapOffset { .. } => codes::SEM_STACKMAP_001,
            Self::StackMapStructure { .. } => codes::SEM_STACKMAP_002,
            Self::StackMapType { .. } => codes::SEM_STACKMAP_003,
            Self::StackMapMismatch { .. } => codes::SEM_STACKMAP_004,
            Self::StackMapMissing { .. } => codes::SEM_STACKMAP_005,
        }
    }

    /// Whether this failure means "tool cannot decide" rather than
    /// "class violates the specification" (JRX-M2-001 §16.3).
    pub fn is_uncertainty(&self) -> bool {
        matches!(
            self,
            Self::Unsupported { .. } | Self::MetadataMissing { .. }
        )
    }

    /// Converts the failure into a structured diagnostic. Uncertainty
    /// findings are Warning severity: they must not fail validation by
    /// themselves (JRX-M2-009 §17.4).
    pub fn to_diagnostic(&self) -> ClassDiagnostic {
        let severity = if self.is_uncertainty() {
            DiagnosticSeverity::Warning
        } else {
            DiagnosticSeverity::Error
        };
        ClassDiagnostic::new(severity, self.code(), self.to_string())
    }
}

impl From<SemanticError> for EngineError {
    fn from(error: SemanticError) -> Self {
        match error {
            SemanticError::ResourceLimitExceeded { resource } => {
                Self::ResourceLimitExceeded { resource }
            }
            other => Self::SemanticRecoveryFailed {
                reason: other.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_stable() {
        assert_eq!(
            SemanticError::StackUnderflow {
                needed: 2,
                available: 1
            }
            .code(),
            "CV-SEM-STACK-001"
        );
        assert_eq!(
            SemanticError::Unsupported {
                feature: "jsr".into()
            }
            .code(),
            "CV-SEM-UNS-001"
        );
        assert_eq!(
            SemanticError::ResourceLimitExceeded {
                resource: "frames".into()
            }
            .code(),
            "CV-SEM-ENG-002"
        );
    }

    #[test]
    fn uncertainty_is_not_illegality() {
        let unsupported = SemanticError::Unsupported {
            feature: "jsr/ret".into(),
        };
        let missing = SemanticError::MetadataMissing {
            detail: "super class of com/example/Foo".into(),
        };
        assert!(unsupported.is_uncertainty());
        assert!(missing.is_uncertainty());
        assert!(!unsupported.to_diagnostic().is_error());
        assert!(!missing.to_diagnostic().is_error());
        let violation = SemanticError::StackUnderflow {
            needed: 1,
            available: 0,
        };
        assert!(!violation.is_uncertainty());
        assert!(violation.to_diagnostic().is_error());
    }

    #[test]
    fn engine_conversion_preserves_resource_semantics() {
        let resource: EngineError = SemanticError::ResourceLimitExceeded {
            resource: "propagation".into(),
        }
        .into();
        assert!(matches!(
            resource,
            EngineError::ResourceLimitExceeded { .. }
        ));
        let other: EngineError = SemanticError::InvalidFrame {
            detail: "bad merge".into(),
        }
        .into();
        assert!(matches!(other, EngineError::SemanticRecoveryFailed { .. }));
        assert_eq!(other.code(), "CV-ENG-SEM-001");
    }
}
