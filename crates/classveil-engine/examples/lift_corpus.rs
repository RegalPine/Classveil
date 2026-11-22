//! R-002 checkpoint: lift every M2 corpus class and report the status
//! distribution before SSA work proceeds (JRX-PLAN-001 §6.5).
//!
//! Usage: `cargo run -p classveil-engine --example lift_corpus`.

use std::path::Path;

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::lift_method;
use classveil_engine::analysis::{AnalysisLimits, AnalysisStatus};
use classveil_engine::classfile::parser::{ClassParser, ParseOptions};
use classveil_engine::semantic::input::adapt_method;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus")
        .join("m2");
    let limits = AnalysisLimits::default();
    let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
    let mut methods = 0usize;
    let mut walked = 0usize;
    walk(&root, &mut walked, &limits, &mut counts, &mut methods);
    println!("classes walked: {walked}, methods lifted: {methods}");
    for (status, count) in &counts {
        println!("{status}: {count}");
    }
}

fn walk(
    dir: &Path,
    walked: &mut usize,
    limits: &AnalysisLimits,
    counts: &mut std::collections::BTreeMap<&'static str, usize>,
    methods: &mut usize,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, walked, limits, counts, methods);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("class") {
            continue;
        }
        *walked += 1;
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(parsed) = ClassParser::parse(&bytes, &ParseOptions::default()) else {
            *counts.entry("ParseRejected").or_default() += 1;
            continue;
        };
        let class = parsed.class_file;
        for method in &class.methods {
            let Ok(input) = adapt_method(&class, method) else {
                *counts.entry("NoCode").or_default() += 1;
                continue;
            };
            *methods += 1;
            let cfg_outcome = build_cfg(&input, limits);
            let label: &'static str = match cfg_outcome.status {
                AnalysisStatus::Complete => {
                    let Some(cfg) = cfg_outcome.result else {
                        *counts.entry("CfgMissing").or_default() += 1;
                        continue;
                    };
                    match lift_method(&input, &cfg, limits).status {
                        AnalysisStatus::Complete => "Lifted",
                        AnalysisStatus::Partial => "LiftedPartial",
                        AnalysisStatus::Unsupported => "LiftUnsupported",
                        AnalysisStatus::Failed => "LiftFailed",
                        _ => "LiftOther",
                    }
                }
                AnalysisStatus::Unsupported => "CfgUnsupported",
                AnalysisStatus::Partial => "CfgPartial",
                AnalysisStatus::Failed => "CfgFailed",
                _ => "CfgOther",
            };
            *counts.entry(label).or_default() += 1;
        }
    }
}
