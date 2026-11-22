//! Raw instruction model and boundary map (JRX-M1-007 §5, §11).
//!
//! Instructions keep both raw operand bytes and typed operands. Semantic
//! interpretation (stack effects, types) belongs to M2+.

use serde::Serialize;

use super::super::constant_pool::ConstantPoolIndex;

/// Typed operand content of one instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum InstructionOperands {
    /// No operands.
    None,
    /// Signed 8-bit immediate.
    ImmediateI8(i8),
    /// Signed 16-bit immediate.
    ImmediateI16(i16),
    /// 1-byte constant pool index (ldc).
    ConstantPool(ConstantPoolIndex),
    /// 1-byte local variable index.
    Local(u8),
    /// Signed branch offset relative to the instruction offset.
    Branch(i32),
    /// invokeinterface operands.
    InvokeInterface {
        /// Interface method constant pool index.
        index: ConstantPoolIndex,
        /// Argument slot count.
        count: u8,
        /// Reserved zero byte.
        zero: u8,
    },
    /// invokedynamic operands.
    InvokeDynamic {
        /// Call site constant pool index.
        index: ConstantPoolIndex,
        /// Reserved zero bytes.
        zero: u16,
    },
    /// Type constant pool index (new/anewarray/checkcast/instanceof).
    Type(ConstantPoolIndex),
    /// newarray primitive array type code.
    NewArray(u8),
    /// multianewarray operands.
    MultiANewArray {
        /// Array type constant pool index.
        index: ConstantPoolIndex,
        /// Dimension count.
        dimensions: u8,
    },
    /// iinc operands.
    Iinc {
        /// Local variable index.
        index: u8,
        /// Signed increment.
        constant: i8,
    },
    /// tableswitch operands (offsets relative to the instruction offset).
    TableSwitch {
        /// Default branch offset.
        default: i32,
        /// Low case value.
        low: i32,
        /// High case value.
        high: i32,
        /// Jump offsets for low..=high.
        offsets: Vec<i32>,
    },
    /// lookupswitch operands (offsets relative to the instruction offset).
    LookupSwitch {
        /// Default branch offset.
        default: i32,
        /// Match/offset pairs in file order.
        pairs: Vec<(i32, i32)>,
    },
    /// wide load/store: modified opcode + 16-bit index.
    WideLocal {
        /// The modified load/store/ret opcode.
        modified_opcode: u8,
        /// 16-bit local variable index.
        index: u16,
    },
    /// wide iinc.
    WideIinc {
        /// 16-bit local variable index.
        index: u16,
        /// Signed 16-bit increment.
        constant: i16,
    },
    /// Reserved opcode (breakpoint/impdep1/impdep2).
    Reserved,
}

impl InstructionOperands {
    /// Absolute branch targets of this instruction, given its code offset.
    ///
    /// Targets are `i64` so out-of-range results stay detectable instead of
    /// wrapping. Non-branch instructions return an empty list.
    pub fn branch_targets(&self, instruction_offset: u32) -> Vec<i64> {
        let base = i64::from(instruction_offset);
        match self {
            Self::Branch(delta) => vec![base + i64::from(*delta)],
            Self::TableSwitch {
                default, offsets, ..
            } => {
                let mut targets = vec![base + i64::from(*default)];
                targets.extend(offsets.iter().map(|delta| base + i64::from(*delta)));
                targets
            }
            Self::LookupSwitch { default, pairs } => {
                let mut targets = vec![base + i64::from(*default)];
                targets.extend(pairs.iter().map(|(_, delta)| base + i64::from(*delta)));
                targets
            }
            _ => Vec::new(),
        }
    }
}

/// One decoded raw instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RawInstruction {
    /// Offset within the Code attribute byte array.
    pub offset: u32,
    /// Raw opcode byte.
    pub opcode: u8,
    /// JVM mnemonic from the registry.
    pub mnemonic: &'static str,
    /// Total instruction length including opcode, padding and operands.
    pub length: u32,
    /// Raw operand bytes (everything after the opcode, including padding).
    pub operand_bytes: Vec<u8>,
    /// Typed operands.
    pub operands: InstructionOperands,
}

/// Sorted instruction start offsets for boundary checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InstructionBoundaryMap {
    offsets: Vec<u32>,
}

impl InstructionBoundaryMap {
    /// Builds the map from decoded instructions (must be in code order).
    pub fn from_instructions(instructions: &[RawInstruction]) -> Self {
        Self {
            offsets: instructions.iter().map(|i| i.offset).collect(),
        }
    }

    /// Whether the offset is the start of an instruction.
    pub fn is_boundary(&self, offset: u32) -> bool {
        self.offsets.binary_search(&offset).is_ok()
    }

    /// Index of the instruction starting at the offset, when any.
    pub fn instruction_index_at(&self, offset: u32) -> Option<usize> {
        self.offsets.binary_search(&offset).ok()
    }

    /// Number of instructions.
    pub fn len(&self) -> usize {
        self.offsets.len()
    }

    /// Whether the map is empty.
    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Instruction start offsets in code order.
    pub fn offsets(&self) -> &[u32] {
        &self.offsets
    }
}

/// Decoded bytecode of one Code attribute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DecodedCode {
    /// Instructions in code order.
    pub instructions: Vec<RawInstruction>,
    /// Instruction start boundary map.
    pub boundaries: InstructionBoundaryMap,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn instruction(offset: u32, length: u32) -> RawInstruction {
        RawInstruction {
            offset,
            opcode: 0x00,
            mnemonic: "nop",
            length,
            operand_bytes: Vec::new(),
            operands: InstructionOperands::None,
        }
    }

    #[test]
    fn boundary_map_lookup() {
        let map = InstructionBoundaryMap::from_instructions(&[
            instruction(0, 1),
            instruction(1, 3),
            instruction(4, 1),
        ]);
        assert!(map.is_boundary(0));
        assert!(map.is_boundary(1));
        assert!(!map.is_boundary(2));
        assert!(map.is_boundary(4));
        assert!(!map.is_boundary(5));
        assert_eq!(map.instruction_index_at(4), Some(2));
        assert_eq!(map.instruction_index_at(2), None);
        assert_eq!(map.len(), 3);
    }

    #[test]
    fn branch_targets_are_absolute() {
        assert_eq!(InstructionOperands::Branch(5).branch_targets(10), vec![15]);
        assert_eq!(InstructionOperands::Branch(-10).branch_targets(10), vec![0]);
        assert_eq!(
            InstructionOperands::Branch(-20).branch_targets(10),
            vec![-10]
        );
        let switch = InstructionOperands::TableSwitch {
            default: 20,
            low: 0,
            high: 1,
            offsets: vec![8, 12],
        };
        assert_eq!(switch.branch_targets(4), vec![24, 12, 16]);
        let lookup = InstructionOperands::LookupSwitch {
            default: 30,
            pairs: vec![(1, 10)],
        };
        assert_eq!(lookup.branch_targets(0), vec![30, 10]);
        assert!(InstructionOperands::None.branch_targets(0).is_empty());
    }
}
