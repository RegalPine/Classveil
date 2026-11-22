//! Opcode registry (JRX-M1-007 §4).
//!
//! Single source of truth for instruction encoding metadata: every standard
//! opcode 0x00–0xC9 plus the reserved encodings breakpoint/impdep1/impdep2.
//! Decoding logic must consult this table instead of scattering matches.

/// Operand encoding form of an instruction (JRX-M1-007 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstructionEncoding {
    /// No operand bytes.
    NoOperand,
    /// Signed 8-bit immediate (bipush).
    Int8,
    /// Signed 16-bit immediate (sipush).
    Int16,
    /// 1-byte constant pool index (ldc).
    CpIndex1,
    /// 2-byte constant pool index (ldc_w, ldc2_w, field/method access).
    CpIndex2,
    /// 1-byte local variable index.
    Local1,
    /// 16-bit signed branch offset.
    Branch2,
    /// 32-bit signed branch offset (goto_w, jsr_w).
    Branch4,
    /// invokeinterface: index2 + count1 + zero1.
    InvokeInterface,
    /// invokedynamic: index2 + zero2.
    InvokeDynamic,
    /// 2-byte type constant pool index.
    TypeIndex,
    /// newarray: 1-byte array type code.
    NewArray,
    /// multianewarray: index2 + dimensions1.
    MultiANewArray,
    /// iinc: index1 + signed const1.
    Iinc,
    /// tableswitch with alignment padding.
    TableSwitch,
    /// lookupswitch with alignment padding.
    LookupSwitch,
    /// wide prefix modifying the next opcode.
    Wide,
    /// Reserved encoding (breakpoint, impdep1, impdep2).
    Reserved,
}

/// Static encoding metadata for one opcode.
#[derive(Debug, Clone, Copy)]
pub struct OpcodeDefinition {
    /// Raw opcode byte.
    pub opcode: u8,
    /// JVM mnemonic.
    pub mnemonic: &'static str,
    /// Operand encoding form.
    pub encoding: InstructionEncoding,
    /// Minimum class file major version defining this instruction.
    pub introduced_major: u16,
}

const fn def(
    opcode: u8,
    mnemonic: &'static str,
    encoding: InstructionEncoding,
    introduced_major: u16,
) -> OpcodeDefinition {
    OpcodeDefinition {
        opcode,
        mnemonic,
        encoding,
        introduced_major,
    }
}

use InstructionEncoding::{
    Branch2, Branch4, CpIndex1, CpIndex2, Iinc, Int8, Int16, InvokeDynamic, InvokeInterface,
    Local1, LookupSwitch, MultiANewArray, NewArray, NoOperand, Reserved, TableSwitch, TypeIndex,
    Wide,
};

