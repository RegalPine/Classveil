#![no_main]

//! Def-use chain fuzz target (JRX-M3-012 FZ-008): bidirectional index
//! construction over fuzzed SSA must stay consistent — every recorded
//! use resolves to exactly one definition site, and dead-value
//! enumeration must agree with use counts.

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::defuse::{build_def_use, operands_of};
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
        let Some(function) = ssa.result else { continue };
        let Ok(info) = build_def_use(&function) else { continue };
        for value in &function.values {
            for (operand, _) in operands_of(&value.operation) {
                assert!(
                    info.def_of(operand).is_some(),
                    "operand {:?} used without definition",
                    operand
                );
            }
        }
        for dead in info.dead_values() {
            assert_eq!(info.use_count(dead), 0, "dead value {} has uses", dead.0);
        }
    }
});
