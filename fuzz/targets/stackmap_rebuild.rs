#![no_main]

//! StackMapTable reconstruction + frame compatibility fuzz target
//! (JRX-M2-010 FZ-007/008): arbitrary frame tables parsed and rebuilt
//! against real method contexts must never panic.

use classveil_engine::classfile::attribute::stackmap::parse_stack_map_table;
use classveil_engine::classfile::binary::ClassReader;
use classveil_engine::classfile::limits::AllocationBudget;
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::frame::context::MethodContext;
use classveil_engine::semantic::frame::state::initialize_frame;
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::stackmap::{compare_frame, rebuild_frames};
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::SemanticLimits;
use libfuzzer_sys::fuzz_target;

const FIXTURE: &[u8] = include_bytes!("../../tests/corpus/m2/synthetic/ds010_stackmap.class");

fuzz_target!(|data: &[u8]| {
    let mut budget = AllocationBudget::new(1024 * 1024);
    let table = match parse_stack_map_table(&mut ClassReader::new(data), &mut budget) {
        Ok(table) => table,
        Err(_) => return,
    };
    let parsed = match ClassParser::parse(FIXTURE, &ParseOptions::default()) {
        Ok(parsed) => parsed,
        Err(_) => return,
    };
    let class = &parsed.class_file;
    let hierarchy = BuiltinHierarchy::with_class_file(class);
    for method in &class.methods {
        let input = match adapt_method(class, method) {
            Ok(input) => input,
            Err(_) => continue,
        };
        let context = match MethodContext::build(&input) {
            Ok(context) => context,
            Err(_) => continue,
        };
        let Some(decoded) = input.code.bytecode.as_ref() else {
            continue;
        };
        if let Ok(resolved) = rebuild_frames(
            &table,
            &context,
            &class.constant_pool,
            decoded,
            &SemanticLimits::default(),
        ) {
            if let Ok(frame) = initialize_frame(&context) {
                for declared in &resolved {
                    let _ = compare_frame(declared, &frame, &hierarchy);
                }
            }
        }
    }
});