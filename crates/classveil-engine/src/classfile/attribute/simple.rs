//! Simple typed standard attributes (JRX-M1-006 §6).
//!
//! Index fields stay as constant pool indices; reference kind checks are
//! performed by the post-parse validator. Zero-valued indices with special
//! JVMS semantics are modeled as `Option`.

use serde::Serialize;

use super::{AttributeInfo, AttributeOwner, parse_attributes};
use crate::classfile::binary::ClassReader;
use crate::classfile::constant_pool::{ConstantPool, ConstantPoolIndex};
use crate::classfile::diagnostics::DiagnosticCollector;
use crate::classfile::error::ClassParseError;
use crate::classfile::limits::{AllocationBudget, ParseLimits};
use crate::classfile::version::ClassFileVersion;

/// ConstantValue attribute (field constant).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConstantValueAttribute {
    /// Index of the constant entry holding the value.
    pub constantvalue_index: ConstantPoolIndex,
}

/// Parses a ConstantValue payload (must be exactly 2 bytes).
pub fn parse_constant_value(
    reader: &mut ClassReader<'_>,
) -> Result<ConstantValueAttribute, ClassParseError> {
    let attribute = ConstantValueAttribute {
        constantvalue_index: ConstantPoolIndex(reader.read_u2()?),
    };
    Ok(attribute)
}

/// Exceptions attribute (declared thrown exceptions).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExceptionsAttribute {
    /// Class entry indices of declared exceptions, in file order.
    pub exception_index_table: Vec<ConstantPoolIndex>,
}

/// Parses an Exceptions payload.
pub fn parse_exceptions(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<ExceptionsAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * 2)?;
    let mut exception_index_table = Vec::with_capacity(count as usize);
    for _ in 0..count {
        exception_index_table.push(ConstantPoolIndex(reader.read_u2()?));
    }
    Ok(ExceptionsAttribute {
        exception_index_table,
    })
}

/// One InnerClasses entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InnerClassEntry {
    /// Class entry of the inner class.
    pub inner_class_info_index: ConstantPoolIndex,
    /// Outer class; `None` (index 0) for anonymous/local classes per JVMS.
    pub outer_class_info_index: Option<ConstantPoolIndex>,
    /// Simple name; `None` (index 0) for anonymous classes.
    pub inner_name_index: Option<ConstantPoolIndex>,
    /// Inner class access flags.
    pub inner_class_access_flags: u16,
}

/// InnerClasses attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InnerClassesAttribute {
    /// Inner class entries in file order.
    pub classes: Vec<InnerClassEntry>,
}

/// Parses an InnerClasses payload.
pub fn parse_inner_classes(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<InnerClassesAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<InnerClassEntry>() as u64)?;
    let mut classes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let inner_class_info_index = ConstantPoolIndex(reader.read_u2()?);
        let outer_raw = reader.read_u2()?;
        let name_raw = reader.read_u2()?;
        classes.push(InnerClassEntry {
            inner_class_info_index,
            outer_class_info_index: (outer_raw != 0).then_some(ConstantPoolIndex(outer_raw)),
            inner_name_index: (name_raw != 0).then_some(ConstantPoolIndex(name_raw)),
            inner_class_access_flags: reader.read_u2()?,
        });
    }
    Ok(InnerClassesAttribute { classes })
}

/// EnclosingMethod attribute (local/anonymous class context).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EnclosingMethodAttribute {
    /// Class entry of the enclosing class.
    pub class_index: ConstantPoolIndex,
    /// NameAndType of the enclosing method; `None` (index 0) when absent.
    pub method_index: Option<ConstantPoolIndex>,
}

/// Parses an EnclosingMethod payload (must be exactly 4 bytes).
pub fn parse_enclosing_method(
    reader: &mut ClassReader<'_>,
) -> Result<EnclosingMethodAttribute, ClassParseError> {
    let class_index = ConstantPoolIndex(reader.read_u2()?);
    let method_raw = reader.read_u2()?;
    Ok(EnclosingMethodAttribute {
        class_index,
        method_index: (method_raw != 0).then_some(ConstantPoolIndex(method_raw)),
    })
}

/// Signature attribute (generic signature, kept as index).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignatureAttribute {
    /// Utf8 entry holding the generic signature.
    pub signature_index: ConstantPoolIndex,
}

