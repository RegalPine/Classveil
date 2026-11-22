//! Class, field and method structure (JRX-M1-005).
//!
//! Faithful structural model: constant pool indices are preserved, access
//! flags are typed at class level, and member descriptors are validated
//! against JVM grammar at parse time. Deeper cross-reference rules are
//! checked by the post-parse validator.

use serde::Serialize;

use super::attribute::{AttributeInfo, AttributeOwner, parse_attributes};
use super::binary::ClassReader;
use super::constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
use super::descriptor::{parse_field_descriptor, parse_method_descriptor, validate_member_name};
use super::diagnostics::DiagnosticCollector;
use super::error::ClassParseError;
use super::limits::{AllocationBudget, ParseLimits};
use super::version::ClassFileVersion;

/// Class-level access flags (JVMS table 4.1-B).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ClassAccessFlags(pub u16);

impl ClassAccessFlags {
    /// ACC_PUBLIC
    pub const PUBLIC: u16 = 0x0001;
    /// ACC_FINAL
    pub const FINAL: u16 = 0x0010;
    /// ACC_SUPER
    pub const SUPER: u16 = 0x0020;
    /// ACC_INTERFACE
    pub const INTERFACE: u16 = 0x0200;
    /// ACC_ABSTRACT
    pub const ABSTRACT: u16 = 0x0400;
    /// ACC_SYNTHETIC
    pub const SYNTHETIC: u16 = 0x1000;
    /// ACC_ANNOTATION
    pub const ANNOTATION: u16 = 0x2000;
    /// ACC_ENUM
    pub const ENUM: u16 = 0x4000;
    /// ACC_MODULE
    pub const MODULE: u16 = 0x8000;

    /// Raw flag bits.
    pub fn raw(self) -> u16 {
        self.0
    }

    /// Whether the given flag bit is set.
    pub fn contains(self, flag: u16) -> bool {
        self.0 & flag != 0
    }

    /// ACC_INTERFACE
    pub fn is_interface(self) -> bool {
        self.contains(Self::INTERFACE)
    }

    /// ACC_ABSTRACT
    pub fn is_abstract(self) -> bool {
        self.contains(Self::ABSTRACT)
    }

    /// ACC_ENUM
    pub fn is_enum(self) -> bool {
        self.contains(Self::ENUM)
    }

    /// ACC_ANNOTATION
    pub fn is_annotation(self) -> bool {
        self.contains(Self::ANNOTATION)
    }

    /// ACC_MODULE
    pub fn is_module(self) -> bool {
        self.contains(Self::MODULE)
    }

    /// ACC_SYNTHETIC
    pub fn is_synthetic(self) -> bool {
        self.contains(Self::SYNTHETIC)
    }
}

/// Field access flag bits (JVMS table 4.5-A).
pub mod field_flags {
    /// ACC_PUBLIC
    pub const PUBLIC: u16 = 0x0001;
    /// ACC_PRIVATE
    pub const PRIVATE: u16 = 0x0002;
    /// ACC_PROTECTED
    pub const PROTECTED: u16 = 0x0004;
    /// ACC_STATIC
    pub const STATIC: u16 = 0x0008;
    /// ACC_FINAL
    pub const FINAL: u16 = 0x0010;
    /// ACC_VOLATILE
    pub const VOLATILE: u16 = 0x0040;
    /// ACC_TRANSIENT
    pub const TRANSIENT: u16 = 0x0080;
    /// ACC_SYNTHETIC
    pub const SYNTHETIC: u16 = 0x1000;
    /// ACC_ENUM
    pub const ENUM: u16 = 0x4000;
}

/// Method access flag bits (JVMS table 4.6-A).
pub mod method_flags {
    /// ACC_PUBLIC
    pub const PUBLIC: u16 = 0x0001;
    /// ACC_PRIVATE
    pub const PRIVATE: u16 = 0x0002;
    /// ACC_PROTECTED
    pub const PROTECTED: u16 = 0x0004;
    /// ACC_STATIC
    pub const STATIC: u16 = 0x0008;
    /// ACC_FINAL
    pub const FINAL: u16 = 0x0010;
    /// ACC_SYNCHRONIZED
    pub const SYNCHRONIZED: u16 = 0x0020;
    /// ACC_BRIDGE
    pub const BRIDGE: u16 = 0x0040;
    /// ACC_VARARGS
    pub const VARARGS: u16 = 0x0080;
    /// ACC_NATIVE
    pub const NATIVE: u16 = 0x0100;
    /// ACC_ABSTRACT
    pub const ABSTRACT: u16 = 0x0400;
    /// ACC_STRICT
    pub const STRICT: u16 = 0x0800;
    /// ACC_SYNTHETIC
    pub const SYNTHETIC: u16 = 0x1000;
}

