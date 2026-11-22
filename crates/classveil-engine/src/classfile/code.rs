//! Code attribute structure (JRX-M1-007 §2–3, §12–13).
//!
//! Parses max_stack/max_locals, the raw code byte array, the exception
//! table and nested attributes. Instruction decoding layers on top of the
//! raw bytes (see the `bytecode` module); structural bounds are enforced
//! here so decoding always operates inside a validated region.

use serde::Serialize;

use super::attribute::{AttributeInfo, AttributeOwner, parse_attributes};
use super::binary::ClassReader;
use super::bytecode::DecodedCode;
use super::constant_pool::{ConstantPool, ConstantPoolIndex};
use super::diagnostics::DiagnosticCollector;
use super::error::ClassParseError;
use super::limits::{AllocationBudget, ParseLimits};
use super::version::ClassFileVersion;

/// One exception_table entry (JVMS 4.7.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExceptionHandler {
    /// Start of the protected region (inclusive).
    pub start_pc: u16,
    /// End of the protected region (exclusive).
    pub end_pc: u16,
    /// Handler entry offset.
    pub handler_pc: u16,
    /// Catch type Class entry; `None` (index 0) catches all (finally).
    pub catch_type: Option<ConstantPoolIndex>,
}

/// Parsed Code attribute.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CodeAttribute {
    /// Maximum operand stack depth.
    pub max_stack: u16,
    /// Maximum local variable slots.
    pub max_locals: u16,
    /// Raw bytecode bytes, preserved losslessly.
    pub code: Vec<u8>,
    /// Exception handlers in file order.
    pub exception_table: Vec<ExceptionHandler>,
    /// Nested attributes (LineNumberTable, StackMapTable, ...).
    pub attributes: Vec<AttributeInfo>,
    /// Decoded instructions; `None` when bytecode decoding is disabled or
    /// not yet performed. Raw `code` bytes are always preserved.
    pub bytecode: Option<DecodedCode>,
}

