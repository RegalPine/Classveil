//! Corpus-wide parse behavior tests (JRX-M1-009 §4, DEL-M1-013).
//!
//! Every sample in `tests/corpus/manifest.json` is parsed with the public
//! facade and checked against its declared expectation:
//! - `ok`: parse succeeds without Error-severity diagnostics
//! - `diagnostics`: parse succeeds but carries findings
//! - `error`: parse fails with a structured error (never a panic)

use std::path::PathBuf;

use classveil_engine::classfile::{ClassParser, ParseOptions};
use serde::Deserialize;

#[derive(Deserialize)]
struct Sample {
    path: String,
    expected: String,
    #[allow(dead_code)]
    sample_id: String,
    #[allow(dead_code)]
    sha256: String,
}

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .canonicalize()
        .expect("corpus directory missing; run scripts/test/build-corpus.sh")
}

fn manifest() -> Vec<Sample> {
    let text = std::fs::read_to_string(corpus_root().join("manifest.json"))
        .expect("manifest.json missing; run scripts/test/build-corpus.sh");
    serde_json::from_str(&text).expect("manifest.json is invalid")
}

#[test]
fn every_sample_matches_its_expectation() {
    let root = corpus_root();
    let samples = manifest();
    assert!(samples.len() >= 100, "corpus unexpectedly small");
    let mut failures = Vec::new();
    for sample in &samples {
        let bytes = std::fs::read(root.join(&sample.path)).expect("sample unreadable");
        let outcome = ClassParser::parse(&bytes, &ParseOptions::default());
        let problem = match (sample.expected.as_str(), outcome) {
            ("ok", Ok(parsed)) => {
                let errors: Vec<&str> = parsed
                    .diagnostics
                    .iter()
                    .filter(|d| d.is_error())
                    .map(|d| d.code.as_str())
                    .collect();
                if errors.is_empty() {
                    None
                } else {
                    Some(format!("expected clean parse, got errors {errors:?}"))
                }
            }
            ("diagnostics", Ok(parsed)) => {
                if parsed.diagnostics.is_empty() {
                    Some("expected findings, got none".to_string())
                } else {
                    None
                }
            }
            ("error", Err(_)) => None,
            ("ok", Err(error)) => Some(format!("expected ok, got {error}")),
            ("diagnostics", Err(error)) => Some(format!("expected diagnostics, got {error}")),
            ("error", Ok(parsed)) => Some(format!(
                "expected rejection, parsed with {} diagnostics",
                parsed.diagnostics.len()
            )),
            (other, _) => Some(format!("unknown expectation {other}")),
        };
        if let Some(problem) = problem {
            failures.push(format!("{}: {problem}", sample.path));
        }
    }
    assert!(
        failures.is_empty(),
        "{} corpus failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn javac_samples_cover_expected_structures() {
    let root = corpus_root();
    let samples = manifest();
    let javac: Vec<&Sample> = samples.iter().filter(|s| s.origin_is_javac()).collect();
    assert!(javac.len() >= 20, "javac coverage too small");

    // WideLocals must contain wide-prefixed instructions.
    let wide = std::fs::read(root.join("java8/WideLocals.class")).unwrap();
    let parsed = ClassParser::parse(&wide, &ParseOptions::default()).unwrap();
    let mut wide_count = 0;
    for method in &parsed.class_file.methods {
        for attribute in &method.attributes {
            if let classveil_engine::classfile::AttributeKind::Known(
                classveil_engine::classfile::KnownAttribute::Code(code),
            ) = &attribute.kind
                && let Some(decoded) = &code.bytecode
            {
                wide_count += decoded
                    .instructions
                    .iter()
                    .filter(|i| i.opcode == 0xC4)
                    .count();
            }
        }
    }
    assert!(wide_count > 0, "WideLocals produced no wide instructions");

    // Lambdas must carry invokedynamic + BootstrapMethods.
    let lambdas = std::fs::read(root.join("java8/Lambdas.class")).unwrap();
    let parsed = ClassParser::parse(&lambdas, &ParseOptions::default()).unwrap();
    let has_bootstrap = parsed.class_file.attributes.iter().any(|a| {
        matches!(
            a.kind,
            classveil_engine::classfile::AttributeKind::Known(
                classveil_engine::classfile::KnownAttribute::BootstrapMethods(_)
            )
        )
    });
    assert!(has_bootstrap, "Lambdas missing BootstrapMethods");

    // Switches must contain both switch forms.
    let switches = std::fs::read(root.join("java8/Switches.class")).unwrap();
    let parsed = ClassParser::parse(&switches, &ParseOptions::default()).unwrap();
    let mut table = false;
    let mut lookup = false;
    for method in &parsed.class_file.methods {
        for attribute in &method.attributes {
            if let classveil_engine::classfile::AttributeKind::Known(
                classveil_engine::classfile::KnownAttribute::Code(code),
            ) = &attribute.kind
                && let Some(decoded) = &code.bytecode
            {
                for instruction in &decoded.instructions {
                    table |= instruction.opcode == 0xAA;
                    lookup |= instruction.opcode == 0xAB;
                }
            }
        }
    }
    assert!(table && lookup, "Switches missing tableswitch/lookupswitch");
}

impl Sample {
    fn origin_is_javac(&self) -> bool {
        self.path.starts_with("java8/")
    }
}
