//! Deterministic mutation robustness tests (JRX-M1-009 §15.2 mutation fuzz
//! precursor; runs on stable without nightly tooling).
//!
//! Representative valid samples are mutated byte-by-byte and truncated at
//! every offset. The parser must always return a structured result — never
//! panic, never hang (the decoder advances at least one byte per step).

use std::path::PathBuf;

use classveil_engine::classfile::{ClassParser, ParseOptions};

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .canonicalize()
        .expect("corpus missing; run scripts/test/build-corpus.sh")
}

const REPRESENTATIVE: &[&str] = &[
    "java8/Minimal.class",
    "java8/Switches.class",
    "java8/Exceptions.class",
    "synthetic/v69_all_tags.class",
    "synthetic/switch_dense.class",
];

#[test]
fn byte_mutations_never_panic() {
    let root = corpus_root();
    let options = ParseOptions::default();
    let mut cases = 0usize;
    for path in REPRESENTATIVE {
        let base = std::fs::read(root.join(path)).unwrap();
        for position in 0..base.len() {
            for replacement in [0x00u8, 0xFF, 0x80] {
                let mutated = {
                    let mut bytes = base.clone();
                    bytes[position] = replacement;
                    bytes
                };
                let _ = ClassParser::parse(&mutated, &options);
                cases += 1;
            }
        }
    }
    assert!(cases > 3000, "mutation sweep too small: {cases}");
}

#[test]
fn truncations_never_panic() {
    let root = corpus_root();
    let options = ParseOptions::default();
    for path in REPRESENTATIVE {
        let base = std::fs::read(root.join(path)).unwrap();
        for cut in 0..=base.len() {
            let _ = ClassParser::parse(&base[..cut], &options);
        }
    }
}

#[test]
fn length_field_bombardment_is_budgeted() {
    // Every u4 length-ish position flooded with 0xFFFFFFFF must fail fast
    // with a structured error, never allocate unboundedly.
    let root = corpus_root();
    let base = std::fs::read(root.join("java8/Switches.class")).unwrap();
    let options = ParseOptions::default();
    for position in 0..base.len().saturating_sub(4) {
        let mut bytes = base.clone();
        bytes[position..position + 4].copy_from_slice(&[0xFF; 4]);
        let _ = ClassParser::parse(&bytes, &options);
    }
}
