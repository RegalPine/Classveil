//! Class file parse errors (JRX-M1-001 §11, JRX-M1-008 §14).
//!
//! Fatal parse failures are structured errors carrying byte offsets and
//! expectation context. Non-fatal findings travel through
//! [`crate::classfile::diagnostics::ClassDiagnostic`] instead. Every variant
//! maps to a stable `CV-ENG-*` code registered in
//! `docs/engineering/error-codes.md`.

use thiserror::Error;

use crate::error::EngineError;

/// Fatal failure while parsing a Java class file.
///
/// Untrusted input must produce these errors, never panics.
#[derive(Debug, Error)]
pub enum ClassParseError {
    /// Magic number is not `0xCAFEBABE`.
    #[error("Invalid magic number: expected 0xCAFEBABE, found 0x{found:08X}")]
    InvalidMagic {
        /// The magic value actually read.
        found: u32,
    },

    /// Input ended before the expected number of bytes was available.
    #[error(
        "Unexpected end of input at offset 0x{offset:08X}: expected {expected} bytes, remaining {remaining} (context: {context})"
    )]
    TruncatedInput {
        /// Absolute file offset where the read was attempted.
        offset: u64,
        /// Number of bytes the structure required.
        expected: u64,
        /// Number of bytes actually available.
        remaining: u64,
        /// Structure being parsed when the input ended.
        context: String,
    },

    /// An offset computation overflowed.
    #[error("Offset overflow at 0x{offset:08X} with length {length}")]
    OffsetOverflow {
        /// Base offset of the failed computation.
        offset: u64,
        /// Length that caused the overflow.
        length: u64,
    },

    /// Class file version is outside the supported range.
    #[error("Unsupported class file version {major}.{minor}")]
    UnsupportedVersion {
        /// Major version read from the header.
        major: u16,
        /// Minor version read from the header.
        minor: u16,
    },

    /// Minor version is invalid for the given major version.
    #[error("Invalid minor version {minor} for major version {major}")]
    InvalidMinorVersion {
        /// Major version read from the header.
        major: u16,
        /// Minor version read from the header.
        minor: u16,
    },

    /// Constant pool entry uses an unknown or reserved tag.
    #[error("Invalid constant pool tag {tag} at index {index}")]
    InvalidConstantPoolTag {
        /// Constant pool index of the offending entry.
        index: u16,
        /// The unrecognized tag byte.
        tag: u8,
    },

    /// Constant pool Utf8 entry is not valid Modified UTF-8.
    #[error("Invalid Modified UTF-8 in constant pool entry {index} at offset 0x{offset:08X}")]
    InvalidModifiedUtf8 {
        /// Constant pool index of the offending entry.
        index: u16,
        /// Absolute file offset of the entry payload.
        offset: u64,
    },

    /// Constant pool tag is not allowed in this class file version.
    #[error(
        "Constant pool tag {tag} at index {index} requires major version >= {required_major}, found {major}"
    )]
    ConstantPoolVersionGate {
        /// Constant pool index of the offending entry.
        index: u16,
        /// Tag that violated the version gate.
        tag: u8,
        /// Minimum major version for the tag.
        required_major: u16,
        /// Major version of the class being parsed.
        major: u16,
    },

    /// A field or method descriptor violates JVM grammar.
    #[error("Invalid {kind} descriptor \"{text}\": {reason}")]
    InvalidDescriptor {
        /// Descriptor family ("field" or "method").
        kind: &'static str,
        /// The offending descriptor text.
        text: String,
        /// Grammar violation description.
        reason: String,
    },

    /// A known attribute could not be parsed within its declared region.
    #[error("Attribute \"{name}\" parsing failed at offset 0x{offset:08X}: {reason}")]
    AttributeParseFailed {
        /// Attribute name resolved from the constant pool.
        name: String,
        /// Absolute file offset of the attribute header.
        offset: u64,
        /// Failure description.
        reason: String,
    },

    /// Code attribute structure is invalid.
    #[error("Code attribute parsing failed at offset 0x{offset:08X}: {reason}")]
    CodeParseFailed {
        /// Absolute file offset of the failure.
        offset: u64,
        /// Failure description.
        reason: String,
    },

    /// A bytecode instruction could not be decoded.
    #[error(
        "Instruction decode failed at code offset {code_offset} (opcode 0x{opcode:02X}): {reason}"
    )]
    InstructionDecodeFailed {
        /// Offset within the Code attribute byte array.
        code_offset: u32,
        /// Opcode byte that failed to decode.
        opcode: u8,
        /// Failure description.
        reason: String,
    },

    /// A parse resource budget was exhausted.
    #[error("Resource limit exceeded: {resource}")]
    ResourceLimitExceeded {
        /// Name of the exhausted budget.
        resource: String,
    },

    /// General structural failure not covered by a specific variant.
    #[error("Class file structure invalid: {reason}")]
    InvalidStructure {
        /// Failure description.
        reason: String,
    },
}

