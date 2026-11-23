//! M4 recovery test corpus, golden, property and semantic-equivalence sweeps
//! (JRX-M4-012 §5–17, §20–21).
//!
//! These integration tests drive the frozen M4-J orchestrator over the shared
//! `.class` corpus, exercising the whole bytecode → model → AST → source link.
//! Design rules that keep this honest (JRX-M4-ADR-111/112/113/114):
//!
//! - Recovery of any well-formed class file must terminate without panicking
//!   and produce a result; unsupported or partial methods are permitted, but a
//!   hard failure is only allowed for genuinely malformed input.
//! - Every sweep is deterministic (no external tool, no RNG, no proptest
//!   dependency): the same bytes must yield a byte-identical compilation unit
//!   and identical statuses across runs (§21).
//! - Differential/semantic-equivalence is *structural* here (balanced braces,
//!   preserved class/method identity), never raw text equality against a
//!   decompiler (ADR-114); recompiling with `javac` belongs to the M4-L gate.
//! - Golden snapshots are blessed explicitly via `CV_BLESS_GOLDEN=1` so a
//!   silent regeneration can never mask a regression.

use std::path::{Path, PathBuf};

use classveil_engine::recovery::RecoveryOutcome;
use classveil_engine::recovery::RecoveryStatus;
use classveil_engine::recovery::limits::CancellationToken;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryResult, RecoveryScopeDescriptor,
    recover_with_cancellation,
};

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .canonicalize()
        .expect("corpus missing; run scripts/test/build-corpus.sh")
}

fn golden_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/recovery")
}

fn class_files(dir: &str) -> Vec<PathBuf> {
    let root = corpus_root().join(dir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("corpus dir {dir:?} unreadable: {error}"))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "class"))
        .collect();
    files.sort();
    files
}

fn recover_bytes(bytes: Vec<u8>) -> RecoveryOutcome<RecoveryResult> {
    let request = RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
            "corpus".to_string(),
        ),
        inputs: vec![RecoveryInput::ClassBytes(bytes)],
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    recover_with_cancellation(&request, CancellationToken::new())
}

/// Reads the source of the first compilation unit, if any.
fn first_source(result: &RecoveryResult) -> Option<String> {
    result
        .compilation_units
        .first()
        .map(|unit| unit.source.clone())
}

fn rank(status: RecoveryStatus) -> u8 {
    match status {
        RecoveryStatus::Complete => 0,
        RecoveryStatus::Approximate => 1,
        RecoveryStatus::Partial => 2,
        RecoveryStatus::Unsupported => 3,
        RecoveryStatus::Cancelled => 4,
        RecoveryStatus::Failed => 5,
    }
}

/// §5 Corpus + §21 Determinism: recovering every Java 8 / M3 corpus class must
/// terminate, and running it twice must yield a byte-identical source and
/// identical statuses.
#[test]
fn corpus_recovery_terminates_and_is_deterministic() {
    let files = class_files("m3/java8");
    assert!(!files.is_empty(), "m3/java8 corpus must exist");
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let outcome = recover_bytes(bytes.clone());
        assert!(
            matches!(
                outcome.status,
                RecoveryStatus::Complete | RecoveryStatus::Partial | RecoveryStatus::Approximate
            ),
            "well-formed corpus class {name} must publish a consistent result (got {:?})",
            outcome.status
        );
        let result = outcome
            .result
            .unwrap_or_else(|| panic!("{name} produced no result"));

        let second = recover_bytes(bytes);
        let second_result = second.result.expect("second run must publish");
        assert_eq!(
            first_source(&result),
            first_source(&second_result),
            "{name}: recovery source must be deterministic"
        );
        assert_eq!(
            result.classes, second_result.classes,
            "{name}: class results must be deterministic"
        );
    }
}

/// §5 Corpus + §16 structural equivalence: every published class keeps its
/// type identity and emits brace-balanced source.
#[test]
fn corpus_source_preserves_identity_and_is_structurally_balanced() {
    for path in class_files("m3/java8") {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let result = recover_bytes(bytes)
            .result
            .expect("corpus class must recover");
        let source = first_source(&result).expect("published source present");
        let opens = source.matches('{').count();
        let closes = source.matches('}').count();
        assert_eq!(opens, closes, "{name}: braces must balance");
        assert!(
            source.contains("class") || source.contains("interface"),
            "{name}: a type declaration must survive"
        );
        for class in &result.classes {
            let simple = class.class_id.rsplit('/').next().unwrap_or(&class.class_id);
            assert!(
                source.contains(simple),
                "{name}: recovered source must name {simple}"
            );
        }
    }
}

