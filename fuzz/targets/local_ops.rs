#![no_main]

//! Local variable fuzz target (JRX-M2-010 FZ-003): arbitrary load/store/
//! iinc streams must never panic and must preserve pair invariants.

use classveil_engine::semantic::locals::LocalVariableState;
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

fuzz_target!(|data: &[u8]| {
    let mut locals = LocalVariableState::new(16);
    for chunk in data.chunks(3) {
        let op = chunk[0] % 4;
        let index = u16::from(chunk.get(1).copied().unwrap_or(0)) % 20;
        let arg = chunk.get(2).copied().unwrap_or(0);
        match op {
            0 => {
                let _ = locals.write(index, value(arg));
            }
            1 => {
                let _ = locals.read(index);
            }
            2 => {
                let _ = locals.read_category2(index);
            }
            _ => {
                let _ = locals.increment(index);
            }
        }
        let _ = locals.check_invariants();
    }
});