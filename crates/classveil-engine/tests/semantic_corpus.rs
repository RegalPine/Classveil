//! M2 semantic corpus tests (JRX-M2-010 §4, DS-001..012).
//!
//! Every sample in `tests/corpus/m2/manifest.json` is parsed and validated
//! with the semantic facade; the aggregated class status must match the
//! specification-derived `expected_status`. `ParseRejected` marks inputs
//! that M1 structural validation rejects before semantics can run.

use std::path::PathBuf;

use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::validation::{
    SemanticOptions, SemanticValidator, ValidationStatus,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Sample {
    path: String,
    expected_status: String,
    #[allow(dead_code)]
    sha256: String,
    #[allow(dead_code)]
    case_id: String,
    #[allow(dead_code)]
    test_category: String,
    #[allow(dead_code)]
    specification_reference: String,
    #[allow(dead_code)]
    origin: String,
    #[allow(dead_code)]
    class_version: String,
}

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m2")
        .canonicalize()
        .expect("m2 corpus missing; run scripts/test/build-corpus.sh")
}

fn manifest() -> Vec<Sample> {
    let text = std::fs::read_to_string(corpus_root().join("manifest.json"))
        .expect("m2 manifest.json missing; run scripts/test/build-corpus.sh");
    serde_json::from_str(&text).expect("m2 manifest.json is invalid")
}

fn status_name(status: ValidationStatus) -> &'static str {
    match status {
        ValidationStatus::Passed => "Passed",
        ValidationStatus::Failed => "Failed",
        ValidationStatus::Incomplete => "Incomplete",
        ValidationStatus::Unsupported => "Unsupported",
        ValidationStatus::Skipped => "Skipped",
    }
}

#[test]
fn every_sample_matches_its_expected_status() {
    let root = corpus_root();
    let samples = manifest();
    assert!(samples.len() >= 25, "m2 corpus unexpectedly small");
    let mut failures = Vec::new();
    for sample in &samples {
        let bytes = std::fs::read(root.join(&sample.path)).expect("sample unreadable");
        // sha256 provenance is recorded by the generator; no hashing crate
        // is added to the engine (frozen M2 decision 9).
        let problem = match ClassParser::parse(&bytes, &ParseOptions::default()) {
            Err(error) => {
                if sample.expected_status == "ParseRejected" {
                    None
                } else {
                    Some(format!(
                        "expected {}, parse rejected: {error}",
                        sample.expected_status
                    ))
                }
            }
            Ok(parsed) => {
                if sample.expected_status == "ParseRejected" {
                    failures.push(format!("{}: expected parse rejection, parsed", sample.path));
                    continue;
                }
                let report = SemanticValidator::validate_class(
                    &parsed.class_file,
                    &SemanticOptions::default(),
                );
                let actual = status_name(report.status);
                if actual == sample.expected_status {
                    None
                } else {
                    let codes: Vec<String> = report
                        .methods
                        .iter()
                        .flat_map(|m| m.diagnostics.iter())
                        .map(|d| format!("{}@{:?}: {}", d.code, d.code_offset, d.message))
                        .collect();
                    Some(format!(
                        "expected {}, got {actual} (diagnostics {codes:?})",
                        sample.expected_status
                    ))
                }
            }
        };
        if let Some(problem) = problem {
            failures.push(format!("{}: {problem}", sample.path));
        }
    }
    assert!(
        failures.is_empty(),
        "{} m2 corpus failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn ds_categories_are_all_present() {
    let samples = manifest();
    for category in [
        "DS-001", "DS-002", "DS-003", "DS-004", "DS-005", "DS-006", "DS-007", "DS-008", "DS-009",
        "DS-010", "DS-011", "DS-012",
    ] {
        assert!(
            samples.iter().any(|s| s.test_category == category),
            "missing dataset category {category}"
        );
    }
    // DS-012 covers the full invalid family.
    let invalid: Vec<&Sample> = samples
        .iter()
        .filter(|s| s.test_category == "DS-012")
        .collect();
    assert!(invalid.len() >= 10, "DS-012 family too small");
}
