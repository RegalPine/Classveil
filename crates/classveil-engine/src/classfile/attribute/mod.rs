//! Attribute framework and typed dispatch (JRX-M1-006).
//!
//! Every attribute is parsed inside a length-isolated sub-reader so nested
//! parsing can never consume bytes beyond the declared region. Known
//! attributes are typed; unknown attributes are preserved losslessly (name,
//! length, offset, raw bytes). Owner, version and multiplicity violations
//! produce structured diagnostics while retaining the raw content safely.

pub mod annotation;
pub mod module;
pub mod simple;
pub mod stackmap;

use serde::Serialize;

use super::binary::ClassReader;
use super::code::{CodeAttribute, parse_code_attribute};
use super::constant_pool::{ConstantPool, ConstantPoolIndex};
use super::diagnostics::{DiagnosticCollector, codes};
use super::error::ClassParseError;
use super::limits::{AllocationBudget, ParseLimits};
use super::version::{ClassFileVersion, attribute_minimum_major};
use annotation::{
    AnnotationDefaultAttribute, AnnotationsAttribute, ParameterAnnotationsAttribute,
    TypeAnnotationsAttribute, parse_annotation_default, parse_annotations,
    parse_parameter_annotations, parse_type_annotations,
};
use module::{
    ModuleAttribute, ModuleMainClassAttribute, ModulePackagesAttribute, parse_module,
    parse_module_main_class, parse_module_packages,
};
use simple::{
    BootstrapMethodsAttribute, ConstantValueAttribute, EnclosingMethodAttribute,
    ExceptionsAttribute, InnerClassesAttribute, LineNumberTableAttribute,
    LocalVariableTableAttribute, MethodParametersAttribute, NestHostAttribute,
    NestMembersAttribute, PermittedSubclassesAttribute, RecordAttribute, SignatureAttribute,
    SourceFileAttribute, parse_bootstrap_methods, parse_constant_value, parse_enclosing_method,
    parse_exceptions, parse_inner_classes, parse_line_number_table, parse_local_variable_table,
    parse_method_parameters, parse_nest_host, parse_nest_members, parse_permitted_subclasses,
    parse_record, parse_signature, parse_source_file,
};
use stackmap::{StackMapTableAttribute, parse_stack_map_table};

/// Structure that owns an attribute (JRX-M1-006 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AttributeOwner {
    /// Class-level attribute list.
    Class,
    /// Field attribute list.
    Field,
    /// Method attribute list.
    Method,
    /// Code attribute nested list.
    Code,
    /// Record component attribute list.
    RecordComponent,
}

impl AttributeOwner {
    /// Static label used in diagnostics.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Class => "Class",
            Self::Field => "Field",
            Self::Method => "Method",
            Self::Code => "Code",
            Self::RecordComponent => "RecordComponent",
        }
    }

    fn context(self) -> &'static str {
        match self {
            Self::Class => "Class Attributes",
            Self::Field => "Field Attributes",
            Self::Method => "Method Attributes",
            Self::Code => "Code Attributes",
            Self::RecordComponent => "RecordComponent Attributes",
        }
    }
}

/// Owned raw attribute payload with its file offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RawAttributeData {
    /// Absolute file offset of the payload (after the 6-byte header).
    pub offset: u64,
    /// Original payload bytes.
    pub bytes: Vec<u8>,
}

/// An attribute whose name is not recognized; content is never interpreted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownAttribute {
    /// Preserved raw content and offset.
    pub raw_info: RawAttributeData,
}