/// A parsed field with its original attribute list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldInfo {
    /// Raw access flag bits.
    pub access_flags: u16,
    /// Constant pool index of the field name (Utf8).
    pub name_index: ConstantPoolIndex,
    /// Constant pool index of the field descriptor (Utf8).
    pub descriptor_index: ConstantPoolIndex,
    /// Field attributes in file order.
    pub attributes: Vec<AttributeInfo>,
}

/// A parsed method with its original attribute list.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MethodInfo {
    /// Raw access flag bits.
    pub access_flags: u16,
    /// Constant pool index of the method name (Utf8).
    pub name_index: ConstantPoolIndex,
    /// Constant pool index of the method descriptor (Utf8).
    pub descriptor_index: ConstantPoolIndex,
    /// Method attributes in file order.
    pub attributes: Vec<AttributeInfo>,
}

/// The complete structural class model (JRX-M1-001 §5).
#[derive(Debug, Clone, Serialize)]
pub struct ClassFile {
    /// Version resolved from the header.
    pub version: ClassFileVersion,
    /// Parsed constant pool.
    pub constant_pool: ConstantPool,
    /// Class access flags.
    pub access_flags: ClassAccessFlags,
    /// Constant pool index of this class (Class entry).
    pub this_class: ConstantPoolIndex,
    /// Super class index; `None` only for `java/lang/Object` (index 0).
    pub super_class: Option<ConstantPoolIndex>,
    /// Direct superinterface indices in file order.
    pub interfaces: Vec<ConstantPoolIndex>,
    /// Fields in file order.
    pub fields: Vec<FieldInfo>,
    /// Methods in file order.
    pub methods: Vec<MethodInfo>,
    /// Class attributes in file order.
    pub attributes: Vec<AttributeInfo>,
}

impl ClassFile {
    /// Resolved internal name of this class.
    pub fn class_name(&self) -> Option<&str> {
        self.constant_pool.class_name(self.this_class)
    }

    /// Resolved name of a field.
    pub fn field_name(&self, field: &FieldInfo) -> Option<&str> {
        self.constant_pool.utf8(field.name_index)
    }

    /// Resolved descriptor text of a field.
    pub fn field_descriptor(&self, field: &FieldInfo) -> Option<&str> {
        self.constant_pool.utf8(field.descriptor_index)
    }

    /// Resolved name of a method.
    pub fn method_name(&self, method: &MethodInfo) -> Option<&str> {
        self.constant_pool.utf8(method.name_index)
    }

    /// Resolved descriptor text of a method.
    pub fn method_descriptor(&self, method: &MethodInfo) -> Option<&str> {
        self.constant_pool.utf8(method.descriptor_index)
    }
}

/// Parses the class structure following the constant pool.
pub fn parse_class_structure(
    reader: &mut ClassReader<'_>,
    constant_pool: ConstantPool,
    version: ClassFileVersion,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    collector: &mut DiagnosticCollector,
) -> Result<ClassFile, ClassParseError> {
    reader.set_context("ClassStructure");
    let access_flags = ClassAccessFlags(reader.read_u2()?);
    let this_class = ConstantPoolIndex(reader.read_u2()?);
    require_class_entry(&constant_pool, this_class, "this_class")?;
    let super_class_raw = reader.read_u2()?;
    let super_class = if super_class_raw == 0 {
        None
    } else {
        let index = ConstantPoolIndex(super_class_raw);
        require_class_entry(&constant_pool, index, "super_class")?;
        Some(index)
    };

    let interfaces_count = reader.read_u2()?;
    budget.charge(u64::from(interfaces_count) * 2)?;
    let mut interfaces = Vec::with_capacity(interfaces_count as usize);
    for _ in 0..interfaces_count {
        let index = ConstantPoolIndex(reader.read_u2()?);
        require_class_entry(&constant_pool, index, "interface")?;
        interfaces.push(index);
    }

    let fields = parse_members(
        reader,
        &constant_pool,
        AttributeOwner::Field,
        version,
        limits,
        budget,
        collector,
    )?;
    let methods = parse_members(
        reader,
        &constant_pool,
        AttributeOwner::Method,
        version,
        limits,
        budget,
        collector,
    )?;
    let attributes = parse_attributes(
        reader,
        AttributeOwner::Class,
        &constant_pool,
        version,
        limits,
        budget,
        collector,
    )?;

    Ok(ClassFile {
        version,
        constant_pool,
        access_flags,
        this_class,
        super_class,
        interfaces,
        fields: fields.into_iter().map(into_field).collect(),
        methods: methods.into_iter().map(into_method).collect(),
        attributes,
    })
}

