//! Semantic input adapter (JRX-M2-001 §4).
//!
//! Converts the M1 structural model into semantic input without touching
//! parser internals. Preconditions are checked explicitly; a method that
//! does not qualify is rejected with a structured reason (the validator
//! reports it as Skipped), never silently repaired.

use crate::classfile::attribute::{AttributeKind, KnownAttribute};
use crate::classfile::code::CodeAttribute;
use crate::classfile::structure::{ClassFile, MethodInfo};
use crate::classfile::version::ClassFileVersion;

/// Borrowed semantic input for one method (JRX-M2-001 §4.2).
#[derive(Debug, Clone, Copy)]
pub struct SemanticMethodInput<'a> {
    /// Owning class model.
    pub class_file: &'a ClassFile,
    /// Method structure.
    pub method: &'a MethodInfo,
    /// Code attribute with decoded instructions.
    pub code: &'a CodeAttribute,
    /// Class file version (immutable within one analysis).
    pub version: ClassFileVersion,
}

/// Why a method cannot enter semantic analysis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRejection {
    /// Method name is not a resolvable Utf8 entry.
    UnresolvedMethodName,
    /// Method descriptor is not a resolvable Utf8 entry.
    UnresolvedMethodDescriptor,
    /// No Code attribute (abstract/native method).
    NoCodeAttribute,
    /// Code present but bytecode decoding was disabled or not performed.
    BytecodeNotDecoded,
    /// Decoded instruction stream is empty.
    EmptyInstructionStream,
}

impl InputRejection {
    /// Human-readable rejection reason.
    pub fn reason(self) -> &'static str {
        match self {
            Self::UnresolvedMethodName => "method name index does not resolve to Utf8",
            Self::UnresolvedMethodDescriptor => "method descriptor index does not resolve to Utf8",
            Self::NoCodeAttribute => "method has no Code attribute",
            Self::BytecodeNotDecoded => "Code attribute bytecode is not decoded",
            Self::EmptyInstructionStream => "decoded instruction stream is empty",
        }
    }
}

/// Finds the Code attribute of a method, when present.
pub fn code_attribute(method: &MethodInfo) -> Option<&CodeAttribute> {
    method.attributes.iter().find_map(|attribute| {
        if let AttributeKind::Known(KnownAttribute::Code(code)) = &attribute.kind {
            Some(code)
        } else {
            None
        }
    })
}

/// Stable method label for diagnostics: `Class.name:descriptor`.
pub fn method_label(class_file: &ClassFile, method: &MethodInfo) -> String {
    let class = class_file.class_name().unwrap_or("<unknown>");
    let name = class_file
        .constant_pool
        .utf8(method.name_index)
        .unwrap_or("<unknown>");
    let descriptor = class_file
        .constant_pool
        .utf8(method.descriptor_index)
        .unwrap_or("<unknown>");
    format!("{class}.{name}:{descriptor}")
}

/// Checks semantic input preconditions (JRX-M2-001 §4.3) and adapts the
/// method. Structural errors detected by M1 are not re-checked or fixed
/// here; the caller must supply a successfully parsed class model.
pub fn adapt_method<'a>(
    class_file: &'a ClassFile,
    method: &'a MethodInfo,
) -> Result<SemanticMethodInput<'a>, InputRejection> {
    if class_file.constant_pool.utf8(method.name_index).is_none() {
        return Err(InputRejection::UnresolvedMethodName);
    }
    if class_file
        .constant_pool
        .utf8(method.descriptor_index)
        .is_none()
    {
        return Err(InputRejection::UnresolvedMethodDescriptor);
    }
    let code = code_attribute(method).ok_or(InputRejection::NoCodeAttribute)?;
    let decoded = code
        .bytecode
        .as_ref()
        .ok_or(InputRejection::BytecodeNotDecoded)?;
    if decoded.instructions.is_empty() {
        return Err(InputRejection::EmptyInstructionStream);
    }
    Ok(SemanticMethodInput {
        class_file,
        method,
        code,
        version: class_file.version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};

    fn parsed_class(with_code: bool, decode: bool) -> crate::classfile::structure::ClassFile {
        let mut builder = ClassBuilder::minimal();
        let attributes = if with_code {
            vec![("Code".to_string(), code_payload(1, 1, &[0xB1], &[], &[]))]
        } else {
            Vec::new()
        };
        // Abstract when there is no Code, so M1 structural rules hold.
        let flags = if with_code { 0x0001 } else { 0x0401 };
        builder.method(flags, "m", "()V", attributes);
        let options = ParseOptions {
            parse_bytecode: decode,
            ..ParseOptions::default()
        };
        ClassParser::parse(&builder.build(), &options)
            .expect("test class must parse")
            .class_file
    }

    #[test]
    fn decoded_method_adapts() {
        let class = parsed_class(true, true);
        let input = adapt_method(&class, &class.methods[0]).expect("adapter must accept");
        assert_eq!(input.version.major, 52);
        assert_eq!(input.code.code, vec![0xB1]);
        assert_eq!(method_label(&class, &class.methods[0]), "Test.m:()V");
    }

    #[test]
    fn abstract_method_is_rejected_as_no_code() {
        let class = parsed_class(false, true);
        assert_eq!(
            adapt_method(&class, &class.methods[0]).unwrap_err(),
            InputRejection::NoCodeAttribute
        );
    }

    #[test]
    fn undecoded_bytecode_is_rejected() {
        let class = parsed_class(true, false);
        assert_eq!(
            adapt_method(&class, &class.methods[0]).unwrap_err(),
            InputRejection::BytecodeNotDecoded
        );
    }

    #[test]
    fn rejection_reasons_are_stable() {
        assert_eq!(
            InputRejection::NoCodeAttribute.reason(),
            "method has no Code attribute"
        );
        assert_eq!(
            InputRejection::EmptyInstructionStream.reason(),
            "decoded instruction stream is empty"
        );
    }
}
