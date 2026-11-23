//! M4 recovery performance baseline (JRX-M4-012 §19).
//!
//! Ignored by default; run explicitly in release mode:
//!
//! ```text
//! cargo test --release -p classveil-engine --test recovery_perf -- --ignored --nocapture
//! ```
//!
//! Measures whole-class recovery latency (bytecode → source) across the M3
//! corpus with `std::time::Instant` (deterministic timing, no external bench
//! crates), reports median/P95 and asserts a generous regression ceiling so a
//! pathological blow-up fails the gate. Numbers are environment dependent and
//! therefore only recorded into docs/engineering/m4-performance-baseline.md by
//! a human on the acceptance machine, not asserted for exact values.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use classveil_engine::recovery::limits::CancellationToken;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryScopeDescriptor,
    recover_with_cancellation,
};

const REPS: usize = 20;

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m3/java8")
        .canonicalize()
        .expect("m3 corpus missing; run scripts/test/build-corpus.sh")
}

fn class_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus_root())
        .expect("corpus dir")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "class"))
        .collect();
    files.sort();
    files
}

#[test]
#[ignore]
fn recovery_latency_within_ceiling() {
    let files = class_files();
    assert!(!files.is_empty());

    // Warm the code path once outside the measured samples.
    for path in &files {
        let _ = recover(std::fs::read(path).unwrap());
    }

    let mut samples: Vec<Duration> = Vec::new();
    for path in &files {
        let bytes = std::fs::read(path).unwrap();
        let mut best = Duration::from_secs(u64::MAX);
        for _ in 0..REPS {
            let start = Instant::now();
            let outcome = recover(bytes.clone());
            let elapsed = start.elapsed();
            assert!(outcome.result.is_some(), "{} must recover", path.display());
            best = best.min(elapsed);
        }
        samples.push(best);
    }

    samples.sort();
    let median = samples[samples.len() / 2];
    let p95_index = (samples.len() as f64 * 0.95).ceil() as usize - 1;
    let p95 = samples[p95_index.min(samples.len() - 1)];
    println!("recovery samples = {}", samples.len());
    println!("median = {median:?}, p95 = {p95:?}");

    // Generous ceiling guards a 10x+ pathological regression on this corpus
    // while staying machine-independent enough not to flake.
    let ceiling = Duration::from_millis(50);
    assert!(
        p95 < ceiling,
        "p95 recovery latency {p95:?} exceeded the {ceiling:?} ceiling"
    );
}

fn recover(
    bytes: Vec<u8>,
) -> classveil_engine::recovery::RecoveryOutcome<
    classveil_engine::recovery::orchestration::RecoveryResult,
> {
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId("perf".into()),
        inputs: vec![RecoveryInput::ClassBytes(bytes)],
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    recover_with_cancellation(&request, CancellationToken::new())
}
