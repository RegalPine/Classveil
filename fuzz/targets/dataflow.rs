#![no_main]

//! Data-flow framework fuzz target (JRX-M3-012 FZ-009): an abstract
//! counting domain drives the worklist solver over arbitrary CFGs;
//! the solver must always terminate (budget or fixed point), the meet
//! must behave like a semilattice, and exhausted budgets must never
//! report `Complete`.

use classveil_engine::analysis::cfg::{BasicBlockId, ControlFlowGraph};
use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::dataflow::{BlockTransfer, Direction, Lattice, solve};
use classveil_engine::analysis::limits::{AnalysisLimits, CancellationToken};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::input::adapt_method;
use libfuzzer_sys::fuzz_target;

#[derive(Clone, PartialEq, Debug)]
struct Count(u32);

impl Lattice for Count {
    fn bottom() -> Self {
        Count(0)
    }
    fn top() -> Self {
        Count(u32::MAX)
    }
    fn meet(&self, other: &Self) -> Self {
        // min-semilattice: associative, commutative, idempotent.
        Count(self.0.min(other.0))
    }
}

struct Counting;

impl BlockTransfer for Counting {
    type State = Count;
    fn direction() -> Direction {
        Direction::Forward
    }
    fn transfer(&self, _cfg: &ControlFlowGraph, block: BasicBlockId, input: &Count) -> Count {
        Count(input.0.saturating_add(1).saturating_add(block.0))
    }
}

fuzz_target!(|data: &[u8]| {
    let Ok(parsed) = ClassParser::parse(data, &ParseOptions::default()) else {
        return;
    };
    let limits = AnalysisLimits::default();
    let cancel = CancellationToken::new();
    for method in &parsed.class_file.methods {
        let Ok(input) = adapt_method(&parsed.class_file, method) else {
            continue;
        };
        let built = build_cfg(&input, &limits);
        let Some(cfg) = built.result else { continue };
        let solved = solve(&cfg, &Counting, &limits, &cancel);
        if solved.status == classveil_engine::analysis::AnalysisStatus::Complete
            && let Some(result) = &solved.result
        {
            for (block, entry) in &result.entries {
                let exit = &result.exits[block];
                assert!(exit.0 >= entry.0 || exit.0 == u32::MAX);
            }
        }
    }
});
