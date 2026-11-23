//! M3 analysis corpus tests (JRX-M3-012 §6, §21).
//!
//! Every sample in `tests/corpus/m3/manifest.json` is parsed and run
//! through the full `MethodAnalyzer` pipeline; the aggregated class
//! status must match the specification-derived `expected_status`.

use std::path::PathBuf;

use classveil_engine::analysis::AnalysisStatus;
use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::classfile::{ClassParser, ParseOptions};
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
        .join("../../tests/corpus/m3")
        .canonicalize()
        .expect("m3 corpus missing; run scripts/test/build-corpus.sh")
}

fn manifest() -> Vec<Sample> {
    let text = std::fs::read_to_string(corpus_root().join("manifest.json"))
        .expect("m3 manifest.json missing; run scripts/test/build-corpus.sh");
    serde_json::from_str(&text).expect("m3 manifest.json is invalid")
}

fn status_name(status: AnalysisStatus) -> &'static str {
    match status {
        AnalysisStatus::Complete => "Complete",
        AnalysisStatus::Partial => "Partial",
        AnalysisStatus::Unsupported => "Unsupported",
        AnalysisStatus::Unknown => "Unknown",
        AnalysisStatus::Failed => "Failed",
        AnalysisStatus::Skipped => "Skipped",
    }
}

#[test]
fn every_sample_matches_its_expected_status() {
    let root = corpus_root();
    let samples = manifest();
    assert!(samples.len() >= 25, "m3 corpus unexpectedly small");
    let mut failures = Vec::new();
    for sample in &samples {
        let bytes = std::fs::read(root.join(&sample.path)).expect("sample unreadable");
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
                let report =
                    MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
                let actual = status_name(report.status);
                if actual == sample.expected_status {
                    None
                } else {
                    let detail: Vec<String> = report
                        .methods
                        .iter()
                        .filter(|m| m.status != AnalysisStatus::Complete)
                        .map(|m| {
                            let stages: Vec<String> = m
                                .stages
                                .iter()
                                .filter(|s| s.status != AnalysisStatus::Complete)
                                .map(|s| format!("{:?}={:?}", s.stage, s.status))
                                .collect();
                            format!("{}:{} {:?}", m.method, status_name(m.status), stages)
                        })
                        .collect();
                    Some(format!(
                        "expected {}, got {actual}, noncomplete methods {detail:?}",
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
        "{} m3 corpus failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn categories_cover_the_specification_families() {
    let samples = manifest();
    for category in [
        "M3-CFG-BASIC",
        "M3-CFG-BRANCH",
        "M3-LOOP",
        "M3-LOOP-NEST",
        "M3-SWITCH",
        "M3-EXCEPTION",
        "M3-REACH",
        "M3-IRREDUCIBLE",
        "M3-LEGACY",
        "M3-INVALID",
        "M3-TYPE",
        "M3-DATAFLOW",
        "M3-BIG",
        "javac-analysis",
    ] {
        assert!(
            samples.iter().any(|s| s.test_category == category),
            "missing dataset category {category}"
        );
    }
}

#[test]
fn pipeline_is_idempotent_over_the_whole_corpus() {
    // Determinism contract (frozen plan decision 9): two independent
    // runs over identical inputs serialize to identical results.
    let root = corpus_root();
    for sample in manifest() {
        let bytes = std::fs::read(root.join(&sample.path)).expect("sample unreadable");
        let Ok(parsed) = ClassParser::parse(&bytes, &ParseOptions::default()) else {
            continue;
        };
        let first = MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
        let second = MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
        let a = serde_json::to_string(&first).expect("report serializable");
        let b = serde_json::to_string(&second).expect("report serializable");
        assert_eq!(a, b, "analysis not deterministic for {}", sample.path);
    }
}
