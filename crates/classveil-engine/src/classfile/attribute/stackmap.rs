//! StackMapTable structural parsing (JRX-M1-006, JRX-M1-007 §13).
//!
//! M1 parses frame structures and verification_type_info faithfully; the
//! type-state verification semantics belong to M2 (JRX-M2-008). Frame
//! offsets are stored as raw `offset_delta` values; cumulative offsets are
//! computed by consumers.

use serde::Serialize;

use crate::classfile::binary::ClassReader;
use crate::classfile::constant_pool::ConstantPoolIndex;
use crate::classfile::error::ClassParseError;
use crate::classfile::limits::AllocationBudget;

/// verification_type_info union (JVMS 4.7.1.6.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum VerificationType {
    /// top (tag 0)
    Top,
    /// int (tag 1)
    Integer,
    /// float (tag 2)
    Float,
    /// double (tag 3)
    Double,
    /// long (tag 4)
    Long,
    /// null (tag 5)
    Null,
    /// uninitializedThis (tag 6)
    UninitializedThis,
    /// Object variable (tag 7).
    Object {
        /// Class entry index.
        cpool_index: ConstantPoolIndex,
    },
    /// Uninitialized variable (tag 8).
    Uninitialized {
        /// Code offset of the creating `new` instruction.
        offset: u16,
    },
}

/// One stack_map_frame, classified by its frame type.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum StackMapFrame {
    /// same_frame (tags 0–63).
    Same {
        /// Raw offset delta.
        offset_delta: u8,
    },
    /// same_locals_1_stack_item_frame (tags 64–127).
    SameLocals1StackItem {
        /// Raw offset delta (tag - 64).
        offset_delta: u8,
        /// The single stack item.
        stack: VerificationType,
    },
    /// same_locals_1_stack_item_frame_extended (tag 247).
    SameLocals1StackItemExtended {
        /// Explicit offset delta.
        offset_delta: u16,
        /// The single stack item.
        stack: VerificationType,
    },
    /// chop_frame (tags 248–250).
    Chop {
        /// Explicit offset delta.
        offset_delta: u16,
        /// Number of chopped locals (251 - tag).
        k: u8,
    },
    /// same_frame_extended (tag 251).
    SameExtended {
        /// Explicit offset delta.
        offset_delta: u16,
    },
    /// append_frame (tags 252–254).
    Append {
        /// Explicit offset delta.
        offset_delta: u16,
        /// Appended locals (tag - 251 entries).
        locals: Vec<VerificationType>,
    },
    /// full_frame (tag 255).
    Full {
        /// Explicit offset delta.
        offset_delta: u16,
        /// Complete local variable types.
        locals: Vec<VerificationType>,
        /// Complete operand stack types.
        stack: Vec<VerificationType>,
    },
}

/// StackMapTable attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StackMapTableAttribute {
    /// Frames in file order.
    pub frames: Vec<StackMapFrame>,
}

