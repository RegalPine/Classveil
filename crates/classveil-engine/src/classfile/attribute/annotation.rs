//! Annotation attributes (JRX-M1-006 §6.15–6.16).
//!
//! element_value recursion is bounded by `ParseLimits::max_annotation_depth`
//! to prevent stack exhaustion on hostile nesting.

use serde::Serialize;

use crate::classfile::binary::ClassReader;
use crate::classfile::constant_pool::ConstantPoolIndex;
use crate::classfile::error::ClassParseError;
use crate::classfile::limits::{AllocationBudget, ParseLimits};

/// One annotation structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Annotation {
    /// Utf8 entry of the annotation type descriptor.
    pub type_index: ConstantPoolIndex,
    /// Element-value pairs in file order.
    pub element_value_pairs: Vec<ElementValuePair>,
}

/// One annotation element-value pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ElementValuePair {
    /// Utf8 entry of the element name.
    pub element_name_index: ConstantPoolIndex,
    /// Element value.
    pub value: ElementValue,
}

/// Annotation element_value union (JVMS 4.7.16.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ElementValue {
    /// Constant value tag (`BCDFIJSZs`).
    Const {
        /// Tag character.
        tag: u8,
        /// Constant pool index of the value.
        const_value_index: ConstantPoolIndex,
    },
    /// Enum constant tag `e`.
    EnumConst {
        /// Utf8 entry of the enum type descriptor.
        type_name_index: ConstantPoolIndex,
        /// Utf8 entry of the constant name.
        const_name_index: ConstantPoolIndex,
    },
    /// Class literal tag `c`.
    Class {
        /// Utf8 entry of the class descriptor.
        class_info_index: ConstantPoolIndex,
    },
    /// Nested annotation tag `@`.
    Annotation(Box<Annotation>),
    /// Array tag `[`.
    Array(Vec<ElementValue>),
}

/// RuntimeVisibleAnnotations / RuntimeInvisibleAnnotations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnnotationsAttribute {
    /// Annotations in file order.
    pub annotations: Vec<Annotation>,
}

/// RuntimeVisibleParameterAnnotations / RuntimeInvisibleParameterAnnotations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParameterAnnotationsAttribute {
    /// Annotation lists per parameter, in declaration order.
    pub parameters: Vec<Vec<Annotation>>,
}

/// AnnotationDefault attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AnnotationDefaultAttribute {
    /// Default element value.
    pub default_value: ElementValue,
}

/// Parses an annotations attribute payload.
pub fn parse_annotations(
    reader: &mut ClassReader<'_>,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<AnnotationsAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<Annotation>() as u64)?;
    let mut annotations = Vec::with_capacity(count as usize);
    for _ in 0..count {
        annotations.push(parse_annotation(reader, limits, budget, 0)?);
    }
    Ok(AnnotationsAttribute { annotations })
}

/// Parses a parameter annotations attribute payload.
pub fn parse_parameter_annotations(
    reader: &mut ClassReader<'_>,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<ParameterAnnotationsAttribute, ClassParseError> {
    let count = reader.read_u1()?;
    let mut parameters = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let annotations = parse_annotations(reader, limits, budget)?;
        parameters.push(annotations.annotations);
    }
    Ok(ParameterAnnotationsAttribute { parameters })
}

/// Parses an AnnotationDefault payload.
pub fn parse_annotation_default(
    reader: &mut ClassReader<'_>,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<AnnotationDefaultAttribute, ClassParseError> {
    Ok(AnnotationDefaultAttribute {
        default_value: parse_element_value(reader, limits, budget, 0)?,
    })
}

