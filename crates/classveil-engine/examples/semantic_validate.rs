//! Validates a class file semantically and prints the aggregated status
//! (test/differential tooling only).
//!
//! Usage: semantic_validate <path-to-class-file>
//! Prints one of: Passed / Failed / Incomplete / Unsupported / Skipped /
//! ParseRejected. On ParseRejected the parse error goes to stderr.
//!
//! A class-level status alone does not say *which* method was rejected, and a
//! rejected body is what makes the decompiler emit a bodyless prototype, so
//! every method that did not pass also lists its diagnostics.

use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::validation::{
    SemanticOptions, SemanticValidator, ValidationStatus,
};

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: semantic_validate <file>");
    let bytes = std::fs::read(&path).expect("cannot read class file");
    let parsed = match ClassParser::parse(&bytes, &ParseOptions::default()) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("{error}");
            println!("ParseRejected");
            return;
        }
    };
    let report = SemanticValidator::validate_class(&parsed.class_file, &SemanticOptions::default());
    let name = match report.status {
        ValidationStatus::Passed => "Passed",
        ValidationStatus::Failed => "Failed",
        ValidationStatus::Incomplete => "Incomplete",
        ValidationStatus::Unsupported => "Unsupported",
        ValidationStatus::Skipped => "Skipped",
    };
    println!("{name}");
    for method in &report.methods {
        if method.status == ValidationStatus::Passed {
            continue;
        }
        println!("  {} -> {:?}", method.method_name, method.status);
        for diagnostic in &method.diagnostics {
            println!(
                "    {:?} @{:?}: {}",
                diagnostic.code, diagnostic.code_offset, diagnostic.message
            );
        }
    }
}