/// Parses a Signature payload (must be exactly 2 bytes).
pub fn parse_signature(
    reader: &mut ClassReader<'_>,
) -> Result<SignatureAttribute, ClassParseError> {
    Ok(SignatureAttribute {
        signature_index: ConstantPoolIndex(reader.read_u2()?),
    })
}

/// SourceFile attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceFileAttribute {
    /// Utf8 entry holding the source file name.
    pub sourcefile_index: ConstantPoolIndex,
}

/// Parses a SourceFile payload (must be exactly 2 bytes).
pub fn parse_source_file(
    reader: &mut ClassReader<'_>,
) -> Result<SourceFileAttribute, ClassParseError> {
    Ok(SourceFileAttribute {
        sourcefile_index: ConstantPoolIndex(reader.read_u2()?),
    })
}

/// One LineNumberTable entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineNumberEntry {
    /// Code offset where the line starts.
    pub start_pc: u16,
    /// Source line number.
    pub line_number: u16,
}

/// LineNumberTable attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LineNumberTableAttribute {
    /// Line mappings in file order.
    pub entries: Vec<LineNumberEntry>,
}

/// Parses a LineNumberTable payload.
pub fn parse_line_number_table(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<LineNumberTableAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * 4)?;
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        entries.push(LineNumberEntry {
            start_pc: reader.read_u2()?,
            line_number: reader.read_u2()?,
        });
    }
    Ok(LineNumberTableAttribute { entries })
}

/// One LocalVariableTable / LocalVariableTypeTable entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalVariableEntry {
    /// Code offset where the variable scope starts.
    pub start_pc: u16,
    /// Scope length in code bytes.
    pub length: u16,
    /// Utf8 entry of the variable name.
    pub name_index: ConstantPoolIndex,
    /// Utf8 entry of the descriptor (or generic signature for LVTT).
    pub descriptor_index: ConstantPoolIndex,
    /// Local variable slot index.
    pub index: u16,
}

/// LocalVariableTable or LocalVariableTypeTable attribute (same layout).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalVariableTableAttribute {
    /// Variable entries in file order.
    pub entries: Vec<LocalVariableEntry>,
}

/// Parses a LocalVariableTable / LocalVariableTypeTable payload.
pub fn parse_local_variable_table(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<LocalVariableTableAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<LocalVariableEntry>() as u64)?;
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        entries.push(LocalVariableEntry {
            start_pc: reader.read_u2()?,
            length: reader.read_u2()?,
            name_index: ConstantPoolIndex(reader.read_u2()?),
            descriptor_index: ConstantPoolIndex(reader.read_u2()?),
            index: reader.read_u2()?,
        });
    }
    Ok(LocalVariableTableAttribute { entries })
}

/// One BootstrapMethods entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BootstrapMethod {
    /// MethodHandle entry of the bootstrap method.
    pub bootstrap_method_ref: ConstantPoolIndex,
    /// Static argument constant indices.
    pub bootstrap_arguments: Vec<ConstantPoolIndex>,
}

/// BootstrapMethods attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BootstrapMethodsAttribute {
    /// Bootstrap methods in file order.
    pub methods: Vec<BootstrapMethod>,
}

/// Parses a BootstrapMethods payload.
pub fn parse_bootstrap_methods(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<BootstrapMethodsAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<BootstrapMethod>() as u64)?;
    let mut methods = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let bootstrap_method_ref = ConstantPoolIndex(reader.read_u2()?);
        let argument_count = reader.read_u2()?;
        budget.charge(u64::from(argument_count) * 2)?;
        let mut bootstrap_arguments = Vec::with_capacity(argument_count as usize);
        for _ in 0..argument_count {
            bootstrap_arguments.push(ConstantPoolIndex(reader.read_u2()?));
        }
        methods.push(BootstrapMethod {
            bootstrap_method_ref,
            bootstrap_arguments,
        });
    }
    Ok(BootstrapMethodsAttribute { methods })
}

/// One MethodParameters entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodParameter {
    /// Utf8 entry of the parameter name; `None` (index 0) when absent.
    pub name_index: Option<ConstantPoolIndex>,
    /// Parameter access flags (final/synthetic/mandated).
    pub access_flags: u16,
}

/// MethodParameters attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodParametersAttribute {
    /// Parameters in declaration order.
    pub parameters: Vec<MethodParameter>,
}