fn parse_annotation(
    reader: &mut ClassReader<'_>,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    depth: u32,
) -> Result<Annotation, ClassParseError> {
    if depth >= limits.max_annotation_depth {
        return Err(ClassParseError::ResourceLimitExceeded {
            resource: "annotation_depth".to_string(),
        });
    }
    let type_index = ConstantPoolIndex(reader.read_u2()?);
    let pair_count = reader.read_u2()?;
    budget.charge(u64::from(pair_count) * std::mem::size_of::<ElementValuePair>() as u64)?;
    let mut element_value_pairs = Vec::with_capacity(pair_count as usize);
    for _ in 0..pair_count {
        let element_name_index = ConstantPoolIndex(reader.read_u2()?);
        let value = parse_element_value(reader, limits, budget, depth + 1)?;
        element_value_pairs.push(ElementValuePair {
            element_name_index,
            value,
        });
    }
    Ok(Annotation {
        type_index,
        element_value_pairs,
    })
}

fn parse_element_value(
    reader: &mut ClassReader<'_>,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    depth: u32,
) -> Result<ElementValue, ClassParseError> {
    if depth >= limits.max_annotation_depth {
        return Err(ClassParseError::ResourceLimitExceeded {
            resource: "annotation_depth".to_string(),
        });
    }
    let tag = reader.read_u1()?;
    let value = match tag {
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' | b's' => ElementValue::Const {
            tag,
            const_value_index: ConstantPoolIndex(reader.read_u2()?),
        },
        b'e' => ElementValue::EnumConst {
            type_name_index: ConstantPoolIndex(reader.read_u2()?),
            const_name_index: ConstantPoolIndex(reader.read_u2()?),
        },
        b'c' => ElementValue::Class {
            class_info_index: ConstantPoolIndex(reader.read_u2()?),
        },
        b'@' => {
            ElementValue::Annotation(Box::new(parse_annotation(reader, limits, budget, depth)?))
        }
        b'[' => {
            let count = reader.read_u2()?;
            budget.charge(u64::from(count) * std::mem::size_of::<ElementValue>() as u64)?;
            let mut values = Vec::with_capacity(count as usize);
            for _ in 0..count {
                values.push(parse_element_value(reader, limits, budget, depth + 1)?);
            }
            ElementValue::Array(values)
        }
        _ => {
            return Err(ClassParseError::AttributeParseFailed {
                name: "Annotations".to_string(),
                offset: reader.offset(),
                reason: format!("invalid element_value tag 0x{tag:02X}"),
            });
        }
    };
    Ok(value)
}

/// One local variable target table entry (type annotations).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalVarTargetEntry {
    /// Code offset where the scope starts.
    pub start_pc: u16,
    /// Scope length.
    pub length: u16,
    /// Local variable slot index.
    pub index: u16,
}

/// type_annotation target_info union (JVMS 4.7.20.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum TypeAnnotationTarget {
    /// Type parameter declaration (tags 0x00/0x01).
    TypeParameter {
        /// Type parameter index.
        index: u8,
    },
    /// Supertype (tag 0x10; 65535 = extends clause of a class).
    Supertype {
        /// Supertype index.
        index: u16,
    },
    /// Type parameter bound (tags 0x11/0x12).
    TypeParameterBound {
        /// Type parameter index.
        index: u8,
        /// Bound index.
        bound_index: u8,
    },
    /// Empty target (tags 0x13/0x14/0x15).
    Empty,
    /// Formal parameter (tag 0x16).
    FormalParameter {
        /// Parameter index.
        index: u8,
    },
    /// Throws clause (tag 0x17).
    Throws {
        /// Exception table index.
        index: u16,
    },
    /// Local variable / resource variable (tags 0x40/0x41).
    LocalVar {
        /// Scope table entries.
        table: Vec<LocalVarTargetEntry>,
    },
    /// Catch clause (tag 0x42).
    Catch {
        /// Exception table index.
        exception_table_index: u16,
    },
    /// Offset targets (tags 0x43–0x46: instanceof/new/constructor/method ref).
    Offset {
        /// Code offset.
        offset: u16,
    },
    /// Type argument targets (tags 0x47–0x4B).
    TypeArgument {
        /// Code offset.
        offset: u16,
        /// Type argument index.
        index: u8,
    },
}

/// One type_path entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypePathEntry {
    /// Path kind (0=array, 1=nested, 2=wildcard, 3=type argument).
    pub type_path_kind: u8,
    /// Type argument index (0 unless kind 3).
    pub type_argument_index: u8,
}

