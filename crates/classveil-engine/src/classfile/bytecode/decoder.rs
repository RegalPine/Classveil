//! Bytecode decoder (JRX-M1-007 §6–10).
//!
//! Registry-driven decoding of fixed-length instructions, aligned switch
//! instructions and wide prefixes. Only structural decoding happens here;
//! operand stack semantics and type state belong to M2+.

use super::super::attribute::KnownAttribute;
use super::super::constant_pool::ConstantPoolIndex;
use super::super::error::ClassParseError;
use super::super::limits::{AllocationBudget, ParseLimits};
use super::super::structure::ClassFile;
use super::instruction::{
    DecodedCode, InstructionBoundaryMap, InstructionOperands, RawInstruction,
};
use super::opcode::{InstructionEncoding, is_wide_modifiable, opcode_definition};

/// Decodes a complete Code byte array into instructions and a boundary map.
pub fn decode_code(
    code: &[u8],
    major: u16,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<DecodedCode, ClassParseError> {
    budget.charge(code.len() as u64 * std::mem::size_of::<RawInstruction>() as u64)?;
    let mut decoder = Decoder {
        code,
        pos: 0,
        major,
        limits,
        budget,
    };
    let mut instructions = Vec::new();
    while decoder.pos < code.len() {
        instructions.push(decoder.decode_instruction()?);
    }
    let boundaries = InstructionBoundaryMap::from_instructions(&instructions);
    Ok(DecodedCode {
        instructions,
        boundaries,
    })
}

/// Decodes bytecode for every Code attribute in a parsed class.
///
/// Invoked by the parse facade when `ParseOptions::parse_bytecode` is set;
/// raw code bytes are always preserved regardless.
pub fn decode_class_bytecode(
    class_file: &mut ClassFile,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
) -> Result<(), ClassParseError> {
    let major = class_file.version.major;
    for method in &mut class_file.methods {
        for attribute in &mut method.attributes {
            if let super::super::attribute::AttributeKind::Known(KnownAttribute::Code(code)) =
                &mut attribute.kind
            {
                code.bytecode = Some(decode_code(&code.code, major, limits, budget)?);
            }
        }
    }
    Ok(())
}

struct Decoder<'a> {
    code: &'a [u8],
    pos: usize,
    major: u16,
    limits: &'a ParseLimits,
    budget: &'a mut AllocationBudget,
}