/// Typed standard attributes (JRX-M1-006 §4.3).
///
/// NestHost/NestMembers extend the spec enum per the frozen version feature
/// gates (registered decision in the M1 plan).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum KnownAttribute {
    /// ConstantValue
    ConstantValue(ConstantValueAttribute),
    /// Code
    Code(CodeAttribute),
    /// StackMapTable (structure only; verification semantics are M2)
    StackMapTable(StackMapTableAttribute),
    /// Exceptions
    Exceptions(ExceptionsAttribute),
    /// InnerClasses
    InnerClasses(InnerClassesAttribute),
    /// EnclosingMethod
    EnclosingMethod(EnclosingMethodAttribute),
    /// Synthetic (zero-length marker)
    Synthetic,
    /// Deprecated (zero-length marker)
    Deprecated,
    /// Signature
    Signature(SignatureAttribute),
    /// SourceFile
    SourceFile(SourceFileAttribute),
    /// LineNumberTable
    LineNumberTable(LineNumberTableAttribute),
    /// LocalVariableTable
    LocalVariableTable(LocalVariableTableAttribute),
    /// LocalVariableTypeTable
    LocalVariableTypeTable(LocalVariableTableAttribute),
    /// BootstrapMethods
    BootstrapMethods(BootstrapMethodsAttribute),
    /// MethodParameters
    MethodParameters(MethodParametersAttribute),
    /// RuntimeVisibleAnnotations / RuntimeInvisibleAnnotations
    Annotations(AnnotationsAttribute),
    /// RuntimeVisibleParameterAnnotations / RuntimeInvisibleParameterAnnotations
    ParameterAnnotations(ParameterAnnotationsAttribute),
    /// AnnotationDefault
    AnnotationDefault(AnnotationDefaultAttribute),
    /// RuntimeVisibleTypeAnnotations / RuntimeInvisibleTypeAnnotations
    TypeAnnotations(TypeAnnotationsAttribute),
    /// Record
    Record(RecordAttribute),
    /// PermittedSubclasses
    PermittedSubclasses(PermittedSubclassesAttribute),
    /// Module
    Module(ModuleAttribute),
    /// ModulePackages
    ModulePackages(ModulePackagesAttribute),
    /// ModuleMainClass
    ModuleMainClass(ModuleMainClassAttribute),
    /// NestHost
    NestHost(NestHostAttribute),
    /// NestMembers
    NestMembers(NestMembersAttribute),
}

/// Typed or raw attribute content.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum AttributeKind {
    /// Recognized standard attribute with a typed model.
    Known(KnownAttribute),
    /// Unrecognized attribute, preserved as raw bytes.
    Unknown(UnknownAttribute),
}

/// One parsed attribute with header metadata.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AttributeInfo {
    /// Constant pool index of the attribute name.
    pub name_index: ConstantPoolIndex,
    /// Resolved attribute name.
    pub name: String,
    /// Declared payload length from the header.
    pub declared_length: u32,
    /// Absolute file offset of the attribute header.
    pub offset: u64,
    /// Typed or raw content.
    pub kind: AttributeKind,
}

