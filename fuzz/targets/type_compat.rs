#![no_main]

//! Verification type compatibility + stack effect fuzz target
//! (JRX-M2-010 FZ-004/005): assignability and fixed-effect resolution
//! over arbitrary type pairs must never panic.

use classveil_engine::semantic::effect::{check_input, resolve_fixed};
use classveil_engine::semantic::types::compatibility::is_assignable;
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::types::merge::{MergeDomain, merge_types};
use classveil_engine::semantic::types::{ObjectType, UninitializedObject, VerificationType};
use libfuzzer_sys::fuzz_target;

fn value(byte: u8) -> VerificationType {
    match byte % 10 {
        0 => VerificationType::Top,
        1 => VerificationType::Integer,
        2 => VerificationType::Float,
        3 => VerificationType::Long,
        4 => VerificationType::Double,
        5 => VerificationType::Null,
        6 => VerificationType::object("java/lang/String"),
        7 => VerificationType::object("java/util/ArrayList"),
        8 => VerificationType::Uninitialized(UninitializedObject {
            allocation_site: u32::from(byte),
            allocated_type: ObjectType::class("java/lang/StringBuilder"),
        }),
        _ => VerificationType::UninitializedThis,
    }
}

fuzz_target!(|data: &[u8]| {
    let hierarchy = BuiltinHierarchy::new();
    for chunk in data.chunks(3) {
        let a = value(chunk[0]);
        let b = value(chunk.get(1).copied().unwrap_or(0));
        let _ = is_assignable(&a, &b, &hierarchy);
        let _ = merge_types(&a, &b, MergeDomain::Locals, &hierarchy);
        let _ = merge_types(&a, &b, MergeDomain::Stack, &hierarchy);
        if let Some(effect) = resolve_fixed(chunk.get(2).copied().unwrap_or(0)) {
            for input in &effect.inputs {
                let _ = check_input(input, &a, "fuzz");
            }
            let _ = effect.slot_delta();
        }
    }
});