#![no_main]

//! Loop analysis fuzz target (JRX-M3-012 FZ-005): back-edge detection,
//! natural loop union and irreducibility marking must stay linear-ish
//! in budget and never panic on irreducible or degenerate shapes.

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::dominance::compute_dominance;
use classveil_engine::analysis::limits::AnalysisLimits;
use classveil_engine::analysis::loop_::{analyze_loops, find_back_edges};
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
        let built = build_cfg(&input, &limits);
        let Some(cfg) = built.result else { continue };
        let Ok(dom) = compute_dominance(&cfg) else { continue };
        let edges = find_back_edges(&cfg, &dom.dominators);
        for (tail, head) in &edges {
            assert!(
                dom.dominators.dominates(*head, *tail),
                "back edge {tail:?}->{head:?} without dominance"
            );
        }
        let forest = analyze_loops(&cfg, &dom.dominators);
        if let Some(loops) = &forest.result {
            for loop_info in &loops.loops {
                assert!(loop_info.blocks.contains(&loop_info.head));
                for parent in loops.enclosing_chain(loop_info.loop_id) {
                    assert_ne!(parent, loop_info.loop_id, "self-nesting");
                }
            }
        }
    }
});