/// Complete registry: 202 standard opcodes + 3 reserved encodings.
pub static DEFINITIONS: &[OpcodeDefinition] = &[
    def(0x00, "nop", NoOperand, 45),
    def(0x01, "aconst_null", NoOperand, 45),
    def(0x02, "iconst_m1", NoOperand, 45),
    def(0x03, "iconst_0", NoOperand, 45),
    def(0x04, "iconst_1", NoOperand, 45),
    def(0x05, "iconst_2", NoOperand, 45),
    def(0x06, "iconst_3", NoOperand, 45),
    def(0x07, "iconst_4", NoOperand, 45),
    def(0x08, "iconst_5", NoOperand, 45),
    def(0x09, "lconst_0", NoOperand, 45),
    def(0x0A, "lconst_1", NoOperand, 45),
    def(0x0B, "fconst_0", NoOperand, 45),
    def(0x0C, "fconst_1", NoOperand, 45),
    def(0x0D, "fconst_2", NoOperand, 45),
    def(0x0E, "dconst_0", NoOperand, 45),
    def(0x0F, "dconst_1", NoOperand, 45),
    def(0x10, "bipush", Int8, 45),
    def(0x11, "sipush", Int16, 45),
    def(0x12, "ldc", CpIndex1, 45),
    def(0x13, "ldc_w", CpIndex2, 45),
    def(0x14, "ldc2_w", CpIndex2, 45),
    def(0x15, "iload", Local1, 45),
    def(0x16, "lload", Local1, 45),
    def(0x17, "fload", Local1, 45),
    def(0x18, "dload", Local1, 45),
    def(0x19, "aload", Local1, 45),
    def(0x1A, "iload_0", NoOperand, 45),
    def(0x1B, "iload_1", NoOperand, 45),
    def(0x1C, "iload_2", NoOperand, 45),
    def(0x1D, "iload_3", NoOperand, 45),
    def(0x1E, "lload_0", NoOperand, 45),
    def(0x1F, "lload_1", NoOperand, 45),
    def(0x20, "lload_2", NoOperand, 45),
    def(0x21, "lload_3", NoOperand, 45),
    def(0x22, "fload_0", NoOperand, 45),
    def(0x23, "fload_1", NoOperand, 45),
    def(0x24, "fload_2", NoOperand, 45),
    def(0x25, "fload_3", NoOperand, 45),
    def(0x26, "dload_0", NoOperand, 45),
    def(0x27, "dload_1", NoOperand, 45),
    def(0x28, "dload_2", NoOperand, 45),
    def(0x29, "dload_3", NoOperand, 45),
    def(0x2A, "aload_0", NoOperand, 45),
    def(0x2B, "aload_1", NoOperand, 45),
    def(0x2C, "aload_2", NoOperand, 45),
    def(0x2D, "aload_3", NoOperand, 45),
    def(0x2E, "iaload", NoOperand, 45),
    def(0x2F, "laload", NoOperand, 45),
    def(0x30, "faload", NoOperand, 45),
    def(0x31, "daload", NoOperand, 45),
    def(0x32, "aaload", NoOperand, 45),
    def(0x33, "baload", NoOperand, 45),
    def(0x34, "caload", NoOperand, 45),
    def(0x35, "saload", NoOperand, 45),
    def(0x36, "istore", Local1, 45),
    def(0x37, "lstore", Local1, 45),
    def(0x38, "fstore", Local1, 45),
    def(0x39, "dstore", Local1, 45),
    def(0x3A, "astore", Local1, 45),
    def(0x3B, "istore_0", NoOperand, 45),
    def(0x3C, "istore_1", NoOperand, 45),
    def(0x3D, "istore_2", NoOperand, 45),
    def(0x3E, "istore_3", NoOperand, 45),
    def(0x3F, "lstore_0", NoOperand, 45),
    def(0x40, "lstore_1", NoOperand, 45),
    def(0x41, "lstore_2", NoOperand, 45),
    def(0x42, "lstore_3", NoOperand, 45),
    def(0x43, "fstore_0", NoOperand, 45),
    def(0x44, "fstore_1", NoOperand, 45),
    def(0x45, "fstore_2", NoOperand, 45),
    def(0x46, "fstore_3", NoOperand, 45),
    def(0x47, "dstore_0", NoOperand, 45),
    def(0x48, "dstore_1", NoOperand, 45),
    def(0x49, "dstore_2", NoOperand, 45),
    def(0x4A, "dstore_3", NoOperand, 45),
    def(0x4B, "astore_0", NoOperand, 45),
    def(0x4C, "astore_1", NoOperand, 45),
    def(0x4D, "astore_2", NoOperand, 45),
    def(0x4E, "astore_3", NoOperand, 45),
    def(0x4F, "iastore", NoOperand, 45),
    def(0x50, "lastore", NoOperand, 45),
    def(0x51, "fastore", NoOperand, 45),
    def(0x52, "dastore", NoOperand, 45),
    def(0x53, "aastore", NoOperand, 45),
    def(0x54, "bastore", NoOperand, 45),
    def(0x55, "castore", NoOperand, 45),
    def(0x56, "sastore", NoOperand, 45),
    def(0x57, "pop", NoOperand, 45),
    def(0x58, "pop2", NoOperand, 45),
    def(0x59, "dup", NoOperand, 45),
    def(0x5A, "dup_x1", NoOperand, 45),
    def(0x5B, "dup_x2", NoOperand, 45),
    def(0x5C, "dup2", NoOperand, 45),
    def(0x5D, "dup2_x1", NoOperand, 45),
    def(0x5E, "dup2_x2", NoOperand, 45),
    def(0x5F, "swap", NoOperand, 45),
    def(0x60, "iadd", NoOperand, 45),
    def(0x61, "ladd", NoOperand, 45),
    def(0x62, "fadd", NoOperand, 45),
    def(0x63, "dadd", NoOperand, 45),
    def(0x64, "isub", NoOperand, 45),
    def(0x65, "lsub", NoOperand, 45),
    def(0x66, "fsub", NoOperand, 45),
    def(0x67, "dsub", NoOperand, 45),
    def(0x68, "imul", NoOperand, 45),
    def(0x69, "lmul", NoOperand, 45),
    def(0x6A, "fmul", NoOperand, 45),
    def(0x6B, "dmul", NoOperand, 45),
    def(0x6C, "idiv", NoOperand, 45),
    def(0x6D, "ldiv", NoOperand, 45),
    def(0x6E, "fdiv", NoOperand, 45),
    def(0x6F, "ddiv", NoOperand, 45),
    def(0x70, "irem", NoOperand, 45),
    def(0x71, "lrem", NoOperand, 45),
    def(0x72, "frem", NoOperand, 45),
    def(0x73, "drem", NoOperand, 45),
    def(0x74, "ineg", NoOperand, 45),
    def(0x75, "lneg", NoOperand, 45),
    def(0x76, "fneg", NoOperand, 45),
    def(0x77, "dneg", NoOperand, 45),
    def(0x78, "ishl", NoOperand, 45),
    def(0x79, "lshl", NoOperand, 45),
    def(0x7A, "ishr", NoOperand, 45),
    def(0x7B, "lshr", NoOperand, 45),
    def(0x7C, "iushr", NoOperand, 45),
    def(0x7D, "lushr", NoOperand, 45),
    def(0x7E, "iand", NoOperand, 45),
    def(0x7F, "land", NoOperand, 45),
    def(0x80, "ior", NoOperand, 45),
    def(0x81, "lor", NoOperand, 45),
    def(0x82, "ixor", NoOperand, 45),
    def(0x83, "lxor", NoOperand, 45),
    def(0x84, "iinc", Iinc, 45),
    def(0x85, "i2l", NoOperand, 45),
    def(0x86, "i2f", NoOperand, 45),
    def(0x87, "i2d", NoOperand, 45),
    def(0x88, "l2i", NoOperand, 45),
    def(0x89, "l2f", NoOperand, 45),
    def(0x8A, "l2d", NoOperand, 45),
    def(0x8B, "f2i", NoOperand, 45),
    def(0x8C, "f2l", NoOperand, 45),
    def(0x8D, "f2d", NoOperand, 45),
    def(0x8E, "d2i", NoOperand, 45),
    def(0x8F, "d2l", NoOperand, 45),
    def(0x90, "d2f", NoOperand, 45),
    def(0x91, "i2b", NoOperand, 45),
    def(0x92, "i2c", NoOperand, 45),
    def(0x93, "i2s", NoOperand, 45),
    def(0x94, "lcmp", NoOperand, 45),
    def(0x95, "fcmpl", NoOperand, 45),
    def(0x96, "fcmpg", NoOperand, 45),
    def(0x97, "dcmpl", NoOperand, 45),
    def(0x98, "dcmpg", NoOperand, 45),
    def(0x99, "ifeq", Branch2, 45),
    def(0x9A, "ifne", Branch2, 45),
    def(0x9B, "iflt", Branch2, 45),
    def(0x9C, "ifge", Branch2, 45),
    def(0x9D, "ifgt", Branch2, 45),
    def(0x9E, "ifle", Branch2, 45),
    def(0x9F, "if_icmpeq", Branch2, 45),
    def(0xA0, "if_icmpne", Branch2, 45),
    def(0xA1, "if_icmplt", Branch2, 45),
    def(0xA2, "if_icmpge", Branch2, 45),
    def(0xA3, "if_icmpgt", Branch2, 45),
    def(0xA4, "if_icmple", Branch2, 45),
    def(0xA5, "if_acmpeq", Branch2, 45),
    def(0xA6, "if_acmpne", Branch2, 45),
    def(0xA7, "goto", Branch2, 45),
    def(0xA8, "jsr", Branch2, 45),
    def(0xA9, "ret", Local1, 45),
    def(0xAA, "tableswitch", TableSwitch, 45),
    def(0xAB, "lookupswitch", LookupSwitch, 45),
    def(0xAC, "ireturn", NoOperand, 45),
    def(0xAD, "lreturn", NoOperand, 45),
    def(0xAE, "freturn", NoOperand, 45),
    def(0xAF, "dreturn", NoOperand, 45),
    def(0xB0, "areturn", NoOperand, 45),
    def(0xB1, "return", NoOperand, 45),
    def(0xB2, "getstatic", CpIndex2, 45),
    def(0xB3, "putstatic", CpIndex2, 45),
    def(0xB4, "getfield", CpIndex2, 45),
    def(0xB5, "putfield", CpIndex2, 45),
    def(0xB6, "invokevirtual", CpIndex2, 45),
    def(0xB7, "invokespecial", CpIndex2, 45),
    def(0xB8, "invokestatic", CpIndex2, 45),
    def(0xB9, "invokeinterface", InvokeInterface, 45),
    def(0xBA, "invokedynamic", InvokeDynamic, 51),
    def(0xBB, "new", TypeIndex, 45),
    def(0xBC, "newarray", NewArray, 45),
    def(0xBD, "anewarray", TypeIndex, 45),
    def(0xBE, "arraylength", NoOperand, 45),
    def(0xBF, "athrow", NoOperand, 45),
    def(0xC0, "checkcast", TypeIndex, 45),
    def(0xC1, "instanceof", TypeIndex, 45),
    def(0xC2, "monitorenter", NoOperand, 45),
    def(0xC3, "monitorexit", NoOperand, 45),
    def(0xC4, "wide", Wide, 45),
    def(0xC5, "multianewarray", MultiANewArray, 45),
    def(0xC6, "ifnull", Branch2, 45),
    def(0xC7, "ifnonnull", Branch2, 45),
    def(0xC8, "goto_w", Branch4, 45),
    def(0xC9, "jsr_w", Branch4, 45),
    def(0xCA, "breakpoint", Reserved, 45),
    def(0xFE, "impdep1", Reserved, 45),
    def(0xFF, "impdep2", Reserved, 45),
];