/// §17 Property: the summary must be computed from the actual per-method
/// results, and the class aggregate must be the worst method status.
#[test]
fn corpus_summary_and_aggregate_follow_results() {
    for path in class_files("m3/java8") {
        let bytes = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let result = recover_bytes(bytes)
            .result
            .expect("corpus class must recover");
        for class in &result.classes {
            let counted = class.methods.len();
            assert_eq!(
                result.summary.total_methods, counted,
                "{name}: total_methods must equal the method results"
            );
            let accounted = result.summary.completed_methods
                + result.summary.partial_methods
                + result.summary.failed_methods
                + result.summary.unsupported_methods;
            assert_eq!(
                accounted, counted,
                "{name}: every method must be counted exactly once"
            );
            let worst = class
                .methods
                .iter()
                .map(|method| rank(method.status))
                .max()
                .unwrap_or(0);
            assert!(
                rank(class.status) >= worst || class.methods.is_empty(),
                "{name}: aggregate must be at least the worst method"
            );
        }
    }
}

/// §8.4 Cancelled is never Failed: a pre-cancelled token stops every class.
#[test]
fn cancellation_never_reports_failure() {
    for path in class_files("m3/java8") {
        let bytes = std::fs::read(&path).unwrap();
        let request = RecoveryRequest {
            request_id: classveil_engine::recovery::orchestration::RecoveryRequestId(
                "cancel".to_string(),
            ),
            inputs: vec![RecoveryInput::ClassBytes(bytes)],
            scope: RecoveryScopeDescriptor::Class,
            options: RecoveryOptions::default(),
        };
        let token = CancellationToken::new();
        token.cancel();
        let outcome = recover_with_cancellation(&request, token);
        assert_eq!(outcome.status, RecoveryStatus::Cancelled);
        assert_ne!(outcome.status, RecoveryStatus::Failed);
        assert!(outcome.result.is_none(), "cancelled work publishes nothing");
    }
}

/// §20 Regression + §4.3 No false pass: malformed and regression inputs must
/// never panic; they may fail, but a hard failure must keep its diagnostics.
#[test]
fn malformed_and_regression_inputs_never_panic() {
    let mut scanned = 0usize;
    for dir in ["malformed", "regression"] {
        for path in class_files(dir) {
            let bytes = std::fs::read(&path).unwrap();
            let outcome = recover_bytes(bytes);
            scanned += 1;
            if outcome.status == RecoveryStatus::Failed {
                assert!(
                    !outcome.diagnostics.is_empty(),
                    "{}: a failed recovery must keep diagnostics",
                    path.display()
                );
            }
        }
    }
    assert!(scanned > 0, "malformed/regression corpus must exist");
}

/// §5.6 Golden snapshot: pins the recovered source for a representative
/// corpus class. Regenerate deliberately with `CV_BLESS_GOLDEN=1`.
#[test]
fn golden_recovery_snapshot_matches() {
    let path = corpus_root().join("m3/java8/LoopFor.class");
    let bytes = std::fs::read(&path).expect("LoopFor.class present in corpus");
    let result = recover_bytes(bytes)
        .result
        .expect("LoopFor must recover to a result");
    let source = first_source(&result).expect("LoopFor must publish source");

    let golden_path = golden_root().join("LoopFor.java");
    let blessed = std::env::var("CV_BLESS_GOLDEN").is_ok_and(|value| value == "1");
    if blessed || !golden_path.exists() {
        if !blessed {
            panic!(
                "golden {} missing; regenerate with CV_BLESS_GOLDEN=1",
                golden_path.display()
            );
        }
        write_golden(&golden_path, &source);
        return;
    }
    let expected = std::fs::read_to_string(&golden_path).expect("golden readable");
    assert_eq!(
        normalize(&source),
        normalize(&expected),
        "recovered source diverged from the golden snapshot"
    );
}

fn write_golden(path: &Path, source: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("golden dir creatable");
    std::fs::write(path, source).expect("golden writable");
}

fn normalize(text: &str) -> String {
    text.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
}
