#![no_main]

//! Bytecode decoder fuzz target: arbitrary instruction streams.

use classveil_engine::classfile::bytecode::decode_code;
use classveil_engine::classfile::limits::{AllocationBudget, ParseLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = ParseLimits::default();
    let mut budget = AllocationBudget::new(limits.max_total_allocation);
    let _ = decode_code(data, 69, &limits, &mut budget);
});