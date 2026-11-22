//! Dumps a parsed class file as JSON (test/differential tooling only).
//!
//! Usage: dump_class <path-to-class-file>

use std::io::Write;

use classveil_engine::classfile::{ClassParser, ParseOptions};

fn main() {
    let path = std::env::args().nth(1).expect("usage: dump_class <file>");
    let bytes = std::fs::read(&path).expect("cannot read class file");
    match ClassParser::parse(&bytes, &ParseOptions::default()) {
        Ok(parsed) => {
            let json = serde_json::to_string(&parsed).expect("serialization failed");
            std::io::stdout()
                .write_all(json.as_bytes())
                .expect("stdout write failed");
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