/// Parses an attribute list within the current reader region.
pub fn parse_attributes(
    reader: &mut ClassReader<'_>,
    owner: AttributeOwner,
    pool: &ConstantPool,
    version: ClassFileVersion,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    collector: &mut DiagnosticCollector,
) -> Result<Vec<AttributeInfo>, ClassParseError> {
    reader.set_context(owner.context());
    let count = reader.read_u2()?;
    if u32::from(count) > limits.max_attributes {
        return Err(ClassParseError::ResourceLimitExceeded {
            resource: "attributes".to_string(),
        });
    }
    budget.charge(u64::from(count) * std::mem::size_of::<AttributeInfo>() as u64)?;
    let mut attributes = Vec::with_capacity(count as usize);
    let mut seen_known: Vec<String> = Vec::new();
    for _ in 0..count {
        let offset = reader.offset();
        let name_index = ConstantPoolIndex(reader.read_u2()?);
        let declared_length = reader.read_u4()?;
        let name = pool
            .utf8(name_index)
            .ok_or_else(|| ClassParseError::AttributeParseFailed {
                name: format!("#{}", name_index.0),
                offset,
                reason: "attribute name index does not resolve to a Utf8 entry".to_string(),
            })?
            .to_string();
        let mut region =
            reader.sub_reader_with_context(declared_length as usize, owner.context())?;
        budget.charge(u64::from(declared_length))?;
        let payload_offset = region.offset();

        let known = is_known_attribute(&name);
        let mut violation: Option<(&str, String)> = None;
        if known {
            if let Some(required_major) = attribute_minimum_major(&name)
                && version.major < required_major
            {
                violation = Some((
                    codes::VAL_ATT_003,
                    format!(
                        "attribute \"{name}\" requires major version >= {required_major}, found {}",
                        version.major
                    ),
                ));
            } else if !owner_allowed(&name, owner) {
                violation = Some((
                    codes::VAL_ATT_001,
                    format!(
                        "attribute \"{name}\" is not allowed on {} owner",
                        owner.as_str()
                    ),
                ));
            } else if seen_known.iter().any(|seen| seen == &name) {
                collector.push(
                    super::diagnostics::ClassDiagnostic::new(
                        super::diagnostics::DiagnosticSeverity::Error,
                        codes::VAL_ATT_002,
                        format!("duplicate attribute \"{name}\""),
                    )
                    .with_byte_offset(offset)
                    .with_context(owner.as_str()),
                );
            }
        }

        let kind = if let Some((code, message)) = violation {
            // Keep the content safely as raw data alongside the diagnostic.
            collector.push(
                super::diagnostics::ClassDiagnostic::new(
                    super::diagnostics::DiagnosticSeverity::Error,
                    code,
                    message,
                )
                .with_byte_offset(offset)
                .with_context(owner.as_str()),
            );
            raw_kind(&mut region, payload_offset, declared_length)?
        } else if known {
            if matches!(name.as_str(), "Synthetic" | "Deprecated") && declared_length != 0 {
                return Err(ClassParseError::AttributeParseFailed {
                    name: name.clone(),
                    offset,
                    reason: format!("{name} attribute_length must be 0, found {declared_length}"),
                });
            }
            let typed = parse_known_attribute(
                &name,
                &mut region,
                pool,
                version,
                limits,
                budget,
                collector,
            )?;
            if !region.is_empty() {
                return Err(ClassParseError::AttributeParseFailed {
                    name: name.clone(),
                    offset,
                    reason: format!(
                        "declared length {declared_length} not fully consumed ({} bytes left)",
                        region.remaining()
                    ),
                });
            }
            seen_known.push(name.clone());
            AttributeKind::Known(typed)
        } else {
            raw_kind(&mut region, payload_offset, declared_length)?
        };

        attributes.push(AttributeInfo {
            name_index,
            name,
            declared_length,
            offset,
            kind,
        });
    }
    Ok(attributes)
}

fn raw_kind(
    region: &mut ClassReader<'_>,
    payload_offset: u64,
    declared_length: u32,
) -> Result<AttributeKind, ClassParseError> {
    let bytes = region.read_bytes(declared_length as usize)?.to_vec();
    Ok(AttributeKind::Unknown(UnknownAttribute {
        raw_info: RawAttributeData {
            offset: payload_offset,
            bytes,
        },
    }))
}

/// Whether the attribute name is a recognized standard attribute.
pub fn is_known_attribute(name: &str) -> bool {
    matches!(
        name,
        "ConstantValue"
            | "Code"
            | "StackMapTable"
            | "Exceptions"
            | "InnerClasses"
            | "EnclosingMethod"
            | "Synthetic"
            | "Deprecated"
            | "Signature"
            | "SourceFile"
            | "LineNumberTable"
            | "LocalVariableTable"
            | "LocalVariableTypeTable"
            | "BootstrapMethods"
            | "MethodParameters"
            | "RuntimeVisibleAnnotations"
            | "RuntimeInvisibleAnnotations"
            | "RuntimeVisibleParameterAnnotations"
            | "RuntimeInvisibleParameterAnnotations"
            | "AnnotationDefault"
            | "RuntimeVisibleTypeAnnotations"
            | "RuntimeInvisibleTypeAnnotations"
            | "Record"
            | "PermittedSubclasses"
            | "Module"
            | "ModulePackages"
            | "ModuleMainClass"
            | "NestHost"
            | "NestMembers"
    )
}

