#![no_main]

//! IR lifter fuzz target (JRX-M3-012 FZ-006): stack simulation over
//! arbitrary bytecode must degrade to Unsupported/Partial with
//! diagnostics — never panic, never forge semantics, never leave a
//! value without a source mapping.

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::ir::IrValue;
use classveil_engine::analysis::limits::AnalysisLimits;
use classveil_engine::analysis::lifting::lift_method;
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
        let lifted = lift_method(&input, &cfg, &limits);
        if let Some(ir) = &lifted.result {
            for value in &ir.values {
                let IrValue { id, source, .. } = value;
                // Traceability invariant (JRX-M3-006 §19): every value
                // maps back to a bytecode offset inside the code.
                assert!(
                    source.bytecode_offset <= cfg.code_length(),
                    "value {:?} maps outside code",
                    id
                );
            }
        }
    }
});
