#![no_main]

//! Semantic validation fuzz target (JRX-M2-010 FZ-009/010): arbitrary
//! class bytes parsed and validated end-to-end (including descriptor
//! driven evaluation) must never panic or hang.

use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::validation::{SemanticOptions, SemanticValidator};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(parsed) = ClassParser::parse(data, &ParseOptions::default()) {
        let _ = SemanticValidator::validate_class(&parsed.class_file, &SemanticOptions::default());
    }
});