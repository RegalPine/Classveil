//! Golden tests for class parsing (JRX-TECH-017 §8, DEL-M1-015).
//!
//! Every non-rejected corpus sample is parsed and serialized to JSON; the
//! result is compared structurally against `tests/golden/classfile/*.json`.
//!
//! Baseline updates require explicit intent: run with
//! `CLASSVEIL_UPDATE_GOLDEN=1` and record the reason in the commit message
//! (TECH-017 §8.4 forbids silent baseline overwrites).

use std::path::PathBuf;

use classveil_engine::classfile::{ClassParser, ParseOptions};
use serde::Deserialize;

#[derive(Deserialize)]
struct Sample {
    path: String,
    expected: String,
}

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
fn corpus_goldens_match() {
    let tests = workspace_tests();
    let manifest_text =
        std::fs::read_to_string(tests.join("corpus/manifest.json")).expect("manifest missing");
    let samples: Vec<Sample> = serde_json::from_str(&manifest_text).expect("manifest invalid");
    let update = std::env::var("CLASSVEIL_UPDATE_GOLDEN").as_deref() == Ok("1");
    let golden_dir = tests.join("golden/classfile");
    std::fs::create_dir_all(&golden_dir).unwrap();

    let mut checked = 0;
    let mut failures = Vec::new();
    for sample in &samples {
        if sample.expected == "error" {
            continue; // rejected inputs have no stable model to golden
        }
        let bytes = std::fs::read(tests.join("corpus").join(&sample.path)).unwrap();
        let parsed = ClassParser::parse(&bytes, &ParseOptions::default())
            .unwrap_or_else(|e| panic!("{}: {e}", sample.path));
        let actual = serde_json::to_value(&parsed).expect("model serialization failed");
        let golden_path = golden_dir.join(golden_name(&sample.path));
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
            panic!(
                "golden missing for {}; create with CLASSVEIL_UPDATE_GOLDEN=1",
                sample.path
            )
        });
        let expected: serde_json::Value =
            serde_json::from_str(&expected_text).expect("golden JSON invalid");
        if actual != expected {
            failures.push(sample.path.clone());
        }
        checked += 1;
    }
    assert!(checked >= 40, "too few golden comparisons: {checked}");
    assert!(
        failures.is_empty(),
        "golden mismatches (review diff, then update with CLASSVEIL_UPDATE_GOLDEN=1 if intentional):\n{}",
        failures.join("\n")
    );
}
