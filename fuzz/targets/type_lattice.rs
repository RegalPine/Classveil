#![no_main]

//! Type lattice fuzz target (JRX-M3-012 FZ-010): the confidence-aware
//! merge must stay a commutative, join-bounded operation over the
//! verification type lattice — merging any pair of conclusions in
//! either order yields the same conclusion (meet-semilattice law
//! behind JRX-M3-010 §12.4).

use classveil_engine::analysis::type_analysis::{
    TypeConfidence, TypeProvenance, TypeState, merge_states,
};
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::types::verification_type::VerificationType;
use libfuzzer_sys::fuzz_target;

fn types(byte: u8) -> Vec<VerificationType> {
    (0..6usize)
        .map(|i| match (usize::from(byte) + i) % 6 {
            0 => VerificationType::Integer,
            1 => VerificationType::Long,
            2 => VerificationType::object("java/lang/String"),
            3 => VerificationType::object("java/lang/Object"),
            4 => VerificationType::Null,
            _ => VerificationType::Top,
        })
        .collect()
}

fn state(byte: u8) -> TypeState {
    let confidences = [
        TypeConfidence::Exact,
        TypeConfidence::Strong,
        TypeConfidence::Inferred,
        TypeConfidence::Conservative,
        TypeConfidence::Unknown,
    ];
    TypeState {
        ty: types(byte)[(byte >> 3) as usize % 6].clone(),
        confidence: confidences[(byte >> 1) as usize % 5],
        provenance: vec![TypeProvenance::Descriptor],
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 2 {
        return;
    }
    let hierarchy = BuiltinHierarchy::new();
    let a = state(data[0]);
    let b = state(data[1]);
    let left = merge_states(&a, &b, &hierarchy);
    let right = merge_states(&b, &a, &hierarchy);
    assert_eq!(left, right, "type merge is not commutative");
    // Confidence never rises above the weakest input.
    let weakest = a.confidence.max(b.confidence);
    assert!(
        left.confidence >= weakest,
        "merge raised confidence above the weakest evidence"
    );
    // Self-merge is idempotent on the conclusion core.
    let self_merge = merge_states(&a, &a, &hierarchy);
    assert_eq!(self_merge.ty, a.ty, "self-merge changed the type");
});