struct Member {
    access_flags: u16,
    name_index: ConstantPoolIndex,
    descriptor_index: ConstantPoolIndex,
    attributes: Vec<AttributeInfo>,
}

fn into_field(member: Member) -> FieldInfo {
    FieldInfo {
        access_flags: member.access_flags,
        name_index: member.name_index,
        descriptor_index: member.descriptor_index,
        attributes: member.attributes,
    }
}

fn into_method(member: Member) -> MethodInfo {
    MethodInfo {
        access_flags: member.access_flags,
        name_index: member.name_index,
        descriptor_index: member.descriptor_index,
        attributes: member.attributes,
    }
}

fn parse_members(
    reader: &mut ClassReader<'_>,
    pool: &ConstantPool,
    owner: AttributeOwner,
    version: ClassFileVersion,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    collector: &mut DiagnosticCollector,
) -> Result<Vec<Member>, ClassParseError> {
    let is_method = owner == AttributeOwner::Method;
    reader.set_context(if is_method { "Methods" } else { "Fields" });
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<Member>() as u64)?;
    let mut members = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let access_flags = reader.read_u2()?;
        let name_index = ConstantPoolIndex(reader.read_u2()?);
        let descriptor_index = ConstantPoolIndex(reader.read_u2()?);

        let name = pool
            .utf8(name_index)
            .ok_or_else(|| ClassParseError::InvalidStructure {
                reason: format!(
                    "{} name index #{} does not resolve to Utf8",
                    owner.as_str(),
                    name_index.0
                ),
            })?;
        validate_member_name(name, is_method).map_err(|reason| {
            ClassParseError::InvalidStructure {
                reason: format!("{} name \"{name}\": {reason}", owner.as_str()),
            }
        })?;

        let descriptor =
            pool.utf8(descriptor_index)
                .ok_or_else(|| ClassParseError::InvalidStructure {
                    reason: format!(
                        "{} descriptor index #{} does not resolve to Utf8",
                        owner.as_str(),
                        descriptor_index.0
                    ),
                })?;
        if is_method {
            parse_method_descriptor(descriptor)?;
        } else {
            parse_field_descriptor(descriptor)?;
        }

        let attributes = parse_attributes(reader, owner, pool, version, limits, budget, collector)?;
        members.push(Member {
            access_flags,
            name_index,
            descriptor_index,
            attributes,
        });
    }
    Ok(members)
}

