//! M3-K debugging probe: run the pipeline over every corpus sample,
//! printing the sample path before analysis so a hang is attributable.
//! Not part of the delivery; used with a manual kill when a sample loops.

use std::path::PathBuf;

use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use serde::Deserialize;

#[derive(Deserialize)]
struct Sample {
    path: String,
    expected_status: String,
}

fn main() {
    let filter = std::env::args().nth(1);
    let root = PathBuf::from("tests/corpus/m3");
    let text = std::fs::read_to_string(root.join("manifest.json")).expect("manifest");
    let samples: Vec<Sample> = serde_json::from_str(&text).expect("manifest json");
    for sample in &samples {
        if let Some(needle) = &filter
            && !sample.path.contains(needle)
        {
            continue;
        }
        eprintln!("probing {} ...", sample.path);
        let bytes = std::fs::read(root.join(&sample.path)).expect("sample");
        let Ok(parsed) = ClassParser::parse(&bytes, &ParseOptions::default()) else {
            eprintln!("  {}: PARSE REJECTED", sample.path);
            continue;
        };
        let report = MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
        for m in &report.methods {
            let stages: Vec<String> = m
                .stages
                .iter()
                .map(|s| format!("{:?}:{:?}", s.stage, s.status))
                .collect();
            eprintln!("  {} {} -> {}", sample.path, m.method, stages.join(" "));
        }
        for d in &report.diagnostics {
            eprintln!(
                "  diag {} {} @{:?}: {}",
                sample.path, d.code, d.code_offset, d.message
            );
        }
        eprintln!(
            "  aggregate {:?} (expected {})",
            report.status, sample.expected_status
        );
    }
}
