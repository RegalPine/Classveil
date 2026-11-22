#![no_main]

//! Constant pool fuzz target: raw pool bytes at the newest supported major.

use classveil_engine::classfile::binary::ClassReader;
use classveil_engine::classfile::constant_pool::parse_constant_pool;
use classveil_engine::classfile::limits::{AllocationBudget, ParseLimits};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let limits = ParseLimits::default();
    let mut budget = AllocationBudget::new(limits.max_total_allocation);
    let mut reader = ClassReader::new(data);
    let _ = parse_constant_pool(&mut reader, 69, &limits, &mut budget);
});