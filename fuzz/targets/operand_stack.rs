#![no_main]

//! Operand stack fuzz target (JRX-M2-010 FZ-002): arbitrary operation
//! streams must never panic and must preserve slot accounting.

use classveil_engine::semantic::stack::{OperandStack, StackOperation, StackValue};
use classveil_engine::semantic::types::VerificationType;
use libfuzzer_sys::fuzz_target;

fn value(byte: u8) -> VerificationType {
    match byte % 6 {
        0 => VerificationType::Integer,
        1 => VerificationType::Float,
        2 => VerificationType::Long,
        3 => VerificationType::Double,
        4 => VerificationType::Null,
        _ => VerificationType::object("java/lang/Object"),
    }
}

fn operation(byte: u8) -> StackOperation {
    match byte % 9 {
        0 => StackOperation::Pop,
        1 => StackOperation::Pop2,
        2 => StackOperation::Dup,
        3 => StackOperation::DupX1,
        4 => StackOperation::DupX2,
        5 => StackOperation::Dup2,
        6 => StackOperation::Dup2X1,
        7 => StackOperation::Dup2X2,
        _ => StackOperation::Swap,
    }
}

fuzz_target!(|data: &[u8]| {
    let mut stack = OperandStack::new(16);
    for chunk in data.chunks(2) {
        let op = chunk[0];
        let arg = chunk.get(1).copied().unwrap_or(0);
        if op % 2 == 0 {
            let _ = stack.push(StackValue::new(value(arg)));
        } else {
            let _ = stack.apply(operation(arg));
        }
        let sum: u32 = stack.values().iter().map(|v| v.slots()).sum();
        assert_eq!(stack.slot_count(), sum);
    }
});