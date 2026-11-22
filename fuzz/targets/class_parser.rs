#![no_main]

//! Full class parser fuzz target (JRX-M1-009 §15.1).

use classveil_engine::classfile::{ClassParser, ParseOptions};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = ClassParser::parse(data, &ParseOptions::default());
});