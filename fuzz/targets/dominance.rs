#![no_main]

//! Dominance fuzz target (JRX-M3-012 FZ-003/FZ-004): dominance and
//! post-dominance over arbitrary (possibly irreducible, unreachable-
//! riddled) CFGs must terminate within budgets and pass the tree
//! verifier whenever published.

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::dominance::{
    compute_dominance, compute_post_dominance, verify_dominator_tree,
};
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
        let built = build_cfg(&input, &limits);
        let Some(cfg) = built.result else { continue };
        if let Ok(info) = compute_dominance(&cfg) {
            if verify_dominator_tree(&cfg, &info.dominators).is_err() {
                panic!("verifier rejected a published dominator tree");
            }
            for &id in info.dominators.rpo() {
                let _ = info.dominators.idom(id);
                let _ = info.dominators.dominated_by(id);
            }
        }
        let _ = compute_post_dominance(&cfg);
    }
});
