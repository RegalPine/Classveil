//! Golden tests for the M3 analysis pipeline (JRX-M3-012 §16, M3-K).
//!
//! Representative javac corpus samples run through the full pipeline;
//! their CFG, dominance, loop forest, SSA and def-use structures are
//! serialized to JSON and compared against
//! `tests/golden/analysis/*.json`. Baselines are only rewritten with
//! explicit intent: `CLASSVEIL_UPDATE_GOLDEN=1` (TECH-017 §8.4).
//! M1/M2 goldens are untouched.

use std::path::PathBuf;

use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use serde_json::{Value, json};

/// Classes covering loops, switches, exception control flow, recursion
/// and initialization shapes (JRX-M3-012 §16.2).
const REPRESENTATIVE: &[&str] = &[
    "java8/LoopWhile.class",
    "java8/LoopDoWhile.class",
    "java8/LoopFor.class",
    "java8/LoopNested.class",
    "java8/SwitchForms.class",
    "java8/TryCatchBasic.class",
    "java8/TryCatchMulti.class",
    "java8/TryFinallyNested.class",
    "java8/RecursiveFib.class",
    "java8/StaticInitTrap.class",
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

fn golden_value(sample: &str, bytes: &[u8]) -> Value {
    let parsed = ClassParser::parse(bytes, &ParseOptions::default())
        .unwrap_or_else(|e| panic!("{sample}: {e}"));
    let report = MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
    let methods: Vec<Value> = report
        .methods
        .iter()
        .map(|m| {
            json!({
                "method": m.method,
                "status": m.status,
                "stages": m.stages,
                "cfg": m.cfg,
                "dominance": m.dominance,
                "post_status": m.post_status,
                "loops": m.loops,
                "ssa": m.ssa,
                "def_use": m.def_use,
                "dataflow": m.dataflow,
                "types": m.types,
            })
        })
        .collect();
    json!({
        "sample": sample,
        "class": report.class,
        "status": report.status,
        "methods": methods,
    })
}

#[test]
fn analysis_goldens_match() {
    let tests = workspace_tests();
    let corpus = tests.join("corpus/m3");
    let update = std::env::var("CLASSVEIL_UPDATE_GOLDEN").as_deref() == Ok("1");
    let golden_dir = tests.join("golden/analysis");
    std::fs::create_dir_all(&golden_dir).unwrap();

    let mut failures = Vec::new();
    for sample in REPRESENTATIVE {
        let bytes = std::fs::read(corpus.join(sample))
            .unwrap_or_else(|_| panic!("{sample} missing; run scripts/test/build-corpus.sh"));
        let actual = golden_value(sample, &bytes);
        let golden_path = golden_dir.join(golden_name(sample));
        if update {
            std::fs::write(
                &golden_path,
                serde_json::to_string_pretty(&actual).unwrap() + "\n",
            )
            .unwrap();
            continue;
        }
        let expected_text = std::fs::read_to_string(&golden_path)
            .unwrap_or_else(|_| panic!("golden missing for {sample}"));
        let expected: Value = serde_json::from_str(&expected_text)
            .unwrap_or_else(|e| panic!("{}: invalid golden: {e}", golden_path.display()));
        if expected != actual {
            let diff_keys: Vec<String> = match (&expected, &actual) {
                (Value::Object(a), Value::Object(b)) => a
                    .keys()
                    .chain(b.keys())
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .filter(|k| a.get(*k) != b.get(*k))
                    .map(|k| (*k).clone())
                    .collect(),
                _ => vec!["<root>".to_string()],
            };
            failures.push(format!("{sample}: mismatching sections {diff_keys:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} golden failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn golden_serialization_is_stable_across_runs() {
    let corpus = workspace_tests().join("corpus/m3");
    for sample in REPRESENTATIVE {
        let bytes = std::fs::read(corpus.join(sample)).expect("sample");
        let first = serde_json::to_string(&golden_value(sample, &bytes)).unwrap();
        let second = serde_json::to_string(&golden_value(sample, &bytes)).unwrap();
        assert_eq!(first, second, "golden JSON unstable for {sample}");
    }
}
