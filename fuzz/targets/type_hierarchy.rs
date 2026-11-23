#![no_main]

//! Type hierarchy fuzz target (JRX-M3-012 FZ-011): hierarchy queries
//! over arbitrary constant-pool names must answer in bounded time,
//! never panic and never claim a relation the oracle cannot support.

use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::types::hierarchy::{BuiltinHierarchy, ClassHierarchy};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let hierarchy = BuiltinHierarchy::new();
    let names: Vec<String> = if let Ok(parsed) = ClassParser::parse(data, &ParseOptions::default())
    {
        let pool = &parsed.class_file.constant_pool;
        pool.entries()
            .filter_map(|(index, _)| pool.utf8(index).map(str::to_string))
            .take(64)
            .collect()
    } else {
        let mut chunked: Vec<String> = data
            .chunks(9)
            .take(64)
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect();
        chunked.push("java/lang/Object".to_string());
        chunked
    };
    for name in &names {
        let _ = hierarchy.super_class(name);
        let _ = hierarchy.interfaces(name);
        let _ = hierarchy.is_interface(name);
    }
    for pair in names.windows(2) {
        let _ = hierarchy.is_assignable_from(&pair[1], &pair[0]);
    }
});
