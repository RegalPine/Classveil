//! Method semantic context (JRX-M2-007 §3–5).
//!
//! Owned static facts about the method under analysis, built once from
//! the M1 model. Identity is owner + name + descriptor, never the name
//! alone. Native/abstract methods without Code never reach this context
//! (the input adapter rejects them as Skipped).

use serde::Serialize;

use crate::classfile::descriptor::{MethodDescriptor, ReturnType, parse_method_descriptor};
use crate::classfile::structure::{ClassAccessFlags, method_flags};
use crate::classfile::version::ClassFileVersion;

use super::super::error::SemanticError;
use super::super::input::SemanticMethodInput;
use super::super::types::VerificationType;

/// Static class facts (JRX-M2-007 §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassContext {
    /// JVM internal name of the owning class.
    pub class_name: String,
    /// Super class internal name; `None` for java/lang/Object.
    pub super_class: Option<String>,
    /// Direct superinterface internal names.
    pub interfaces: Vec<String>,
    /// Class file version.
    pub version: ClassFileVersion,
    /// Class access flags.
    pub access_flags: ClassAccessFlags,
}

/// Full method identity (JRX-M2-007 §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodIdentity {
    /// Owning class internal name.
    pub owner: String,
    /// Method name (`<init>`/`<clinit>` included).
    pub name: String,
    /// Method descriptor text.
    pub descriptor: String,
}

/// Code attribute facts (JRX-M2-007 §3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct CodeContext {
    /// Declared maximum operand stack slots.
    pub max_stack: u16,
    /// Declared maximum local variable slots.
    pub max_locals: u16,
    /// Code array length in bytes.
    pub code_length: u32,
}

/// Method return type as a verification type (JRX-M2-007 §3.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum MethodReturnType {
    /// `V`: no value is produced.
    Void,
    /// A value of this verification type is produced.
    Value(VerificationType),
}

/// Everything the evaluator needs about one method.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodContext {
    /// Owning class facts.
    pub class_context: ClassContext,
    /// Method identity.
    pub identity: MethodIdentity,
    /// Parsed method descriptor.
    pub descriptor: MethodDescriptor,
    /// Raw method access flag bits.
    pub access_flags: u16,
    /// Code attribute facts.
    pub code: CodeContext,
    /// Return type.
    pub return_type: MethodReturnType,
}

impl MethodContext {
    /// Builds the context from adapted semantic input. Descriptor
    /// grammar was validated by M1; a failure here is an input error,
    /// never silently repaired.
    pub fn build(input: &SemanticMethodInput<'_>) -> Result<Self, SemanticError> {
        let class_file = input.class_file;
        let pool = &class_file.constant_pool;
        let class_name = class_file
            .class_name()
            .ok_or_else(|| SemanticError::InputNotReady {
                reason: "this_class does not resolve".to_string(),
            })?
            .to_string();
        let name = pool
            .utf8(input.method.name_index)
            .ok_or_else(|| SemanticError::InputNotReady {
                reason: "method name does not resolve".to_string(),
            })?
            .to_string();
        let descriptor_text = pool
            .utf8(input.method.descriptor_index)
            .ok_or_else(|| SemanticError::InputNotReady {
                reason: "method descriptor does not resolve".to_string(),
            })?
            .to_string();
        let descriptor = parse_method_descriptor(&descriptor_text).map_err(|error| {
            SemanticError::InputNotReady {
                reason: format!("method descriptor invalid: {error}"),
            }
        })?;
        let return_type = match &descriptor.return_type {
            ReturnType::Void => MethodReturnType::Void,
            ReturnType::Field(field) => {
                MethodReturnType::Value(VerificationType::from_field_type(field))
            }
        };
        let super_class = class_file
            .super_class
            .and_then(|index| pool.class_name(index))
            .map(str::to_string);
        let interfaces = class_file
            .interfaces
            .iter()
            .filter_map(|index| pool.class_name(*index))
            .map(str::to_string)
            .collect();
        Ok(Self {
            class_context: ClassContext {
                class_name: class_name.clone(),
                super_class,
                interfaces,
                version: input.version,
                access_flags: class_file.access_flags,
            },
            identity: MethodIdentity {
                owner: class_name,
                name,
                descriptor: descriptor_text,
            },
            descriptor,
            access_flags: input.method.access_flags,
            code: CodeContext {
                max_stack: input.code.max_stack,
                max_locals: input.code.max_locals,
                code_length: u32::try_from(input.code.code.len()).unwrap_or(u32::MAX),
            },
            return_type,
        })
    }

    /// ACC_STATIC.
    pub fn is_static(&self) -> bool {
        self.access_flags & method_flags::STATIC != 0
    }

    /// Whether this is an instance constructor (`<init>`).
    pub fn is_constructor(&self) -> bool {
        self.identity.name == "<init>"
    }

    /// Whether this is a static initializer (`<clinit>`).
    pub fn is_class_initializer(&self) -> bool {
        self.identity.name == "<clinit>"
    }

    /// Parameter verification types in declaration order.
    pub fn parameter_types(&self) -> Vec<VerificationType> {
        self.descriptor
            .parameters
            .iter()
            .map(VerificationType::from_field_type)
            .collect()
    }

    /// Diagnostic label `Owner.name:descriptor`.
    pub fn label(&self) -> String {
        format!(
            "{}.{}:{}",
            self.identity.owner, self.identity.name, self.identity.descriptor
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::input::adapt_method;

    fn context_for(flags: u16, name: &str, descriptor: &str) -> MethodContext {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            flags,
            name,
            descriptor,
            vec![("Code".to_string(), code_payload(4, 8, &[0xB1], &[], &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).unwrap();
        MethodContext::build(&input).unwrap()
    }

    #[test]
    fn identity_includes_owner_and_descriptor() {
        let context = context_for(0x0001, "m", "(IJLjava/lang/String;)D");
        assert_eq!(context.identity.owner, "Test");
        assert_eq!(context.identity.name, "m");
        assert_eq!(context.identity.descriptor, "(IJLjava/lang/String;)D");
        assert_eq!(context.label(), "Test.m:(IJLjava/lang/String;)D");
        assert!(!context.is_static());
        assert!(!context.is_constructor());
    }

    #[test]
    fn parameters_and_return_map_to_verification_types() {
        let context = context_for(0x0009, "execute", "(JDLjava/lang/String;)D");
        assert!(context.is_static());
        assert_eq!(
            context.parameter_types(),
            vec![
                VerificationType::Long,
                VerificationType::Double,
                VerificationType::object("java/lang/String"),
            ]
        );
        assert_eq!(
            context.return_type,
            MethodReturnType::Value(VerificationType::Double)
        );
        let void = context_for(0x0001, "m", "()V");
        assert_eq!(void.return_type, MethodReturnType::Void);
    }

    #[test]
    fn constructor_and_initializer_detected() {
        let ctor = context_for(0x0001, "<init>", "()V");
        assert!(ctor.is_constructor());
        let clinit = context_for(0x0008, "<clinit>", "()V");
        assert!(clinit.is_class_initializer());
        assert!(clinit.is_static());
    }

    #[test]
    fn code_context_comes_from_m1() {
        let context = context_for(0x0001, "m", "()V");
        assert_eq!(context.code.max_stack, 4);
        assert_eq!(context.code.max_locals, 8);
        assert_eq!(context.code.code_length, 1);
        assert_eq!(context.class_context.class_name, "Test");
        assert_eq!(
            context.class_context.super_class.as_deref(),
            Some("java/lang/Object")
        );
    }
}
