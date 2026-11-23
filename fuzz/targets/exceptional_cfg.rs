#![no_main]

//! Exceptional control flow fuzz target (JRX-M3-012 FZ-002): malformed
//! exception tables (overlapping ranges, out-of-bounds handler starts,
//! dangling catch types) must be diagnosed or bounded, never panic or
//! produce an inconsistent graph.

use classveil_engine::analysis::cfg::EdgeKind;
use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::limits::AnalysisLimits;
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::input::adapt_method;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(parsed) = ClassParser::parse(data, &ParseOptions::default()) else {
        return;
    };
    let limits = AnalysisLimits::default();
    for method in &parsed.class_file.methods {
        let Ok(input) = adapt_method(&parsed.class_file, method) else {
            continue;
        };
        let outcome = build_cfg(&input, &limits);
        if let Some(cfg) = &outcome.result {
            for edge in cfg.edges() {
                if let EdgeKind::Exceptional(info) = &edge.kind {
                    // First-match intervals stay well-ordered.
                    assert!(info.guard_start <= info.guard_end);
                    assert!(info.guard_end <= cfg.code_length());
                }
            }
            for handler in cfg.handler_blocks() {
                let _ = cfg.exceptional_predecessors(handler);
            }
        }
    }
});