/// Parses a MethodParameters payload (count is u1).
pub fn parse_method_parameters(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<MethodParametersAttribute, ClassParseError> {
    let count = reader.read_u1()?;
    budget.charge(u64::from(count) * 4)?;
    let mut parameters = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let name_raw = reader.read_u2()?;
        parameters.push(MethodParameter {
            name_index: (name_raw != 0).then_some(ConstantPoolIndex(name_raw)),
            access_flags: reader.read_u2()?,
        });
    }
    Ok(MethodParametersAttribute { parameters })
}

/// One Record component.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordComponent {
    /// Utf8 entry of the component name.
    pub name_index: ConstantPoolIndex,
    /// Utf8 entry of the component descriptor.
    pub descriptor_index: ConstantPoolIndex,
    /// Component attributes in file order.
    pub attributes: Vec<AttributeInfo>,
}

/// Record attribute.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordAttribute {
    /// Record components in declaration order.
    pub components: Vec<RecordComponent>,
}

/// Parses a Record payload, including component attribute lists.
pub fn parse_record(
    reader: &mut ClassReader<'_>,
    pool: &ConstantPool,
    version: ClassFileVersion,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    collector: &mut DiagnosticCollector,
) -> Result<RecordAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<RecordComponent>() as u64)?;
    let mut components = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let name_index = ConstantPoolIndex(reader.read_u2()?);
        let descriptor_index = ConstantPoolIndex(reader.read_u2()?);
        let attributes = parse_attributes(
            reader,
            AttributeOwner::RecordComponent,
            pool,
            version,
            limits,
            budget,
            collector,
        )?;
        components.push(RecordComponent {
            name_index,
            descriptor_index,
            attributes,
        });
    }
    Ok(RecordAttribute { components })
}

/// PermittedSubclasses attribute (sealed class permits).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PermittedSubclassesAttribute {
    /// Class entry indices of permitted subclasses.
    pub classes: Vec<ConstantPoolIndex>,
}

/// Parses a PermittedSubclasses payload.
pub fn parse_permitted_subclasses(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<PermittedSubclassesAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * 2)?;
    let mut classes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        classes.push(ConstantPoolIndex(reader.read_u2()?));
    }
    Ok(PermittedSubclassesAttribute { classes })
}

/// NestHost attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NestHostAttribute {
    /// Class entry of the nest host.
    pub host_class_index: ConstantPoolIndex,
}

/// Parses a NestHost payload (must be exactly 2 bytes).
pub fn parse_nest_host(reader: &mut ClassReader<'_>) -> Result<NestHostAttribute, ClassParseError> {
    Ok(NestHostAttribute {
        host_class_index: ConstantPoolIndex(reader.read_u2()?),
    })
}

/// NestMembers attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NestMembersAttribute {
    /// Class entry indices of nest members.
    pub classes: Vec<ConstantPoolIndex>,
}

