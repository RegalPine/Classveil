#![no_main]

//! CFG builder fuzz target (JRX-M3-012 FZ-001): arbitrary class bytes
//! must never make leader discovery, block partition or edge building
//! panic, hang or publish an inconsistent graph as `Complete`.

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
            // A published graph must answer its own structural queries.
            let _ = cfg.reachable_blocks();
            let _ = cfg.reverse_post_order();
            for block in cfg.blocks() {
                let _ = cfg.all_successors(block.id);
                let _ = cfg.all_predecessors(block.id);
            }
        }
    }
});
