//! Temporary probe: prints the SSA blocks of one method so a chain premise can
//! be checked against real data. Not part of the delivery.

use std::path::PathBuf;

use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::classfile::{ClassParser, ParseOptions};

fn main() {
    let path = PathBuf::from(std::env::args().nth(1).expect("class path"));
    let want = std::env::args().nth(2).expect("method name");
    let bytes = std::fs::read(&path).expect("class bytes");
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).expect("parse");
    let report = MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
    for method in &report.methods {
        if !format!("{:?}", method.method).contains(&want) {
            continue;
        }
        let Some(ssa) = &method.ssa else {
            println!("{:?}: no ssa", method.method);
            continue;
        };
        println!("=== {:?}", method.method);
        for block in &ssa.blocks {
            println!("block {}", block.id.0);
            for value in &block.operations {
                let Some(prod) = ssa.value(*value) else {
                    println!("  v{}: <missing>", value.0);
                    continue;
                };
                println!(
                    "  v{}: off={} {:?} uses={}",
                    value.0,
                    prod.source.bytecode_offset,
                    prod.operation,
                    method.def_use.as_ref().map_or_else(
                        || "?".to_string(),
                        |du| format!("{:?}", du.use_count(*value))
                    )
                );
            }
            println!(
                "  phis={:?} term={:?}",
                block.phis.iter().map(|p| p.0).collect::<Vec<_>>(),
                block.terminator
            );
        }
    }
}