fn require_class_entry(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
    role: &str,
) -> Result<(), ClassParseError> {
    match pool.get(index) {
        Some(ConstantPoolEntry::Class { .. }) => Ok(()),
        _ => Err(ClassParseError::InvalidStructure {
            reason: format!("{role} index #{} does not reference a Class entry", index.0),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::header::parse_header;
    use crate::classfile::testutil::{ClassBuilder, code_payload};

    fn parse(bytes: &[u8]) -> Result<ClassFile, ClassParseError> {
        let mut reader = ClassReader::new(bytes);
        let header = parse_header(&mut reader)?;
        let mut budget = AllocationBudget::new(ParseLimits::default().max_total_allocation);
        let pool = crate::classfile::constant_pool::parse_constant_pool(
            &mut reader,
            header.version.major,
            &ParseLimits::default(),
            &mut budget,
        )?;
        parse_class_structure(
            &mut reader,
            pool,
            header.version,
            &ParseLimits::default(),
            &mut budget,
            &mut DiagnosticCollector::new(),
        )
    }

    #[test]
    fn parses_minimal_class() {
        let class = parse(&ClassBuilder::minimal().build()).unwrap();
        assert_eq!(class.class_name(), Some("Test"));
        assert_eq!(class.access_flags.raw(), 0x0021);
        assert!(class.super_class.is_some());
        assert!(class.fields.is_empty());
        assert!(class.methods.is_empty());
        assert!(class.attributes.is_empty());
    }

    #[test]
    fn parses_fields_and_methods_with_attributes() {
        let mut builder = ClassBuilder::minimal();
        builder.field(
            field_flags::PRIVATE | field_flags::STATIC | field_flags::FINAL,
            "COUNT",
            "I",
            vec![("ConstantValue".to_string(), vec![0, 5])],
        );
        builder.method(
            method_flags::PUBLIC,
            "<init>",
            "()V",
            vec![("Code".to_string(), code_payload(1, 1, &[0xB1], &[], &[]))],
        );
        builder.attribute("SourceFile", vec![0, 1]);
        let class = parse(&builder.build()).unwrap();
        assert_eq!(class.fields.len(), 1);
        assert_eq!(class.field_name(&class.fields[0]), Some("COUNT"));
        assert_eq!(class.field_descriptor(&class.fields[0]), Some("I"));
        assert_eq!(class.fields[0].attributes[0].name, "ConstantValue");
        assert_eq!(class.methods.len(), 1);
        assert_eq!(class.method_name(&class.methods[0]), Some("<init>"));
        assert_eq!(class.methods[0].attributes[0].name, "Code");
        assert_eq!(class.attributes[0].name, "SourceFile");
    }

    #[test]
    fn object_has_no_super_class() {
        let mut builder = ClassBuilder::minimal();
        builder.this_class = builder.class("java/lang/Object");
        builder.super_class = 0;
        let class = parse(&builder.build()).unwrap();
        assert!(class.super_class.is_none());
    }

    #[test]
    fn interfaces_are_parsed() {
        let mut builder = ClassBuilder::minimal();
        builder.access_flags = ClassAccessFlags::INTERFACE | ClassAccessFlags::ABSTRACT;
        let interface = builder.class("java/io/Serializable");
        builder.interfaces.push(interface);
        let class = parse(&builder.build()).unwrap();
        assert!(class.access_flags.is_interface());
        assert_eq!(class.interfaces.len(), 1);
        assert_eq!(
            class.constant_pool.class_name(class.interfaces[0]),
            Some("java/io/Serializable")
        );
    }

    #[test]
    fn invalid_this_class_is_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.this_class = 1; // Utf8 entry, not Class
        let error = parse(&builder.build()).unwrap_err();
        assert!(matches!(error, ClassParseError::InvalidStructure { .. }));
    }

    #[test]
    fn invalid_super_class_is_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.super_class = 1;
        assert!(parse(&builder.build()).is_err());
    }

    #[test]
    fn invalid_field_descriptor_is_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.field(0, "bad", "X", vec![]);
        let error = parse(&builder.build()).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-CLS-008");
    }

    #[test]
    fn invalid_method_descriptor_is_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.method(0, "bad", "(V)V", vec![]);
        assert_eq!(
            parse(&builder.build()).unwrap_err().code(),
            "CV-ENG-CLS-008"
        );
    }

    #[test]
    fn illegal_member_names_are_rejected() {
        let mut builder = ClassBuilder::minimal();
        builder.field(0, "a.b", "I", vec![]);
        assert!(parse(&builder.build()).is_err());

        let mut builder = ClassBuilder::minimal();
        builder.method(0, "a/b", "()V", vec![]);
        assert!(parse(&builder.build()).is_err());

        let mut builder = ClassBuilder::minimal();
        builder.field(0, "<init>", "I", vec![]);
        assert!(parse(&builder.build()).is_err());
    }

    #[test]
    fn class_flags_helpers() {
        let flags = ClassAccessFlags(
            ClassAccessFlags::PUBLIC
                | ClassAccessFlags::FINAL
                | ClassAccessFlags::SUPER
                | ClassAccessFlags::ENUM,
        );
        assert!(flags.contains(ClassAccessFlags::PUBLIC));
        assert!(flags.is_enum());
        assert!(!flags.is_interface());
        assert!(!flags.is_abstract());
        assert!(!flags.is_module());
        assert!(!flags.is_annotation());
        assert!(!flags.is_synthetic());
    }

    #[test]
    fn truncated_structure_reports_error() {
        let bytes = ClassBuilder::minimal().build();
        for cut in 8..bytes.len() {
            assert!(
                parse(&bytes[..cut]).is_err(),
                "expected failure at cut {cut}"
            );
        }
    }
}