/// Owner applicability matrix (JRX-M1-006 §3.2, JVMS per attribute).
fn owner_allowed(name: &str, owner: AttributeOwner) -> bool {
    use AttributeOwner::{Class, Code, Field, Method, RecordComponent};
    match name {
        "ConstantValue" => owner == Field,
        "Code" => owner == Method,
        "StackMapTable" | "LineNumberTable" | "LocalVariableTable" | "LocalVariableTypeTable" => {
            owner == Code
        }
        "Exceptions"
        | "MethodParameters"
        | "RuntimeVisibleParameterAnnotations"
        | "RuntimeInvisibleParameterAnnotations"
        | "AnnotationDefault" => owner == Method,
        "InnerClasses"
        | "EnclosingMethod"
        | "SourceFile"
        | "BootstrapMethods"
        | "Record"
        | "PermittedSubclasses"
        | "Module"
        | "ModulePackages"
        | "ModuleMainClass"
        | "NestHost"
        | "NestMembers" => owner == Class,
        "Synthetic"
        | "Deprecated"
        | "Signature"
        | "RuntimeVisibleAnnotations"
        | "RuntimeInvisibleAnnotations"
        | "RuntimeVisibleTypeAnnotations"
        | "RuntimeInvisibleTypeAnnotations" => {
            matches!(owner, Class | Field | Method | RecordComponent)
        }
        _ => true,
    }
}

