#![no_main]

//! SSA construction fuzz target (JRX-M3-012 FZ-007): phi placement and
//! renaming over arbitrary liftable methods must keep the
//! single-definition invariant and never panic on unreachable or
//! irreducible shapes.

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::dominance::compute_dominance;
use classveil_engine::analysis::limits::AnalysisLimits;
use classveil_engine::analysis::lifting::lift_method;
use classveil_engine::analysis::ssa::to_ssa;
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
        let lifted = lift_method(&input, &cfg, &limits);
        let Some(ir) = lifted.result else { continue };
        let ssa = to_ssa(&ir, &dom.dominators);
        if let Some(function) = &ssa.result {
            assert!(
                function.single_definition_holds(),
                "published SSA violates single definition"
            );
        }
    }
});
