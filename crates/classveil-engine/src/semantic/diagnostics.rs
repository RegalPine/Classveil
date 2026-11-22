//! Semantic diagnostics (JRX-M2-009 §18).
//!
//! Reuses the M1 unified [`ClassDiagnostic`] model; semantic findings add
//! instruction/frame location context. Codes follow the frozen `CV-SEM-*`
//! table registered in `docs/engineering/error-codes.md`, grouped by the
//! twelve diagnostic categories of JRX-M2-009 §18.2.

use crate::classfile::diagnostics::{ClassDiagnostic, DiagnosticSeverity};

/// Stable semantic diagnostic codes (JRX-M2-009 §18.2 categories).
pub mod codes {
    // InstructionSemantic
    /// Invalid operand for the instruction semantics.
    pub const SEM_INST_001: &str = "CV-SEM-INST-001";
    /// Instruction not allowed at this class version.
    pub const SEM_INST_002: &str = "CV-SEM-INST-002";
    /// Undefined or reserved opcode reached semantic evaluation.
    pub const SEM_INST_003: &str = "CV-SEM-INST-003";

    // OperandStack
    /// Operand stack underflow.
    pub const SEM_STACK_001: &str = "CV-SEM-STACK-001";
    /// Operand stack overflow (max_stack, slot accounting).
    pub const SEM_STACK_002: &str = "CV-SEM-STACK-002";
    /// Category mismatch in stack manipulation (dup/swap/pop2).
    pub const SEM_STACK_003: &str = "CV-SEM-STACK-003";
    /// Stack value type does not satisfy the instruction input.
    pub const SEM_STACK_004: &str = "CV-SEM-STACK-004";

    // LocalVariable
    /// Local index out of range (max_locals).
    pub const SEM_LOCAL_001: &str = "CV-SEM-LOCAL-001";
    /// Local type mismatch for load/store.
    pub const SEM_LOCAL_002: &str = "CV-SEM-LOCAL-002";
    /// Unusable or second-slot local accessed as a value.
    pub const SEM_LOCAL_003: &str = "CV-SEM-LOCAL-003";
    /// Local state invariant violated (e.g. orphan second slot).
    pub const SEM_LOCAL_004: &str = "CV-SEM-LOCAL-004";

    // FrameState
    /// Invalid initial frame (parameters vs max_locals).
    pub const SEM_FRAME_001: &str = "CV-SEM-FRAME-001";
    /// Frame transition failure.
    pub const SEM_FRAME_002: &str = "CV-SEM-FRAME-002";
    /// Incompatible frame merge at a join point.
    pub const SEM_FRAME_003: &str = "CV-SEM-FRAME-003";
    /// Propagation budget exhausted; derivation incomplete.
    pub const SEM_FRAME_004: &str = "CV-SEM-FRAME-004";

    // VerificationType
    /// Verification type mismatch.
    pub const SEM_TYPE_001: &str = "CV-SEM-TYPE-001";
    /// Incompatible types at a merge.
    pub const SEM_TYPE_002: &str = "CV-SEM-TYPE-002";
    /// Uninitialized object identity misuse.
    pub const SEM_TYPE_003: &str = "CV-SEM-TYPE-003";

    // Constructor
    /// Uninitialized this misuse.
    pub const SEM_CTOR_001: &str = "CV-SEM-CTOR-001";
    /// Invalid constructor invocation (super/this rules).
    pub const SEM_CTOR_002: &str = "CV-SEM-CTOR-002";
    /// Uninitialized object passed, returned or otherwise used.
    pub const SEM_CTOR_003: &str = "CV-SEM-CTOR-003";

    // MethodInvocation
    /// Invalid receiver type.
    pub const SEM_INVOKE_001: &str = "CV-SEM-INVOKE-001";
    /// Argument type or count mismatch.
    pub const SEM_INVOKE_002: &str = "CV-SEM-INVOKE-002";
    /// Invalid invokeinterface operands (count/zero).
    pub const SEM_INVOKE_003: &str = "CV-SEM-INVOKE-003";
    /// Invalid invokedynamic call site.
    pub const SEM_INVOKE_004: &str = "CV-SEM-INVOKE-004";

    // FieldAccess
    /// Invalid field reference or descriptor.
    pub const SEM_FIELD_001: &str = "CV-SEM-FIELD-001";
    /// Field access receiver or value type mismatch.
    pub const SEM_FIELD_002: &str = "CV-SEM-FIELD-002";

    // ExceptionHandler
    /// Invalid handler entry frame.
    pub const SEM_HANDLER_001: &str = "CV-SEM-HANDLER-001";
    /// Invalid catch type.
    pub const SEM_HANDLER_002: &str = "CV-SEM-HANDLER-002";