impl Decoder<'_> {
    fn fail(&self, opcode: u8, start: usize, reason: impl Into<String>) -> ClassParseError {
        ClassParseError::InstructionDecodeFailed {
            code_offset: start as u32,
            opcode,
            reason: reason.into(),
        }
    }

    fn need(&self, start: usize, opcode: u8, count: usize) -> Result<&[u8], ClassParseError> {
        if self.pos + count > self.code.len() {
            return Err(self.fail(
                opcode,
                start,
                format!(
                    "truncated instruction: need {count} bytes, {} remaining",
                    self.code.len() - self.pos
                ),
            ));
        }
        Ok(&self.code[self.pos..self.pos + count])
    }

    fn u1(&mut self, start: usize, opcode: u8) -> Result<u8, ClassParseError> {
        let value = self.need(start, opcode, 1)?[0];
        self.pos += 1;
        Ok(value)
    }

    fn u2(&mut self, start: usize, opcode: u8) -> Result<u16, ClassParseError> {
        let bytes = self.need(start, opcode, 2)?;
        let value = u16::from_be_bytes([bytes[0], bytes[1]]);
        self.pos += 2;
        Ok(value)
    }

    fn i32(&mut self, start: usize, opcode: u8) -> Result<i32, ClassParseError> {
        let bytes = self.need(start, opcode, 4)?;
        let value = i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        self.pos += 4;
        Ok(value)
    }

    fn decode_instruction(&mut self) -> Result<RawInstruction, ClassParseError> {
        let start = self.pos;
        let opcode = self.code[start];
        self.pos += 1;
        let definition = opcode_definition(opcode)
            .ok_or_else(|| self.fail(opcode, start, format!("undefined opcode 0x{opcode:02X}")))?;
        if definition.introduced_major > self.major {
            return Err(self.fail(
                opcode,
                start,
                format!(
                    "{} requires major version >= {}, found {}",
                    definition.mnemonic, definition.introduced_major, self.major
                ),
            ));
        }

        let operands = match definition.encoding {
            InstructionEncoding::NoOperand => InstructionOperands::None,
            InstructionEncoding::Reserved => InstructionOperands::Reserved,
            InstructionEncoding::Int8 => {
                InstructionOperands::ImmediateI8(self.u1(start, opcode)? as i8)
            }
            InstructionEncoding::Int16 => {
                InstructionOperands::ImmediateI16(self.u2(start, opcode)? as i16)
            }
            InstructionEncoding::CpIndex1 => InstructionOperands::ConstantPool(ConstantPoolIndex(
                u16::from(self.u1(start, opcode)?),
            )),
            InstructionEncoding::CpIndex2 => {
                InstructionOperands::ConstantPool(ConstantPoolIndex(self.u2(start, opcode)?))
            }
            InstructionEncoding::Local1 => InstructionOperands::Local(self.u1(start, opcode)?),
            InstructionEncoding::Branch2 => {
                InstructionOperands::Branch(i32::from(self.u2(start, opcode)? as i16))
            }
            InstructionEncoding::Branch4 => InstructionOperands::Branch(self.i32(start, opcode)?),
            InstructionEncoding::InvokeInterface => {
                let index = ConstantPoolIndex(self.u2(start, opcode)?);
                let count = self.u1(start, opcode)?;
                let zero = self.u1(start, opcode)?;
                InstructionOperands::InvokeInterface { index, count, zero }
            }
            InstructionEncoding::InvokeDynamic => {
                let index = ConstantPoolIndex(self.u2(start, opcode)?);
                let zero = self.u2(start, opcode)?;
                InstructionOperands::InvokeDynamic { index, zero }
            }
            InstructionEncoding::TypeIndex => {
                InstructionOperands::Type(ConstantPoolIndex(self.u2(start, opcode)?))
            }
            InstructionEncoding::NewArray => InstructionOperands::NewArray(self.u1(start, opcode)?),
            InstructionEncoding::MultiANewArray => {
                let index = ConstantPoolIndex(self.u2(start, opcode)?);
                let dimensions = self.u1(start, opcode)?;
                InstructionOperands::MultiANewArray { index, dimensions }
            }
            InstructionEncoding::Iinc => {
                let index = self.u1(start, opcode)?;
                let constant = self.u1(start, opcode)? as i8;
                InstructionOperands::Iinc { index, constant }
            }
            InstructionEncoding::TableSwitch => self.table_switch(start, opcode)?,
            InstructionEncoding::LookupSwitch => self.lookup_switch(start, opcode)?,
            InstructionEncoding::Wide => self.wide(start, opcode)?,
        };

        let length = (self.pos - start) as u32;
        let operand_bytes = self.code[start + 1..self.pos].to_vec();
        self.budget.charge(operand_bytes.len() as u64)?;
        Ok(RawInstruction {
            offset: start as u32,
            opcode,
            mnemonic: definition.mnemonic,
            length,
            operand_bytes,
            operands,
        })
    }

    /// Skips 0–3 padding bytes so the next field is 4-byte aligned from the
    /// start of the code array.
    fn align(&mut self, start: usize, opcode: u8) -> Result<(), ClassParseError> {
        let padding = (4 - (self.pos % 4)) % 4;
        self.need(start, opcode, padding)?;
        self.pos += padding;
        Ok(())
    }

    fn table_switch(
        &mut self,
        start: usize,
        opcode: u8,
    ) -> Result<InstructionOperands, ClassParseError> {
        self.align(start, opcode)?;
        let default = self.i32(start, opcode)?;
        let low = self.i32(start, opcode)?;
        let high = self.i32(start, opcode)?;
        if low > high {
            return Err(self.fail(
                opcode,
                start,
                format!("tableswitch low {low} > high {high}"),
            ));
        }
        let count = (i64::from(high) - i64::from(low) + 1) as u64;
        if count > u64::from(self.limits.max_switch_cases) {
            return Err(ClassParseError::ResourceLimitExceeded {
                resource: "switch_cases".to_string(),
            });
        }
        if count * 4 > (self.code.len() - self.pos) as u64 {
            return Err(self.fail(opcode, start, "truncated tableswitch jump table"));
        }
        self.budget.charge(count * 4)?;
        let mut offsets = Vec::with_capacity(count as usize);
        for _ in 0..count {
            offsets.push(self.i32(start, opcode)?);
        }
        Ok(InstructionOperands::TableSwitch {
            default,
            low,
            high,
            offsets,
        })
    }

    fn lookup_switch(
        &mut self,
        start: usize,
        opcode: u8,
    ) -> Result<InstructionOperands, ClassParseError> {
        self.align(start, opcode)?;
        let default = self.i32(start, opcode)?;
        let npairs = self.i32(start, opcode)?;
        if npairs < 0 {
            return Err(self.fail(opcode, start, format!("lookupswitch npairs {npairs} < 0")));
        }
        let count = u64::from(npairs as u32);
        if count > u64::from(self.limits.max_switch_cases) {
            return Err(ClassParseError::ResourceLimitExceeded {
                resource: "switch_cases".to_string(),
            });
        }
        if count * 8 > (self.code.len() - self.pos) as u64 {
            return Err(self.fail(opcode, start, "truncated lookupswitch pair table"));
        }
        self.budget.charge(count * 8)?;
        let mut pairs = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let match_value = self.i32(start, opcode)?;
            let offset = self.i32(start, opcode)?;
            pairs.push((match_value, offset));
        }
        Ok(InstructionOperands::LookupSwitch { default, pairs })
    }

    fn wide(&mut self, start: usize, opcode: u8) -> Result<InstructionOperands, ClassParseError> {
        let modified = self.u1(start, opcode)?;
        if !is_wide_modifiable(modified) {
            return Err(self.fail(
                opcode,
                start,
                format!("wide cannot modify opcode 0x{modified:02X}"),
            ));
        }
        let index = self.u2(start, opcode)?;
        if modified == 0x84 {
            let constant = self.u2(start, opcode)? as i16;
            Ok(InstructionOperands::WideIinc { index, constant })
        } else {
            Ok(InstructionOperands::WideLocal {
                modified_opcode: modified,
                index,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::opcode::DEFINITIONS;
    use super::*;

    fn limits() -> ParseLimits {
        ParseLimits::default()
    }

    fn budget() -> AllocationBudget {
        AllocationBudget::new(16 * 1024 * 1024)
    }

    fn decode(code: &[u8]) -> Result<DecodedCode, ClassParseError> {
        decode_code(code, 69, &limits(), &mut budget())
    }

    #[test]
    fn decodes_simple_return() {
        let decoded = decode(&[0xB1]).unwrap();
        assert_eq!(decoded.instructions.len(), 1);
        assert_eq!(decoded.instructions[0].mnemonic, "return");
        assert_eq!(decoded.instructions[0].length, 1);
        assert!(decoded.boundaries.is_boundary(0));
    }

    #[test]
    fn decodes_immediates_and_indices() {
        let decoded =
            decode(&[0x10, 0xFF, 0x11, 0x01, 0x00, 0x12, 0x07, 0x13, 0x01, 0x02]).unwrap();
        assert_eq!(
            decoded.instructions[0].operands,
            InstructionOperands::ImmediateI8(-1)
        );
        assert_eq!(
            decoded.instructions[1].operands,
            InstructionOperands::ImmediateI16(256)
        );
        assert_eq!(
            decoded.instructions[2].operands,
            InstructionOperands::ConstantPool(ConstantPoolIndex(7))
        );
        assert_eq!(
            decoded.instructions[3].operands,
            InstructionOperands::ConstantPool(ConstantPoolIndex(258))
        );
    }

    #[test]
    fn decodes_branch_and_invoke_forms() {
        // goto -3; invokeinterface #5 count 2 zero 0; invokedynamic #9 zero 0
        let code = [0xA7, 0xFF, 0xFD, 0xB9, 0, 5, 2, 0, 0xBA, 0, 9, 0, 0];
        let decoded = decode(&code).unwrap();
        assert_eq!(
            decoded.instructions[0].operands,
            InstructionOperands::Branch(-3)
        );
        assert_eq!(
            decoded.instructions[1].operands,
            InstructionOperands::InvokeInterface {
                index: ConstantPoolIndex(5),
                count: 2,
                zero: 0
            }
        );
        assert_eq!(
            decoded.instructions[2].operands,
            InstructionOperands::InvokeDynamic {
                index: ConstantPoolIndex(9),
                zero: 0
            }
        );
    }

    #[test]
    fn invokedynamic_version_gate() {
        let code = [0xBA, 0, 9, 0, 0];
        let error = decode_code(&code, 50, &limits(), &mut budget()).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-INS-001");
        assert!(decode_code(&code, 51, &limits(), &mut budget()).is_ok());
    }

    fn tableswitch_bytes() -> Vec<u8> {
        // default=16, low=0, high=1, offsets [12, 16]
        let mut bytes = vec![0, 0, 0, 16];
        bytes.extend(&0i32.to_be_bytes());
        bytes.extend(&1i32.to_be_bytes());
        bytes.extend(&12i32.to_be_bytes());
        bytes.extend(&16i32.to_be_bytes());
        bytes
    }

    #[test]
    fn tableswitch_alignment_at_offset_zero() {
        let mut code = vec![0xAA];
        code.extend([0, 0, 0]); // 3 padding bytes
        code.extend(tableswitch_bytes());
        let decoded = decode(&code).unwrap();
        assert_eq!(decoded.instructions[0].length, 24);
        assert_eq!(
            decoded.instructions[0].operands,
            InstructionOperands::TableSwitch {
                default: 16,
                low: 0,
                high: 1,
                offsets: vec![12, 16]
            }
        );
        assert_eq!(decoded.instructions[0].operand_bytes.len(), 23);
    }

    #[test]
    fn tableswitch_alignment_after_nop() {
        let mut code = vec![0x00, 0xAA];
        code.extend([0, 0]); // 2 padding bytes (opcode at offset 1)
        code.extend(tableswitch_bytes());
        code.push(0xB1); // trailing return starts right after the switch
        let decoded = decode(&code).unwrap();
        assert_eq!(decoded.instructions[1].offset, 1);
        assert_eq!(decoded.instructions[1].length, 23);
        assert!(decoded.boundaries.is_boundary(24));
        assert_eq!(decoded.instructions[2].mnemonic, "return");
    }

    #[test]
    fn tableswitch_low_greater_than_high_fails() {
        let mut code = vec![0xAA, 0, 0, 0];
        code.extend(&0i32.to_be_bytes());
        code.extend(&2i32.to_be_bytes()); // low
        code.extend(&1i32.to_be_bytes()); // high
        assert!(decode(&code).is_err());
    }

    #[test]
    fn lookupswitch_pairs() {
        let mut code = vec![0xAB, 0, 0, 0];
        code.extend(&20i32.to_be_bytes()); // default
        code.extend(&2i32.to_be_bytes()); // npairs
        code.extend(&1i32.to_be_bytes());
        code.extend(&8i32.to_be_bytes());
        code.extend(&5i32.to_be_bytes());
        code.extend(&12i32.to_be_bytes());
        let decoded = decode(&code).unwrap();
        assert_eq!(
            decoded.instructions[0].operands,
            InstructionOperands::LookupSwitch {
                default: 20,
                pairs: vec![(1, 8), (5, 12)]
            }
        );
    }

    #[test]
    fn wide_forms() {
        // wide iload 300; wide iinc 300 -5; wide ret 7
        let mut code = vec![0xC4, 0x15];
        code.extend(&300u16.to_be_bytes());
        code.extend([0xC4, 0x84]);
        code.extend(&300u16.to_be_bytes());
        code.extend(&(-5i16).to_be_bytes());
        code.extend([0xC4, 0xA9]);
        code.extend(&7u16.to_be_bytes());
        let decoded = decode(&code).unwrap();
        assert_eq!(
            decoded.instructions[0].operands,
            InstructionOperands::WideLocal {
                modified_opcode: 0x15,
                index: 300
            }
        );
        assert_eq!(
            decoded.instructions[1].operands,
            InstructionOperands::WideIinc {
                index: 300,
                constant: -5
            }
        );
        assert_eq!(
            decoded.instructions[2].operands,
            InstructionOperands::WideLocal {
                modified_opcode: 0xA9,
                index: 7
            }
        );
    }

    #[test]
    fn wide_invalid_modifier_fails() {
        assert!(decode(&[0xC4, 0x00, 0, 0]).is_err());
        assert!(decode(&[0xC4, 0xB1, 0, 0]).is_err());
    }

    #[test]
    fn undefined_opcode_fails() {
        let error = decode(&[0xCB]).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-INS-001");
        assert!(error.to_string().contains("undefined opcode"));
    }

    #[test]
    fn reserved_opcodes_decode() {
        for opcode in [0xCA, 0xFE, 0xFF] {
            let decoded = decode(&[opcode]).unwrap();
            assert_eq!(
                decoded.instructions[0].operands,
                InstructionOperands::Reserved
            );
        }
    }

    #[test]
    fn truncation_at_every_cut_fails() {
        let code = [0x11, 0x01, 0x00, 0xB6, 0x00, 0x05, 0xB1];
        // Cuts inside an instruction must fail; complete prefixes decode.
        for cut in [1, 2, 4, 5] {
            assert!(
                decode(&code[..cut]).is_err(),
                "expected failure at cut {cut}"
            );
        }
        for cut in [3, 6, 7] {
            assert!(
                decode(&code[..cut]).is_ok(),
                "expected success at cut {cut}"
            );
        }
    }

    #[test]
    fn decodes_every_registered_opcode() {
        // Build a stream containing one minimal instance of each definition.
        let mut code: Vec<u8> = Vec::new();
        for definition in DEFINITIONS {
            let opcode = definition.opcode;
            match definition.encoding {
                InstructionEncoding::NoOperand | InstructionEncoding::Reserved => {
                    code.push(opcode);
                }
                InstructionEncoding::Int8
                | InstructionEncoding::Local1
                | InstructionEncoding::CpIndex1
                | InstructionEncoding::NewArray => {
                    code.extend([opcode, 1]);
                }
                InstructionEncoding::Int16
                | InstructionEncoding::CpIndex2
                | InstructionEncoding::TypeIndex
                | InstructionEncoding::Branch2
                | InstructionEncoding::Iinc => {
                    code.extend([opcode, 0, 1]);
                }
                InstructionEncoding::Branch4 => {
                    code.extend([opcode, 0, 0, 0, 0]);
                }
                InstructionEncoding::InvokeInterface => {
                    code.extend([opcode, 0, 1, 1, 0]);
                }
                InstructionEncoding::InvokeDynamic => {
                    code.extend([opcode, 0, 1, 0, 0]);
                }
                InstructionEncoding::MultiANewArray => {
                    code.extend([opcode, 0, 1, 1]);
                }
                InstructionEncoding::TableSwitch => {
                    code.push(opcode);
                    let padding = (4 - (code.len() % 4)) % 4;
                    code.extend(std::iter::repeat_n(0u8, padding));
                    code.extend(&0i32.to_be_bytes()); // default
                    code.extend(&0i32.to_be_bytes()); // low
                    code.extend(&0i32.to_be_bytes()); // high
                    code.extend(&0i32.to_be_bytes()); // one offset
                }
                InstructionEncoding::LookupSwitch => {
                    code.push(opcode);
                    let padding = (4 - (code.len() % 4)) % 4;
                    code.extend(std::iter::repeat_n(0u8, padding));
                    code.extend(&0i32.to_be_bytes()); // default
                    code.extend(&0i32.to_be_bytes()); // npairs
                }
                InstructionEncoding::Wide => {
                    code.extend([opcode, 0x15, 0, 0]);
                }
            }
        }
        let decoded = decode(&code).unwrap();
        assert_eq!(decoded.instructions.len(), DEFINITIONS.len());
        let covered: std::collections::HashSet<u8> =
            decoded.instructions.iter().map(|i| i.opcode).collect();
        assert_eq!(covered.len(), DEFINITIONS.len());
        // Boundary map partitions the code array exactly.
        let mut expected = 0u32;
        for instruction in &decoded.instructions {
            assert_eq!(instruction.offset, expected);
            assert!(decoded.boundaries.is_boundary(expected));
            expected += instruction.length;
        }
        assert_eq!(expected as usize, code.len());
    }

    #[test]
    fn budget_exhaustion_is_resource_error() {
        let mut tiny = AllocationBudget::new(1);
        let error = decode_code(&[0xB1; 100], 69, &limits(), &mut tiny).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }

    #[test]
    fn switch_case_budget_is_enforced() {
        let mut code = vec![0xAA, 0, 0, 0];
        code.extend(&0i32.to_be_bytes());
        code.extend(&0i32.to_be_bytes());
        code.extend(&100_000i32.to_be_bytes()); // high - low + 1 > 65536
        let mut limits = limits();
        limits.max_switch_cases = 10;
        let error = decode_code(&code, 69, &limits, &mut budget()).unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }

    #[test]
    fn iinc_and_multianewarray() {
        let decoded = decode(&[0x84, 2, 0xFB, 0xC5, 0, 9, 3]).unwrap();
        assert_eq!(
            decoded.instructions[0].operands,
            InstructionOperands::Iinc {
                index: 2,
                constant: -5
            }
        );
        assert_eq!(
            decoded.instructions[1].operands,
            InstructionOperands::MultiANewArray {
                index: ConstantPoolIndex(9),
                dimensions: 3
            }
        );
    }
}