/// type_path structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypePath {
    /// Path entries in order.
    pub path: Vec<TypePathEntry>,
}

/// One type_annotation structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeAnnotation {
    /// Annotation target.
    pub target: TypeAnnotationTarget,
    /// Path to the annotated type within the target.
    pub target_path: TypePath,
    /// The annotation itself.
    pub annotation: Annotation,
}

/// RuntimeVisibleTypeAnnotations / RuntimeInvisibleTypeAnnotations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TypeAnnotationsAttribute {
    /// Type annotations in file order.
    pub annotations: Vec<TypeAnnotation>,
}

/// Parses a type annotations attribute payload.
pub fn parse_type_annotations(
    reader: &mut ClassReader<'_>,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<TypeAnnotationsAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<TypeAnnotation>() as u64)?;
    let mut annotations = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let target = parse_target(reader, budget)?;
        let path_length = reader.read_u1()?;
        budget.charge(u64::from(path_length) * 2)?;
        let mut path = Vec::with_capacity(path_length as usize);
        for _ in 0..path_length {
            path.push(TypePathEntry {
                type_path_kind: reader.read_u1()?,
                type_argument_index: reader.read_u1()?,
            });
        }
        let annotation = parse_annotation(reader, limits, budget, 0)?;
        annotations.push(TypeAnnotation {
            target,
            target_path: TypePath { path },
            annotation,
        });
    }
    Ok(TypeAnnotationsAttribute { annotations })
}