impl ClassParseError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidMagic { .. } => "CV-ENG-FMT-001",
            Self::TruncatedInput { .. } => "CV-ENG-BIN-001",
            Self::OffsetOverflow { .. } => "CV-ENG-BIN-002",
            Self::UnsupportedVersion { .. } => "CV-ENG-VER-001",
            Self::InvalidMinorVersion { .. } => "CV-ENG-VER-002",
            Self::InvalidConstantPoolTag { .. } => "CV-ENG-CP-001",
            Self::InvalidModifiedUtf8 { .. } => "CV-ENG-CP-002",
            Self::ConstantPoolVersionGate { .. } => "CV-ENG-CP-003",
            Self::InvalidDescriptor { .. } => "CV-ENG-CLS-008",
            Self::AttributeParseFailed { .. } => "CV-ENG-ATT-001",
            Self::CodeParseFailed { .. } => "CV-ENG-CODE-001",
            Self::InstructionDecodeFailed { .. } => "CV-ENG-INS-001",
            Self::ResourceLimitExceeded { .. } => "CV-ENG-RES-001",
            Self::InvalidStructure { .. } => "CV-ENG-PAR-001",
        }
    }
}

impl From<ClassParseError> for EngineError {
    fn from(error: ClassParseError) -> Self {
        match error {
            ClassParseError::InvalidMagic { .. } => EngineError::InvalidClassFile,
            ClassParseError::ResourceLimitExceeded { resource } => {
                EngineError::ResourceLimitExceeded { resource }
            }
            ClassParseError::InstructionDecodeFailed { .. } => EngineError::BytecodeParseFailed {
                reason: error.to_string(),
            },
            other => EngineError::ClassFileParseFailed {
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
        let cases: Vec<(ClassParseError, &str)> = vec![
            (ClassParseError::InvalidMagic { found: 0 }, "CV-ENG-FMT-001"),
            (
                ClassParseError::TruncatedInput {
                    offset: 0x128,
                    expected: 4,
                    remaining: 2,
                    context: "MethodInfo".into(),
                },
                "CV-ENG-BIN-001",
            ),
            (
                ClassParseError::OffsetOverflow {
                    offset: 1,
                    length: 2,
                },
                "CV-ENG-BIN-002",
            ),
            (
                ClassParseError::UnsupportedVersion {
                    major: 70,
                    minor: 0,
                },
                "CV-ENG-VER-001",
            ),
            (
                ClassParseError::InvalidMinorVersion {
                    major: 61,
                    minor: 3,
                },
                "CV-ENG-VER-002",
            ),
            (
                ClassParseError::InvalidConstantPoolTag { index: 3, tag: 2 },
                "CV-ENG-CP-001",
            ),
            (
                ClassParseError::InvalidModifiedUtf8 {
                    index: 3,
                    offset: 10,
                },
                "CV-ENG-CP-002",
            ),
            (
                ClassParseError::ConstantPoolVersionGate {
                    index: 3,
                    tag: 17,
                    required_major: 55,
                    major: 52,
                },
                "CV-ENG-CP-003",
            ),
            (
                ClassParseError::InvalidDescriptor {
                    kind: "field",
                    text: "X".into(),
                    reason: "unknown base type".into(),
                },
                "CV-ENG-CLS-008",
            ),
            (
                ClassParseError::AttributeParseFailed {
                    name: "Code".into(),
                    offset: 40,
                    reason: "length mismatch".into(),
                },
                "CV-ENG-ATT-001",
            ),
            (
                ClassParseError::CodeParseFailed {
                    offset: 40,
                    reason: "zero code length".into(),
                },
                "CV-ENG-CODE-001",
            ),
            (
                ClassParseError::InstructionDecodeFailed {
                    code_offset: 4,
                    opcode: 0xCB,
                    reason: "undefined opcode".into(),
                },
                "CV-ENG-INS-001",
            ),
            (
                ClassParseError::ResourceLimitExceeded {
                    resource: "total_allocation".into(),
                },
                "CV-ENG-RES-001",
            ),
            (
                ClassParseError::InvalidStructure {
                    reason: "bad count".into(),
                },
                "CV-ENG-PAR-001",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
        }
    }

    #[test]
    fn truncation_message_carries_location() {
        let error = ClassParseError::TruncatedInput {
            offset: 0x128,
            expected: 4,
            remaining: 2,
            context: "MethodInfo / Code Attribute".into(),
        };
        let text = error.to_string();
        assert!(text.contains("0x00000128"));
        assert!(text.contains("expected 4 bytes"));
        assert!(text.contains("remaining 2"));
        assert!(text.contains("MethodInfo / Code Attribute"));
    }

    #[test]
    fn maps_into_engine_error_preserving_category() {
        let magic: EngineError = ClassParseError::InvalidMagic { found: 0 }.into();
        assert!(matches!(magic, EngineError::InvalidClassFile));

        let limit: EngineError = ClassParseError::ResourceLimitExceeded {
            resource: "total_allocation".into(),
        }
        .into();
        assert!(matches!(limit, EngineError::ResourceLimitExceeded { .. }));

        let instruction: EngineError = ClassParseError::InstructionDecodeFailed {
            code_offset: 0,
            opcode: 0xCB,
            reason: "undefined".into(),
        }
        .into();
        assert!(matches!(
            instruction,
            EngineError::BytecodeParseFailed { .. }
        ));

        let other: EngineError = ClassParseError::InvalidStructure {
            reason: "bad".into(),
        }
        .into();
        assert!(matches!(other, EngineError::ClassFileParseFailed { .. }));
    }
}