const fn build_lookup() -> [Option<u16>; 256] {
    let mut lookup = [None; 256];
    let mut i = 0;
    while i < DEFINITIONS.len() {
        lookup[DEFINITIONS[i].opcode as usize] = Some(i as u16);
        i += 1;
    }
    lookup
}

static LOOKUP: [Option<u16>; 256] = build_lookup();

/// Looks up encoding metadata for an opcode byte.
pub fn opcode_definition(opcode: u8) -> Option<&'static OpcodeDefinition> {
    LOOKUP[opcode as usize].map(|index| &DEFINITIONS[index as usize])
}

/// Whether the opcode is a wide-modifiable load/store/ret/iinc.
pub fn is_wide_modifiable(opcode: u8) -> bool {
    matches!(opcode, 0x15..=0x19 | 0x36..=0x3A | 0xA9 | 0x84)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn covers_all_standard_opcodes() {
        for opcode in 0x00..=0xC9u8 {
            assert!(
                opcode_definition(opcode).is_some(),
                "missing definition for 0x{opcode:02X}"
            );
        }
        assert_eq!(DEFINITIONS.len(), 205);
    }

    #[test]
    fn reserved_encodings_are_defined() {
        assert_eq!(opcode_definition(0xCA).unwrap().mnemonic, "breakpoint");
        assert_eq!(opcode_definition(0xFE).unwrap().mnemonic, "impdep1");
        assert_eq!(opcode_definition(0xFF).unwrap().mnemonic, "impdep2");
        for opcode in [0xCA, 0xFE, 0xFF] {
            assert_eq!(
                opcode_definition(opcode).unwrap().encoding,
                InstructionEncoding::Reserved
            );
        }
    }

    #[test]
    fn undefined_opcodes_have_no_definition() {
        for opcode in 0xCB..=0xFDu8 {
            assert!(opcode_definition(opcode).is_none());
        }
    }

    #[test]
    fn mnemonics_are_unique() {
        let mut seen = HashSet::new();
        for definition in DEFINITIONS {
            assert!(
                seen.insert(definition.mnemonic),
                "duplicate {}",
                definition.mnemonic
            );
        }
    }

    #[test]
    fn invokedynamic_requires_java_7() {
        assert_eq!(opcode_definition(0xBA).unwrap().introduced_major, 51);
        assert_eq!(opcode_definition(0x00).unwrap().introduced_major, 45);
    }

    #[test]
    fn wide_modifiable_set_matches_jvms() {
        for opcode in [
            0x15, 0x16, 0x17, 0x18, 0x19, 0x36, 0x37, 0x38, 0x39, 0x3A, 0xA9, 0x84,
        ] {
            assert!(is_wide_modifiable(opcode));
        }
        for opcode in [0x00, 0x10, 0x1A, 0xB1, 0xC4] {
            assert!(!is_wide_modifiable(opcode));
        }
    }

    #[test]
    fn lookup_matches_definitions() {
        for definition in DEFINITIONS {
            let found = opcode_definition(definition.opcode).unwrap();
            assert_eq!(found.mnemonic, definition.mnemonic);
            assert_eq!(found.encoding, definition.encoding);
        }
    }
}
