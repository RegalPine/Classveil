#![no_main]

//! Descriptor grammar fuzz target: field and method descriptors.

use classveil_engine::classfile::descriptor::{parse_field_descriptor, parse_method_descriptor};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = parse_field_descriptor(text);
        let _ = parse_method_descriptor(text);
    }
});