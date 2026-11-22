//! Golden tests for semantic validation reports (JRX-TECH-017 §8, M2-J).
//!
//! Representative M2 corpus samples are validated and their reports
//! serialized to JSON, compared against `tests/golden/semantic/*.json`.
//! Baseline updates require explicit intent: `CLASSVEIL_UPDATE_GOLDEN=1`
//! (TECH-017 §8.4 forbids silent baseline overwrites). M1 goldens under
//! `tests/golden/classfile` are untouched.

use std::path::PathBuf;

use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::validation::{SemanticOptions, SemanticValidator};

/// Representative samples covering legal semantics, the invalid family,
/// StackMapTable encodings and a javac fixture.
const REPRESENTATIVE: &[&str] = &[
    "synthetic/ds001_primitives.class",
    "synthetic/ds005_control.class",
    "synthetic/ds008_lifecycle.class",
    "synthetic/ds009_exceptions.class",
    "synthetic/ds010_stackmap.class",
    "synthetic/ds011_legacy.class",
    "synthetic/invtypemismatch.class",
    "synthetic/invstackmaptype.class",
    "java8/SemanticCtor.class",
];

fn workspace_tests() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests")
        .canonicalize()
        .expect("tests directory missing")
}

fn golden_name(sample_path: &str) -> String {
    sample_path.replace('/', "__") + ".json"
}

#[test]
fn semantic_goldens_match() {
    let tests = workspace_tests();
    let corpus = tests.join("corpus/m2");
    let update = std::env::var("CLASSVEIL_UPDATE_GOLDEN").as_deref() == Ok("1");
    let golden_dir = tests.join("golden/semantic");
    std::fs::create_dir_all(&golden_dir).unwrap();

    let mut checked = 0;
    let mut failures = Vec::new();
    for sample in REPRESENTATIVE {
        let bytes = std::fs::read(corpus.join(sample))
            .unwrap_or_else(|_| panic!("{sample} missing; run scripts/test/build-corpus.sh"));
        let parsed = ClassParser::parse(&bytes, &ParseOptions::default())
            .unwrap_or_else(|e| panic!("{sample}: {e}"));
        let report =
            SemanticValidator::validate_class(&parsed.class_file, &SemanticOptions::default());
        let actual = serde_json::to_value(&report).expect("report serialization failed");
        let golden_path = golden_dir.join(golden_name(sample));
        if update {
            std::fs::write(
                &golden_path,
                serde_json::to_string_pretty(&actual).unwrap() + "\n",
            )
            .unwrap();
            checked += 1;
            continue;
        }
        let expected_text = std::fs::read_to_string(&golden_path).unwrap_or_else(|_| {
            panic!("golden missing for {sample}; create with CLASSVEIL_UPDATE_GOLDEN=1")
        });
        let expected: serde_json::Value =
            serde_json::from_str(&expected_text).expect("golden JSON invalid");
        if actual != expected {
            failures.push(*sample);
        }
        checked += 1;
    }
    assert!(
        checked >= 8,
        "too few semantic golden comparisons: {checked}"
    );
    assert!(
        failures.is_empty(),
        "semantic golden mismatches (review diff, then update with CLASSVEIL_UPDATE_GOLDEN=1 if intentional):\n{}",
        failures.join("\n")
    );
}