/// Parses a Code attribute payload within its isolated region.
pub fn parse_code_attribute(
    reader: &mut ClassReader<'_>,
    pool: &ConstantPool,
    version: ClassFileVersion,
    limits: &ParseLimits,
    budget: &mut AllocationBudget,
    collector: &mut DiagnosticCollector,
) -> Result<CodeAttribute, ClassParseError> {
    let max_stack = reader.read_u2()?;
    let max_locals = reader.read_u2()?;
    let code_length = reader.read_u4()?;
    if code_length == 0 || code_length >= 65_536 {
        return Err(ClassParseError::CodeParseFailed {
            offset: reader.offset(),
            reason: format!("code_length must be in (0, 65536), found {code_length}"),
        });
    }
    if code_length > limits.max_code_length {
        return Err(ClassParseError::ResourceLimitExceeded {
            resource: "code_length".to_string(),
        });
    }
    budget.charge(u64::from(code_length))?;
    let code = reader.read_bytes(code_length as usize)?.to_vec();

    let exception_count = reader.read_u2()?;
    budget.charge(u64::from(exception_count) * std::mem::size_of::<ExceptionHandler>() as u64)?;
    let mut exception_table = Vec::with_capacity(exception_count as usize);
    for _ in 0..exception_count {
        let start_pc = reader.read_u2()?;
        let end_pc = reader.read_u2()?;
        let handler_pc = reader.read_u2()?;
        let catch_raw = reader.read_u2()?;
        if start_pc >= end_pc || u32::from(end_pc) > code_length {
            return Err(ClassParseError::CodeParseFailed {
                offset: reader.offset(),
                reason: format!(
                    "exception table region [{start_pc}, {end_pc}) invalid for code_length {code_length}"
                ),
            });
        }
        if u32::from(handler_pc) >= code_length {
            return Err(ClassParseError::CodeParseFailed {
                offset: reader.offset(),
                reason: format!(
                    "exception handler_pc {handler_pc} outside code_length {code_length}"
                ),
            });
        }
        exception_table.push(ExceptionHandler {
            start_pc,
            end_pc,
            handler_pc,
            catch_type: (catch_raw != 0).then_some(ConstantPoolIndex(catch_raw)),
        });
    }

    let attributes = parse_attributes(
        reader,
        AttributeOwner::Code,
        pool,
        version,
        limits,
        budget,
        collector,
    )?;

    Ok(CodeAttribute {
        max_stack,
        max_locals,
        code,
        exception_table,
        attributes,
        bytecode: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::testutil::{ClassBuilder, code_payload};

    fn context() -> (
        ConstantPool,
        ClassFileVersion,
        ParseLimits,
        AllocationBudget,
        DiagnosticCollector,
    ) {
        let builder = ClassBuilder::minimal();
        let bytes = builder.build();
        let mut reader = ClassReader::new(&bytes);
        crate::classfile::header::parse_header(&mut reader).unwrap();
        let limits = ParseLimits::default();
        let mut budget = AllocationBudget::new(limits.max_total_allocation);
        let pool = crate::classfile::constant_pool::parse_constant_pool(
            &mut reader,
            52,
            &limits,
            &mut budget,
        )
        .unwrap();
        (
            pool,
            ClassFileVersion::new(52, 0),
            limits,
            budget,
            DiagnosticCollector::new(),
        )
    }

    #[test]
    fn parses_simple_code() {
        let (pool, version, limits, mut budget, mut collector) = context();
        let payload = code_payload(2, 1, &[0xB1], &[], &[]);
        let code = parse_code_attribute(
            &mut ClassReader::new(&payload),
            &pool,
            version,
            &limits,
            &mut budget,
            &mut collector,
        )
        .unwrap();
        assert_eq!(code.max_stack, 2);
        assert_eq!(code.max_locals, 1);
        assert_eq!(code.code, vec![0xB1]);
        assert!(code.exception_table.is_empty());
        assert!(code.attributes.is_empty());
    }

    #[test]
    fn parses_exception_table_with_finally() {
        let (pool, version, limits, mut budget, mut collector) = context();
        let payload = code_payload(1, 1, &[0, 0, 0, 0xB1], &[(0, 2, 3, 0), (0, 2, 3, 5)], &[]);
        let code = parse_code_attribute(
            &mut ClassReader::new(&payload),
            &pool,
            version,
            &limits,
            &mut budget,
            &mut collector,
        )
        .unwrap();
        assert_eq!(code.exception_table.len(), 2);
        assert!(code.exception_table[0].catch_type.is_none());
        assert_eq!(
            code.exception_table[1].catch_type,
            Some(ConstantPoolIndex(5))
        );
    }

    #[test]
    fn zero_code_length_is_rejected() {
        let (pool, version, limits, mut budget, mut collector) = context();
        let payload = code_payload(0, 0, &[], &[], &[]);
        let error = parse_code_attribute(
            &mut ClassReader::new(&payload),
            &pool,
            version,
            &limits,
            &mut budget,
            &mut collector,
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-ENG-CODE-001");
    }

    #[test]
    fn oversized_code_length_is_rejected_before_allocation() {
        let (pool, version, limits, mut budget, mut collector) = context();
        let used_before = budget.used();
        let mut payload = Vec::new();
        payload.extend([0, 1, 0, 1]);
        payload.extend(&u32::MAX.to_be_bytes());
        let error = parse_code_attribute(
            &mut ClassReader::new(&payload),
            &pool,
            version,
            &limits,
            &mut budget,
            &mut collector,
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-ENG-CODE-001");
        assert_eq!(budget.used(), used_before);
    }

    #[test]
    fn invalid_exception_bounds_are_rejected() {
        let (pool, version, limits, mut budget, mut collector) = context();
        // end_pc beyond code length
        let payload = code_payload(1, 1, &[0xB1], &[(0, 5, 0, 0)], &[]);
        assert!(
            parse_code_attribute(
                &mut ClassReader::new(&payload),
                &pool,
                version,
                &limits,
                &mut budget,
                &mut collector,
            )
            .is_err()
        );
        // start >= end
        let payload = code_payload(1, 1, &[0, 0xB1], &[(1, 1, 0, 0)], &[]);
        assert!(
            parse_code_attribute(
                &mut ClassReader::new(&payload),
                &pool,
                version,
                &limits,
                &mut budget,
                &mut collector,
            )
            .is_err()
        );
        // handler beyond code
        let payload = code_payload(1, 1, &[0, 0xB1], &[(0, 1, 9, 0)], &[]);
        assert!(
            parse_code_attribute(
                &mut ClassReader::new(&payload),
                &pool,
                version,
                &limits,
                &mut budget,
                &mut collector,
            )
            .is_err()
        );
    }

    #[test]
    fn code_length_limit_is_configurable() {
        let (pool, version, mut limits, mut budget, mut collector) = context();
        limits.max_code_length = 2;
        let payload = code_payload(1, 1, &[0, 0, 0xB1], &[], &[]);
        let error = parse_code_attribute(
            &mut ClassReader::new(&payload),
            &pool,
            version,
            &limits,
            &mut budget,
            &mut collector,
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-ENG-RES-001");
    }
}