/// Parses a NestMembers payload.
pub fn parse_nest_members(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<NestMembersAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * 2)?;
    let mut classes = Vec::with_capacity(count as usize);
    for _ in 0..count {
        classes.push(ConstantPoolIndex(reader.read_u2()?));
    }
    Ok(NestMembersAttribute { classes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader_of(bytes: &[u8]) -> ClassReader<'_> {
        ClassReader::new(bytes)
    }

    fn budget() -> AllocationBudget {
        AllocationBudget::new(1024 * 1024)
    }

    #[test]
    fn constant_value_reads_index() {
        let attribute = parse_constant_value(&mut reader_of(&[0, 7])).unwrap();
        assert_eq!(attribute.constantvalue_index, ConstantPoolIndex(7));
    }

    #[test]
    fn exceptions_reads_table() {
        let attribute =
            parse_exceptions(&mut reader_of(&[0, 2, 0, 3, 0, 4]), &mut budget()).unwrap();
        assert_eq!(
            attribute.exception_index_table,
            vec![ConstantPoolIndex(3), ConstantPoolIndex(4)]
        );
    }

    #[test]
    fn inner_classes_zero_indices_are_special() {
        // one entry: inner=#5, outer=0, name=0, flags=0x0008
        let bytes = [0, 1, 0, 5, 0, 0, 0, 0, 0, 8];
        let attribute = parse_inner_classes(&mut reader_of(&bytes), &mut budget()).unwrap();
        assert_eq!(attribute.classes.len(), 1);
        assert!(attribute.classes[0].outer_class_info_index.is_none());
        assert!(attribute.classes[0].inner_name_index.is_none());
        assert_eq!(attribute.classes[0].inner_class_access_flags, 8);
    }

    #[test]
    fn enclosing_method_zero_method_is_none() {
        let attribute = parse_enclosing_method(&mut reader_of(&[0, 5, 0, 0])).unwrap();
        assert_eq!(attribute.class_index, ConstantPoolIndex(5));
        assert!(attribute.method_index.is_none());
        let attribute = parse_enclosing_method(&mut reader_of(&[0, 5, 0, 9])).unwrap();
        assert_eq!(attribute.method_index, Some(ConstantPoolIndex(9)));
    }

    #[test]
    fn line_number_table_entries() {
        let bytes = [0, 2, 0, 0, 0, 10, 0, 5, 0, 11];
        let attribute = parse_line_number_table(&mut reader_of(&bytes), &mut budget()).unwrap();
        assert_eq!(attribute.entries[0].start_pc, 0);
        assert_eq!(attribute.entries[0].line_number, 10);
        assert_eq!(attribute.entries[1].start_pc, 5);
    }

    #[test]
    fn local_variable_table_entries() {
        let bytes = [0, 1, 0, 2, 0, 6, 0, 3, 0, 4, 0, 1];
        let attribute = parse_local_variable_table(&mut reader_of(&bytes), &mut budget()).unwrap();
        let entry = &attribute.entries[0];
        assert_eq!(entry.start_pc, 2);
        assert_eq!(entry.length, 6);
        assert_eq!(entry.name_index, ConstantPoolIndex(3));
        assert_eq!(entry.descriptor_index, ConstantPoolIndex(4));
        assert_eq!(entry.index, 1);
    }

    #[test]
    fn bootstrap_methods_with_arguments() {
        let bytes = [0, 1, 0, 8, 0, 2, 0, 9, 0, 10];
        let attribute = parse_bootstrap_methods(&mut reader_of(&bytes), &mut budget()).unwrap();
        assert_eq!(
            attribute.methods[0].bootstrap_method_ref,
            ConstantPoolIndex(8)
        );
        assert_eq!(
            attribute.methods[0].bootstrap_arguments,
            vec![ConstantPoolIndex(9), ConstantPoolIndex(10)]
        );
    }

    #[test]
    fn method_parameters_u1_count_and_optional_name() {
        let mut bytes = vec![2u8];
        bytes.extend([0, 5]);
        bytes.extend(&0x0010u16.to_be_bytes());
        bytes.extend([0, 0]);
        bytes.extend(&0x8000u16.to_be_bytes());
        let attribute = parse_method_parameters(&mut reader_of(&bytes), &mut budget()).unwrap();
        assert_eq!(attribute.parameters.len(), 2);
        assert_eq!(
            attribute.parameters[0].name_index,
            Some(ConstantPoolIndex(5))
        );
        assert!(attribute.parameters[1].name_index.is_none());
        assert_eq!(attribute.parameters[1].access_flags, 0x8000);
    }

    #[test]
    fn permitted_subclasses_and_nest_members() {
        let bytes = [0, 2, 0, 3, 0, 4];
        let permitted = parse_permitted_subclasses(&mut reader_of(&bytes), &mut budget()).unwrap();
        assert_eq!(permitted.classes.len(), 2);
        let members = parse_nest_members(&mut reader_of(&bytes), &mut budget()).unwrap();
        assert_eq!(members.classes, permitted.classes);
        let host = parse_nest_host(&mut reader_of(&[0, 3])).unwrap();
        assert_eq!(host.host_class_index, ConstantPoolIndex(3));
    }

    #[test]
    fn truncated_payloads_fail() {
        assert!(parse_exceptions(&mut reader_of(&[0, 5, 0, 3]), &mut budget()).is_err());
        assert!(parse_constant_value(&mut reader_of(&[0])).is_err());
        assert!(parse_line_number_table(&mut reader_of(&[0, 1, 0, 0]), &mut budget()).is_err());
    }

    #[test]
    fn empty_lists_are_valid() {
        let attribute = parse_exceptions(&mut reader_of(&[0, 0]), &mut budget()).unwrap();
        assert!(attribute.exception_index_table.is_empty());
        let attribute = parse_bootstrap_methods(&mut reader_of(&[0, 0]), &mut budget()).unwrap();
        assert!(attribute.methods.is_empty());
    }
}
