//! M4 recovery fuzz / robustness tests (JRX-M4-012 §18).
//!
//! The full orchestrator is fed mutated and truncated class bytes as well as
//! deterministic pseudo-random buffers. The recovery pipeline must always
//! terminate with a structured `RecoveryOutcome` — never panic, never hang —
//! regardless of input (§18.4 safety requirement, `#![forbid(unsafe_code)]`).
//!
//! All inputs are deterministic (fixed seed LCG, frozen decision), so a
//! regression reproduces byte-for-byte; there is no proptest/nightly dependency.

use std::path::PathBuf;

use classveil_engine::recovery::limits::CancellationToken;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryResult, RecoveryScopeDescriptor,
    recover_with_cancellation,
};
use classveil_engine::recovery::{RecoveryOutcome, RecoveryStatus};

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .canonicalize()
        .expect("corpus missing; run scripts/test/build-corpus.sh")
}

/// Never panics and always yields a structured outcome for arbitrary bytes.
fn recover_never_panics(bytes: Vec<u8>) -> RecoveryOutcome<RecoveryResult> {
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId("fuzz".into()),
        inputs: vec![RecoveryInput::ClassBytes(bytes)],
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    let outcome = recover_with_cancellation(&request, CancellationToken::new());
    // Frozen invariant: a non-Complete outcome always keeps at least one
    // diagnostic (Failure-visible, JRX-M4-012 §4.3 / §11.4).
    if outcome.status != RecoveryStatus::Complete {
        assert!(
            !outcome.diagnostics.is_empty(),
            "non-complete outcome must carry a diagnostic (status {:?})",
            outcome.status
        );
    }
    outcome
}

const REPRESENTATIVE: &[&str] = &[
    "java8/Minimal.class",
    "m3/java8/LoopFor.class",
    "m3/java8/TryCatchBasic.class",
];

/// §18.3 single-byte mutations across representative classes never panic.
#[test]
fn byte_mutations_never_panic() {
    let root = corpus_root();
    let mut cases = 0usize;
    for path in REPRESENTATIVE {
        let base = std::fs::read(root.join(path)).unwrap();
        for position in 0..base.len() {
            for replacement in [0x00u8, 0xFF] {
                let mut mutated = base.clone();
                mutated[position] = replacement;
                let _ = recover_never_panics(mutated);
                cases += 1;
            }
        }
    }
    assert!(cases > 100, "expected a broad mutation sweep, saw {cases}");
}

/// §18.3 prefix truncation at every offset never panics.
#[test]
fn truncations_never_panic() {
    let root = corpus_root();
    let base = std::fs::read(root.join("m3/java8/TryCatchMulti.class")).unwrap();
    for end in 0..base.len() {
        let _ = recover_never_panics(base[..end].to_vec());
    }
}

/// §18.2 deterministic pseudo-random buffers (garbage, magic-prefixed, and
/// structurally plausible) never panic and never hang.
#[test]
fn pseudo_random_inputs_never_panic() {
    // xorshift64: deterministic, dependency-free generator.
    let mut state = 0x1234_5678_9abc_def1u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..512 {
        let len = (next() % 512) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| (next() & 0xff) as u8).collect();
        // Half of the samples carry a CAFEBABE magic so the parser reaches the
        // structure walk instead of bailing at the header check.
        if bytes.len() >= 4 && next() % 2 == 0 {
            bytes[..4].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
        }
        let _ = recover_never_panics(bytes);
    }
}