fn parse_target(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<TypeAnnotationTarget, ClassParseError> {
    let tag = reader.read_u1()?;
    let target = match tag {
        0x00 | 0x01 => TypeAnnotationTarget::TypeParameter {
            index: reader.read_u1()?,
        },
        0x10 => TypeAnnotationTarget::Supertype {
            index: reader.read_u2()?,
        },
        0x11 | 0x12 => TypeAnnotationTarget::TypeParameterBound {
            index: reader.read_u1()?,
            bound_index: reader.read_u1()?,
        },
        0x13..=0x15 => TypeAnnotationTarget::Empty,
        0x16 => TypeAnnotationTarget::FormalParameter {
            index: reader.read_u1()?,
        },
        0x17 => TypeAnnotationTarget::Throws {
            index: reader.read_u2()?,
        },
        0x40 | 0x41 => {
            let count = reader.read_u2()?;
            budget.charge(u64::from(count) * 6)?;
            let mut table = Vec::with_capacity(count as usize);
            for _ in 0..count {
                table.push(LocalVarTargetEntry {
                    start_pc: reader.read_u2()?,
                    length: reader.read_u2()?,
                    index: reader.read_u2()?,
                });
            }
            TypeAnnotationTarget::LocalVar { table }
        }
        0x42 => TypeAnnotationTarget::Catch {
            exception_table_index: reader.read_u2()?,
        },
        0x43..=0x46 => TypeAnnotationTarget::Offset {
            offset: reader.read_u2()?,
        },
        0x47..=0x4B => TypeAnnotationTarget::TypeArgument {
            offset: reader.read_u2()?,
            index: reader.read_u1()?,
        },
        _ => {
            return Err(ClassParseError::AttributeParseFailed {
                name: "TypeAnnotations".to_string(),
                offset: reader.offset(),
                reason: format!("invalid target_type 0x{tag:02X}"),
            });
        }
    };
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> ParseLimits {
        ParseLimits::default()
    }

    fn budget() -> AllocationBudget {
        AllocationBudget::new(1024 * 1024)
    }

    #[test]
    fn parses_annotation_with_const_and_enum_values() {
        // one annotation: type=#1, 2 pairs
        let mut bytes = vec![0, 1, 0, 1, 0, 2];
        bytes.extend([0, 2, b'I', 0, 3]); // name=#2, I const #3
        bytes.extend([0, 4, b'e', 0, 5, 0, 6]); // name=#4, enum #5/#6
        let attribute =
            parse_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget()).unwrap();
        assert_eq!(attribute.annotations.len(), 1);
        let pairs = &attribute.annotations[0].element_value_pairs;
        assert_eq!(
            pairs[0].value,
            ElementValue::Const {
                tag: b'I',
                const_value_index: ConstantPoolIndex(3)
            }
        );
        assert_eq!(
            pairs[1].value,
            ElementValue::EnumConst {
                type_name_index: ConstantPoolIndex(5),
                const_name_index: ConstantPoolIndex(6)
            }
        );
    }

    #[test]
    fn parses_nested_annotation_and_array() {
        // one annotation: type=#1, 1 pair (name=#2): array of one nested annotation
        let bytes = vec![0, 1, 0, 1, 0, 1, 0, 2, b'[', 0, 1, b'@', 0, 3, 0, 0];
        let attribute =
            parse_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget()).unwrap();
        let value = &attribute.annotations[0].element_value_pairs[0].value;
        match value {
            ElementValue::Array(values) => {
                assert_eq!(values.len(), 1);
                assert!(matches!(values[0], ElementValue::Annotation(_)));
            }
            other => panic!("unexpected value: {other:?}"),
        }
    }

    #[test]
    fn annotation_depth_limit_is_enforced() {
        // 70 levels of array-of-annotation nesting exceed the depth budget.
        let mut bytes = vec![0, 1, 0, 1, 0, 1];
        for _ in 0..70 {
            bytes.extend([0, 2, b'[', 0, 1, b'@', 0, 1, 0, 1]);
        }
        bytes.extend([0, 2, b'I', 0, 3]);
        let error =
            parse_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget()).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }

    #[test]
    fn invalid_element_value_tag_is_rejected() {
        let bytes = [0, 1, 0, 1, 0, 2, b'X', 0, 3];
        assert!(
            parse_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget()).is_err()
        );
    }

    #[test]
    fn parameter_annotations_use_u1_count() {
        let bytes = [2, 0, 0, 0, 0];
        let attribute =
            parse_parameter_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget())
                .unwrap();
        assert_eq!(attribute.parameters.len(), 2);
        assert!(attribute.parameters.iter().all(Vec::is_empty));
    }

    #[test]
    fn annotation_default_value() {
        let bytes = [b's', 0, 5];
        let attribute =
            parse_annotation_default(&mut ClassReader::new(&bytes), &limits(), &mut budget())
                .unwrap();
        assert_eq!(
            attribute.default_value,
            ElementValue::Const {
                tag: b's',
                const_value_index: ConstantPoolIndex(5)
            }
        );
    }

    #[test]
    fn type_annotation_targets() {
        // supertype target 0x10 index 65535, empty path, annotation #1 no pairs
        let bytes = [0, 1, 0x10, 0xFF, 0xFF, 0, 0, 1, 0, 0];
        let attribute =
            parse_type_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget())
                .unwrap();
        assert_eq!(
            attribute.annotations[0].target,
            TypeAnnotationTarget::Supertype { index: 65535 }
        );
        assert!(attribute.annotations[0].target_path.path.is_empty());

        // localvar target 0x40 with one entry + path entry
        let bytes = [0, 1, 0x40, 0, 1, 0, 2, 0, 6, 0, 1, 1, 3, 0, 0, 1, 0, 0];
        let attribute =
            parse_type_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget())
                .unwrap();
        match &attribute.annotations[0].target {
            TypeAnnotationTarget::LocalVar { table } => {
                assert_eq!(table[0].start_pc, 2);
                assert_eq!(table[0].length, 6);
                assert_eq!(table[0].index, 1);
            }
            other => panic!("unexpected target: {other:?}"),
        }
        assert_eq!(attribute.annotations[0].target_path.path.len(), 1);
    }

    #[test]
    fn invalid_target_type_is_rejected() {
        let bytes = [0, 1, 0x99, 0, 0, 1, 0, 0];
        assert!(
            parse_type_annotations(&mut ClassReader::new(&bytes), &limits(), &mut budget())
                .is_err()
        );
    }
}