/// Parses a StackMapTable payload.
pub fn parse_stack_map_table(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<StackMapTableAttribute, ClassParseError> {
    let count = reader.read_u2()?;
    budget.charge(u64::from(count) * std::mem::size_of::<StackMapFrame>() as u64)?;
    let mut frames = Vec::with_capacity(count as usize);
    for _ in 0..count {
        frames.push(parse_frame(reader, budget)?);
    }
    Ok(StackMapTableAttribute { frames })
}

fn parse_frame(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
) -> Result<StackMapFrame, ClassParseError> {
    let tag = reader.read_u1()?;
    let frame = match tag {
        0..=63 => StackMapFrame::Same { offset_delta: tag },
        64..=127 => StackMapFrame::SameLocals1StackItem {
            offset_delta: tag - 64,
            stack: parse_verification_type(reader)?,
        },
        247 => StackMapFrame::SameLocals1StackItemExtended {
            offset_delta: reader.read_u2()?,
            stack: parse_verification_type(reader)?,
        },
        248..=250 => StackMapFrame::Chop {
            offset_delta: reader.read_u2()?,
            k: 251 - tag,
        },
        251 => StackMapFrame::SameExtended {
            offset_delta: reader.read_u2()?,
        },
        252..=254 => {
            let offset_delta = reader.read_u2()?;
            let locals = parse_type_list(reader, budget, usize::from(tag - 251))?;
            StackMapFrame::Append {
                offset_delta,
                locals,
            }
        }
        255 => {
            let offset_delta = reader.read_u2()?;
            let local_count = reader.read_u2()?;
            let locals = parse_type_list(reader, budget, local_count as usize)?;
            let stack_count = reader.read_u2()?;
            let stack = parse_type_list(reader, budget, stack_count as usize)?;
            StackMapFrame::Full {
                offset_delta,
                locals,
                stack,
            }
        }
        _ => {
            return Err(ClassParseError::AttributeParseFailed {
                name: "StackMapTable".to_string(),
                offset: reader.offset(),
                reason: format!("invalid stack_map_frame tag {tag}"),
            });
        }
    };
    Ok(frame)
}

fn parse_type_list(
    reader: &mut ClassReader<'_>,
    budget: &mut AllocationBudget,
    count: usize,
) -> Result<Vec<VerificationType>, ClassParseError> {
    budget.charge(count as u64 * std::mem::size_of::<VerificationType>() as u64)?;
    let mut types = Vec::with_capacity(count);
    for _ in 0..count {
        types.push(parse_verification_type(reader)?);
    }
    Ok(types)
}

fn parse_verification_type(
    reader: &mut ClassReader<'_>,
) -> Result<VerificationType, ClassParseError> {
    let tag = reader.read_u1()?;
    let verification_type = match tag {
        0 => VerificationType::Top,
        1 => VerificationType::Integer,
        2 => VerificationType::Float,
        3 => VerificationType::Double,
        4 => VerificationType::Long,
        5 => VerificationType::Null,
        6 => VerificationType::UninitializedThis,
        7 => VerificationType::Object {
            cpool_index: ConstantPoolIndex(reader.read_u2()?),
        },
        8 => VerificationType::Uninitialized {
            offset: reader.read_u2()?,
        },
        _ => {
            return Err(ClassParseError::AttributeParseFailed {
                name: "StackMapTable".to_string(),
                offset: reader.offset(),
                reason: format!("invalid verification_type tag {tag}"),
            });
        }
    };
    Ok(verification_type)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> AllocationBudget {
        AllocationBudget::new(1024 * 1024)
    }

    #[test]
    fn same_frame_tags() {
        let bytes = [0, 2, 0, 63];
        let attribute =
            parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).unwrap();
        assert_eq!(attribute.frames[0], StackMapFrame::Same { offset_delta: 0 });
        assert_eq!(
            attribute.frames[1],
            StackMapFrame::Same { offset_delta: 63 }
        );
    }

    #[test]
    fn same_locals_1_stack_item() {
        // tag 64+5=69, stack Integer(1)
        let bytes = [0, 1, 69, 1];
        let attribute =
            parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).unwrap();
        assert_eq!(
            attribute.frames[0],
            StackMapFrame::SameLocals1StackItem {
                offset_delta: 5,
                stack: VerificationType::Integer
            }
        );
    }

    #[test]
    fn extended_and_chop_frames() {
        // 247 extended with Object #7; 249 chop k=2; 251 same extended
        let bytes = [0, 3, 247, 0, 10, 7, 0, 7, 249, 0, 4, 251, 0, 8];
        let attribute =
            parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).unwrap();
        assert_eq!(
            attribute.frames[0],
            StackMapFrame::SameLocals1StackItemExtended {
                offset_delta: 10,
                stack: VerificationType::Object {
                    cpool_index: ConstantPoolIndex(7)
                }
            }
        );
        assert_eq!(
            attribute.frames[1],
            StackMapFrame::Chop {
                offset_delta: 4,
                k: 2
            }
        );
        assert_eq!(
            attribute.frames[2],
            StackMapFrame::SameExtended { offset_delta: 8 }
        );
    }

    #[test]
    fn append_and_full_frames() {
        // append tag 253 (2 locals): Top, Long
        let mut bytes = vec![0, 2, 253, 0, 3, 0, 4];
        // full frame: 1 local (Uninitialized offset 2), 1 stack (Null)
        bytes.extend([255, 0, 5, 0, 1, 8, 0, 2, 0, 1, 5]);
        let attribute =
            parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).unwrap();
        assert_eq!(
            attribute.frames[0],
            StackMapFrame::Append {
                offset_delta: 3,
                locals: vec![VerificationType::Top, VerificationType::Long]
            }
        );
        assert_eq!(
            attribute.frames[1],
            StackMapFrame::Full {
                offset_delta: 5,
                locals: vec![VerificationType::Uninitialized { offset: 2 }],
                stack: vec![VerificationType::Null]
            }
        );
    }

    #[test]
    fn invalid_frame_and_type_tags_are_rejected() {
        // frame tag 128..246 reserved
        let bytes = [0, 1, 200];
        assert!(parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).is_err());
        // verification type tag 9 invalid
        let bytes = [0, 1, 64, 9];
        assert!(parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).is_err());
    }

    #[test]
    fn empty_table_is_valid() {
        let attribute =
            parse_stack_map_table(&mut ClassReader::new(&[0, 0]), &mut budget()).unwrap();
        assert!(attribute.frames.is_empty());
    }

    #[test]
    fn truncated_frame_fails() {
        let bytes = [0, 1, 255, 0, 5, 0, 1];
        assert!(parse_stack_map_table(&mut ClassReader::new(&bytes), &mut budget()).is_err());
    }
}
