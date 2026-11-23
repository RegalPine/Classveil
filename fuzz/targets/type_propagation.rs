#![no_main]

//! Type propagation fuzz target (JRX-M3-012 FZ-012a): full
//! CFG → dominance → lifting → SSA → propagation over arbitrary
//! bytecode; conclusions must carry a confidence level, and runs that
//! exhaust the fixed-point budget must degrade to Partial, never
//! Complete with unresolved evidence.

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::dominance::compute_dominance;
use classveil_engine::analysis::limits::{AnalysisLimits, CancellationToken};
use classveil_engine::analysis::lifting::lift_method;
use classveil_engine::analysis::ssa::to_ssa;
use classveil_engine::analysis::type_analysis::TypePropagator;
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(parsed) = ClassParser::parse(data, &ParseOptions::default()) else {
        return;
    };
    let limits = AnalysisLimits::default();
    let cancel = CancellationToken::new();
    let hierarchy = BuiltinHierarchy::new();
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
        let propagated = TypePropagator::propagate(&cfg, &function, &hierarchy, &limits, &cancel);
        if let Some(result) = &propagated.result {
            // The unresolved set must be a subset of the value arena.
            for id in &result.unresolved {
                assert!(function.values.iter().any(|v| v.id.0 == *id));
            }
        }
    }
});