    // StackMapTable
    /// Invalid frame offset (boundary, order or range).
    pub const SEM_STACKMAP_001: &str = "CV-SEM-STACKMAP-001";
    /// Invalid frame structure (chop/append/capacity).
    pub const SEM_STACKMAP_002: &str = "CV-SEM-STACKMAP-002";
    /// Invalid verification_type_info (CP index or uninitialized target).
    pub const SEM_STACKMAP_003: &str = "CV-SEM-STACKMAP-003";
    /// Declared frame incompatible with the derived frame.
    pub const SEM_STACKMAP_004: &str = "CV-SEM-STACKMAP-004";
    /// Required stack map frame missing (version rule).
    pub const SEM_STACKMAP_005: &str = "CV-SEM-STACKMAP-005";

    // Metadata
    /// Class hierarchy metadata missing; relation is Unknown.
    pub const SEM_META_001: &str = "CV-SEM-META-001";
    /// Constant pool reference unresolved for semantics.
    pub const SEM_META_002: &str = "CV-SEM-META-002";

    // Unsupported
    /// Unsupported semantics (jsr/ret, legacy type inference).
    pub const SEM_UNS_001: &str = "CV-SEM-UNS-001";

    // Fatal internal (semantic engine)
    /// Semantic input precondition not satisfied.
    pub const SEM_ENG_001: &str = "CV-SEM-ENG-001";
    /// Semantic resource budget exhausted.
    pub const SEM_ENG_002: &str = "CV-SEM-ENG-002";
}

/// Location context for semantic findings (JRX-M2-009 §18.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SemanticDiagnosticContext {
    /// Method label (`Class.name:descriptor`).
    pub method: String,
    /// Instruction offset within the Code attribute, when known.
    pub instruction_offset: Option<u32>,
    /// Raw opcode byte, when known.
    pub opcode: Option<u8>,
    /// StackMapTable frame index, when applicable.
    pub frame_index: Option<usize>,
}

impl SemanticDiagnosticContext {
    /// Context for a method without a specific instruction.
    pub fn method(method: impl Into<String>) -> Self {
        Self {
            method: method.into(),
            ..Self::default()
        }
    }

    /// Attaches an instruction location.
    #[must_use]
    pub fn at_instruction(mut self, offset: u32, opcode: u8) -> Self {
        self.instruction_offset = Some(offset);
        self.opcode = Some(opcode);
        self
    }

    /// Attaches a StackMapTable frame index.
    #[must_use]
    pub fn at_frame(mut self, index: usize) -> Self {
        self.frame_index = Some(index);
        self
    }

    /// Renders the compact context label stored on the diagnostic.
    pub fn label(&self) -> String {
        let mut label = self.method.clone();
        if let Some(offset) = self.instruction_offset {
            label.push_str(&format!(" @ code+{offset}"));
        }
        if let Some(opcode) = self.opcode {
            label.push_str(&format!(" (0x{opcode:02X})"));
        }
        if let Some(index) = self.frame_index {
            label.push_str(&format!(" [frame {index}]"));
        }
        label
    }
}

/// Builds a semantic diagnostic with location context attached.
pub fn semantic_diagnostic(
    severity: DiagnosticSeverity,
    code: &str,
    message: impl Into<String>,
    context: &SemanticDiagnosticContext,
) -> ClassDiagnostic {
    let mut diagnostic =
        ClassDiagnostic::new(severity, code, message).with_context(context.label());
    if let Some(offset) = context.instruction_offset {
        diagnostic = diagnostic.with_code_offset(offset);
    }
    diagnostic
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_match_frozen_table() {
        assert_eq!(codes::SEM_INST_001, "CV-SEM-INST-001");
        assert_eq!(codes::SEM_STACK_004, "CV-SEM-STACK-004");
        assert_eq!(codes::SEM_LOCAL_004, "CV-SEM-LOCAL-004");
        assert_eq!(codes::SEM_FRAME_004, "CV-SEM-FRAME-004");
        assert_eq!(codes::SEM_CTOR_003, "CV-SEM-CTOR-003");
        assert_eq!(codes::SEM_INVOKE_004, "CV-SEM-INVOKE-004");
        assert_eq!(codes::SEM_STACKMAP_005, "CV-SEM-STACKMAP-005");
        assert_eq!(codes::SEM_UNS_001, "CV-SEM-UNS-001");
        assert_eq!(codes::SEM_ENG_002, "CV-SEM-ENG-002");
    }

    #[test]
    fn diagnostic_carries_instruction_location() {
        let context = SemanticDiagnosticContext::method("Test.m:(I)V").at_instruction(12, 0x60);
        let diagnostic = semantic_diagnostic(
            DiagnosticSeverity::Error,
            codes::SEM_STACK_001,
            "iadd needs two integers",
            &context,
        );
        assert_eq!(diagnostic.code_offset, Some(12));
        assert_eq!(
            diagnostic.context.as_deref(),
            Some("Test.m:(I)V @ code+12 (0x60)")
        );
        assert!(diagnostic.is_error());
    }

    #[test]
    fn frame_context_is_appended() {
        let context = SemanticDiagnosticContext::method("Test.m:()V").at_frame(3);
        assert_eq!(context.label(), "Test.m:()V [frame 3]");
    }
}
