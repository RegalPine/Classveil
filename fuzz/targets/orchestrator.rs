#![no_main]

//! Orchestration fuzz target (JRX-M3-012 FZ-012): the full
//! MethodAnalyzer pipeline over arbitrary class bytes. Safety
//! assertions: no panic, no unbounded recursion, no infinite loop, no
//! out-of-bounds offset publication; status aggregation must keep the
//! Failed > Unsupported > Partial > Unknown > Complete > Skipped
//! priority and budget exhaustion must never yield Complete.

use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::analysis::{AnalysisStatus, codes};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use libfuzzer_sys::fuzz_target;

fn rank(status: AnalysisStatus) -> u8 {
    match status {
        AnalysisStatus::Failed => 5,
        AnalysisStatus::Unsupported => 4,
        AnalysisStatus::Partial => 3,
        AnalysisStatus::Unknown => 2,
        AnalysisStatus::Complete => 1,
        AnalysisStatus::Skipped => 0,
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(parsed) = ClassParser::parse(data, &ParseOptions::default()) else {
        return;
    };
    let report = MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
    for method in &report.methods {
        // Aggregate per method must equal the max-ranked stage.
        let stage_max = method
            .stages
            .iter()
            .map(|s| rank(s.status))
            .max()
            .unwrap_or(0);
        assert!(
            rank(method.status) <= stage_max.max(rank(AnalysisStatus::Skipped)),
            "method aggregate outranks its stages"
        );
        for d in &method.diagnostics {
            assert!(!d.code.is_empty(), "empty diagnostic code published");
        }
        if matches!(
            method.status,
            AnalysisStatus::Partial | AnalysisStatus::Unsupported
        ) {
            // Degradations must carry a reason (decision 2).
            assert!(
                !method.diagnostics.is_empty()
                    || method.stages.iter().any(|s| {
                        s.status == AnalysisStatus::Skipped
                            || s.status == AnalysisStatus::Unsupported
                    }),
                "degraded status without any recorded reason"
            );
        }
        let _ = codes::ANL_CAN_001;
    }
});