fn parse_known_attribute(
    name: &str,
    region: &mut ClassReader<'_>,
    pool: &ConstantPool,
    version: ClassFileVersion,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    collector: &mut DiagnosticCollector,
) -> Result<KnownAttribute, ClassParseError> {
    let known = match name {
        "ConstantValue" => KnownAttribute::ConstantValue(parse_constant_value(region)?),
        "Code" => KnownAttribute::Code(parse_code_attribute(
            region, pool, version, limits, budget, collector,
        )?),
        "StackMapTable" => KnownAttribute::StackMapTable(parse_stack_map_table(region, budget)?),
        "Exceptions" => KnownAttribute::Exceptions(parse_exceptions(region, budget)?),
        "InnerClasses" => KnownAttribute::InnerClasses(parse_inner_classes(region, budget)?),
        "EnclosingMethod" => KnownAttribute::EnclosingMethod(parse_enclosing_method(region)?),
        "Synthetic" => KnownAttribute::Synthetic,
        "Deprecated" => KnownAttribute::Deprecated,
        "Signature" => KnownAttribute::Signature(parse_signature(region)?),
        "SourceFile" => KnownAttribute::SourceFile(parse_source_file(region)?),
        "LineNumberTable" => {
            KnownAttribute::LineNumberTable(parse_line_number_table(region, budget)?)
        }
        "LocalVariableTable" => {
            KnownAttribute::LocalVariableTable(parse_local_variable_table(region, budget)?)
        }
        "LocalVariableTypeTable" => {
            KnownAttribute::LocalVariableTypeTable(parse_local_variable_table(region, budget)?)
        }
        "BootstrapMethods" => {
            KnownAttribute::BootstrapMethods(parse_bootstrap_methods(region, budget)?)
        }
        "MethodParameters" => {
            KnownAttribute::MethodParameters(parse_method_parameters(region, budget)?)
        }
        "RuntimeVisibleAnnotations" | "RuntimeInvisibleAnnotations" => {
            KnownAttribute::Annotations(parse_annotations(region, limits, budget)?)
        }
        "RuntimeVisibleParameterAnnotations" | "RuntimeInvisibleParameterAnnotations" => {
            KnownAttribute::ParameterAnnotations(parse_parameter_annotations(
                region, limits, budget,
            )?)
        }
        "AnnotationDefault" => {
            KnownAttribute::AnnotationDefault(parse_annotation_default(region, limits, budget)?)
        }
        "RuntimeVisibleTypeAnnotations" | "RuntimeInvisibleTypeAnnotations" => {
            KnownAttribute::TypeAnnotations(parse_type_annotations(region, limits, budget)?)
        }
        "Record" => KnownAttribute::Record(parse_record(
            region, pool, version, limits, budget, collector,
        )?),
        "PermittedSubclasses" => {
            KnownAttribute::PermittedSubclasses(parse_permitted_subclasses(region, budget)?)
        }
        "Module" => KnownAttribute::Module(parse_module(region, budget)?),
        "ModulePackages" => KnownAttribute::ModulePackages(parse_module_packages(region, budget)?),
        "ModuleMainClass" => KnownAttribute::ModuleMainClass(parse_module_main_class(region)?),
        "NestHost" => KnownAttribute::NestHost(parse_nest_host(region)?),
        "NestMembers" => KnownAttribute::NestMembers(parse_nest_members(region, budget)?),
        // Guarded by is_known_attribute; fail explicitly if the guard drifts.
        _ => {
            return Err(ClassParseError::AttributeParseFailed {
                name: name.to_string(),
                offset: region.offset(),
                reason: "attribute dispatch guard violated".to_string(),
            });
        }
    };
    Ok(known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::testutil::ClassBuilder;

    fn pool_with(names: &[&str]) -> ConstantPool {
        let mut builder = ClassBuilder::minimal();
        for name in names {
            builder.utf8(name);
        }
        let bytes = builder.build();
        let mut reader = ClassReader::new(&bytes);
        crate::classfile::header::parse_header(&mut reader).unwrap();
        let mut budget = AllocationBudget::new(1024 * 1024);
        crate::classfile::constant_pool::parse_constant_pool(
            &mut reader,
            52,
            &ParseLimits::default(),
            &mut budget,
        )
        .unwrap()
    }

    fn index_of(pool: &ConstantPool, text: &str) -> u16 {
        pool.entries()
            .find(|(_, e)| {
                matches!(e, crate::classfile::ConstantPoolEntry::Utf8 { value, .. } if value == text)
            })
            .map(|(i, _)| i.0)
            .unwrap()
    }

    fn attribute_list(entries: &[(u16, &[u8])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(entries.len() as u16).to_be_bytes());
        for (name_index, payload) in entries {
            bytes.extend_from_slice(&name_index.to_be_bytes());
            bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            bytes.extend_from_slice(payload);
        }
        bytes
    }

    fn parse_list(
        bytes: &[u8],
        owner: AttributeOwner,
        pool: &ConstantPool,
        major: u16,
    ) -> (
        Result<Vec<AttributeInfo>, ClassParseError>,
        DiagnosticCollector,
    ) {
        let mut reader = ClassReader::new(bytes);
        let mut budget = AllocationBudget::new(1024 * 1024);
        let mut collector = DiagnosticCollector::new();
        let result = parse_attributes(
            &mut reader,
            owner,
            pool,
            ClassFileVersion::new(major, 0),
            &ParseLimits::default(),
            &mut budget,
            &mut collector,
        );
        (result, collector)
    }

    #[test]
    fn preserves_unknown_attributes_losslessly() {
        let pool = pool_with(&["CustomAttr"]);
        let name_index = index_of(&pool, "CustomAttr");
        let bytes = attribute_list(&[(name_index, &[1, 2, 3])]);
        let (result, collector) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        let attributes = result.unwrap();
        assert!(!collector.has_errors());
        let attribute = &attributes[0];
        assert_eq!(attribute.name, "CustomAttr");
        assert_eq!(attribute.declared_length, 3);
        assert_eq!(attribute.offset, 2);
        match &attribute.kind {
            AttributeKind::Unknown(unknown) => {
                assert_eq!(unknown.raw_info.bytes, vec![1, 2, 3]);
                assert_eq!(unknown.raw_info.offset, 8);
            }
            other => panic!("expected unknown kind: {other:?}"),
        }
    }

    #[test]
    fn typed_dispatch_source_file_and_signature() {
        let pool = pool_with(&["SourceFile", "Signature"]);
        let bytes = attribute_list(&[
            (index_of(&pool, "SourceFile"), &[0, 9]),
            (index_of(&pool, "Signature"), &[0, 10]),
        ]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        let attributes = result.unwrap();
        assert!(matches!(
            attributes[0].kind,
            AttributeKind::Known(KnownAttribute::SourceFile(_))
        ));
        assert!(matches!(
            attributes[1].kind,
            AttributeKind::Known(KnownAttribute::Signature(_))
        ));
    }

    #[test]
    fn synthetic_must_be_zero_length() {
        let pool = pool_with(&["Synthetic"]);
        let bytes = attribute_list(&[(index_of(&pool, "Synthetic"), &[0])]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        assert_eq!(result.unwrap_err().code(), "CV-ENG-ATT-001");

        let bytes = attribute_list(&[(index_of(&pool, "Synthetic"), &[])]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Method, &pool, 52);
        assert!(matches!(
            result.unwrap()[0].kind,
            AttributeKind::Known(KnownAttribute::Synthetic)
        ));
    }

    #[test]
    fn owner_violation_keeps_raw_and_diagnoses() {
        let pool = pool_with(&["SourceFile"]);
        // SourceFile on a field is not allowed.
        let bytes = attribute_list(&[(index_of(&pool, "SourceFile"), &[0, 1])]);
        let (result, collector) = parse_list(&bytes, AttributeOwner::Field, &pool, 52);
        let attributes = result.unwrap();
        assert!(collector.has_errors());
        assert!(collector.iter().any(|d| d.code == "CV-VAL-ATT-001"));
        assert!(matches!(attributes[0].kind, AttributeKind::Unknown(_)));
    }

    #[test]
    fn version_violation_keeps_raw_and_diagnoses() {
        let pool = pool_with(&["Record"]);
        let bytes = attribute_list(&[(index_of(&pool, "Record"), &[0, 0])]);
        // Record requires Java 16 (60); parse as Java 8.
        let (result, collector) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        let attributes = result.unwrap();
        assert!(collector.iter().any(|d| d.code == "CV-VAL-ATT-003"));
        assert!(matches!(attributes[0].kind, AttributeKind::Unknown(_)));
    }

    #[test]
    fn duplicate_known_attribute_diagnoses() {
        let pool = pool_with(&["SourceFile"]);
        let index = index_of(&pool, "SourceFile");
        let bytes = attribute_list(&[(index, &[0, 1]), (index, &[0, 2])]);
        let (result, collector) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        let attributes = result.unwrap();
        assert_eq!(attributes.len(), 2);
        assert!(collector.iter().any(|d| d.code == "CV-VAL-ATT-002"));
    }

    #[test]
    fn unconsumed_region_is_fatal() {
        let pool = pool_with(&["SourceFile"]);
        // SourceFile payload must be 2 bytes; give 3.
        let bytes = attribute_list(&[(index_of(&pool, "SourceFile"), &[0, 1, 0])]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        let error = result.unwrap_err();
        assert_eq!(error.code(), "CV-ENG-ATT-001");
        assert!(error.to_string().contains("not fully consumed"));
    }

    #[test]
    fn invalid_name_index_is_fatal() {
        let pool = pool_with(&[]);
        let bytes = attribute_list(&[(999, &[0])]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        assert_eq!(result.unwrap_err().code(), "CV-ENG-ATT-001");
    }

    #[test]
    fn length_beyond_input_is_truncation() {
        let pool = pool_with(&["X"]);
        let name_index = index_of(&pool, "X");
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&1u16.to_be_bytes());
        bytes.extend_from_slice(&name_index.to_be_bytes());
        bytes.extend_from_slice(&100u32.to_be_bytes());
        bytes.extend_from_slice(&[0u8; 4]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Field, &pool, 52);
        assert!(matches!(
            result.unwrap_err(),
            ClassParseError::TruncatedInput { .. }
        ));
    }

    #[test]
    fn zero_length_unknown_attribute_is_preserved() {
        let pool = pool_with(&["CustomEmpty"]);
        let bytes = attribute_list(&[(index_of(&pool, "CustomEmpty"), &[])]);
        let (result, _) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        let attributes = result.unwrap();
        assert_eq!(attributes[0].declared_length, 0);
        assert!(matches!(attributes[0].kind, AttributeKind::Unknown(_)));
    }

    #[test]
    fn nest_attributes_require_java_11() {
        let pool = pool_with(&["NestHost"]);
        let bytes = attribute_list(&[(index_of(&pool, "NestHost"), &[0, 3])]);
        let (ok, _) = parse_list(&bytes, AttributeOwner::Class, &pool, 55);
        assert!(matches!(
            ok.unwrap()[0].kind,
            AttributeKind::Known(KnownAttribute::NestHost(_))
        ));
        let (early, collector) = parse_list(&bytes, AttributeOwner::Class, &pool, 52);
        assert!(matches!(early.unwrap()[0].kind, AttributeKind::Unknown(_)));
        assert!(collector.has_errors());
    }
}
