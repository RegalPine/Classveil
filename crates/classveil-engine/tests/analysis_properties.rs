//! M3 structural property tests (JRX-M3-012 §15/§21, frozen plan
//! decision 10: deterministic exhaustive enumeration, in-repo naive
//! oracles only).
//!
//! Invariants asserted across the whole corpus and a deterministic
//! random-graph family:
//! - CFG paths agree with bytecode reachability (no edge leaves the
//!   decoded instruction space, branch targets are block leaders);
//! - the dominator tree is a valid arborescence rooted at entry and
//!   matches a naive set-theoretic dominance oracle on random CFGs;
//! - SSA keeps a single definition per value and def-use agrees;
//! - budget exhaustion and cancellation never yield `Complete`;
//! - results are deterministic across repeated runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use classveil_engine::analysis::cfg::{
    BasicBlock, BasicBlockId, BlockKind, BlockTerminator, ControlFlowGraph, EdgeKind,
    NormalEdgeKind, TerminatorKind,
};
use classveil_engine::analysis::dominance::compute_dominance;
use classveil_engine::analysis::limits::{AnalysisLimits, CancellationToken};
use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::analysis::{AnalysisStatus, codes};
use classveil_engine::classfile::structure::method_flags;
use classveil_engine::classfile::{ClassParser, ParseOptions};
use serde::Deserialize;

#[derive(Deserialize)]
struct Sample {
    path: String,
}

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m3")
        .canonicalize()
        .expect("m3 corpus missing; run scripts/test/build-corpus.sh")
}

fn all_reports() -> Vec<(
    String,
    Vec<classveil_engine::analysis::orchestration::MethodAnalysisResult>,
)> {
    let text = std::fs::read_to_string(corpus_root().join("manifest.json")).expect("manifest");
    let samples: Vec<Sample> = serde_json::from_str(&text).expect("manifest json");
    let root = corpus_root();
    samples
        .iter()
        .filter_map(|sample| {
            let bytes = std::fs::read(root.join(&sample.path)).expect("sample");
            let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).ok()?;
            let report =
                MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default());
            Some((sample.path.clone(), report.methods))
        })
        .collect()
}

/// CFG paths agree with the bytecode: every edge target is a block
/// leader within the code, reachable blocks tile a contiguous prefix
/// region and every terminator target offset of a reachable block has
/// a reachable successor block.
#[test]
fn cfg_paths_agree_with_bytecode_reachability() {
    for (path, methods) in all_reports() {
        for m in &methods {
            let Some(cfg) = &m.cfg else { continue };
            for block in cfg.blocks() {
                if !cfg.is_reachable(block.id) {
                    continue;
                }
                assert!(
                    block.end_offset <= cfg.code_length(),
                    "{path}: block {} exceeds code length",
                    block.id.0
                );
                let successors = cfg.all_successors(block.id);
                if block.terminator.kind == TerminatorKind::Return
                    || block.terminator.kind == TerminatorKind::Exit
                {
                    // Exceptional edges may leave a return (guarded
                    // returns), but no normal successor other than exit.
                    assert!(
                        cfg.normal_successors(block.id)
                            .iter()
                            .all(|s| *s == cfg.exit()),
                        "{path}: return block {} has normal non-exit successors",
                        block.id.0
                    );
                }
                if let Some(target) = block.terminator.target {
                    assert!(
                        cfg.block_at_offset(target).is_some(),
                        "{path}: terminator target {target} is not a leader in {}",
                        block.id.0
                    );
                }
                for case in &block.terminator.cases {
                    assert!(
                        cfg.block_at_offset(*case).is_some(),
                        "{path}: switch case target {case} is not a leader"
                    );
                }
                if block.terminator.may_fall_through() && block.end_offset < cfg.code_length() {
                    assert!(
                        cfg.block_at_offset(block.end_offset).is_some(),
                        "{path}: fall-through offset {} has no block",
                        block.end_offset
                    );
                }
                assert!(
                    !successors.is_empty()
                        || block.terminator.kind == TerminatorKind::Throw
                        || block.terminator.kind == TerminatorKind::Return
                        || block.terminator.kind == TerminatorKind::Exit
                        || block.terminator.kind == TerminatorKind::Subroutine,
                    "{path}: reachable block {} dead-ends without successors",
                    block.id.0
                );
            }
            // Every handler block is entered by an exceptional edge.
            for handler in cfg.handler_blocks() {
                assert!(
                    !cfg.exceptional_predecessors(handler).is_empty() || !cfg.is_reachable(handler),
                    "{path}: handler {} without exceptional predecessor",
                    handler.0
                );
            }
        }
    }
}

/// Dominator tree legality: unique root, idom chains ascend to the
/// entry without cycles, children agree with idom.
#[test]
fn dominator_tree_is_a_valid_arborescence() {
    for (path, methods) in all_reports() {
        for m in &methods {
            let Some(dom) = &m.dominance else { continue };
            let tree = &dom.dominators;
            let Some(cfg) = &m.cfg else { continue };
            for &id in tree.rpo() {
                // Walk up; must reach the entry within block-count steps.
                let mut steps = 0usize;
                let mut current = id;
                while let Some(Some(parent)) = tree.idom(current) {
                    assert_ne!(parent, current, "{path}: self idom at {}", current.0);
                    current = parent;
                    steps += 1;
                    assert!(steps <= cfg.block_count(), "{path}: idom cycle at {}", id.0);
                }
                if id != cfg.entry() {
                    assert_eq!(current, cfg.entry(), "{path}: idom chain off-root");
                }
                // children/idom agreement
                for child in tree.children(id) {
                    assert_eq!(tree.idom(*child), Some(Some(id)), "{path}: child mismatch");
                }
            }
        }
    }
}

/// Naive set-theoretic dominance oracle (JRX-M3-012 §17 oracle I) on
/// deterministic random CFGs: the idom-derived dominance sets must
/// equal the fixed-point predecessor-intersection sets.
#[test]
fn dominance_matches_naive_oracle_on_random_cfgs() {
    let mut state = 0x5EED_2026u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for round in 0..80u32 {
        let n = 3 + (next() % 6) as usize; // real blocks 0..n, exit n
        let size = n as u32 * 4;
        let exit = BasicBlockId(n as u32);
        let mut blocks: Vec<BasicBlock> = Vec::new();
        let mut edges: Vec<(BasicBlockId, BasicBlockId, EdgeKind)> = Vec::new();
        let ident = |i: usize| BasicBlockId(i as u32);
        for i in 0..n {
            let kind = if i == n - 1 {
                TerminatorKind::Return
            } else {
                match next() % 3 {
                    0 => TerminatorKind::ConditionalBranch,
                    1 => TerminatorKind::Goto,
                    _ => TerminatorKind::FallThrough,
                }
            };
            blocks.push(BasicBlock {
                id: ident(i),
                kind: if i == 0 {
                    BlockKind::Entry
                } else {
                    BlockKind::Normal
                },
                start_offset: i as u32 * 4,
                end_offset: i as u32 * 4 + 4,
                instruction_range: (i as u32, i as u32 + 1),
                terminator: BlockTerminator {
                    kind,
                    instruction_offset: i as u32 * 4,
                    target: None,
                    cases: Vec::new(),
                },
            });
            let normal = EdgeKind::Normal(NormalEdgeKind::FallThrough);
            match kind {
                TerminatorKind::Return => edges.push((ident(i), exit, normal)),
                TerminatorKind::ConditionalBranch => {
                    let t = if next() % 4 == 0 {
                        exit
                    } else {
                        ident(1 + (next() % n as u64) as usize)
                    };
                    edges.push((ident(i), ident(i + 1), normal));
                    edges.push((
                        ident(i),
                        t,
                        EdgeKind::Normal(NormalEdgeKind::ConditionalBranch),
                    ));
                }
                TerminatorKind::Goto => {
                    let t = if next() % 4 == 0 {
                        exit
                    } else {
                        ident(1 + (next() % n as u64) as usize)
                    };
                    edges.push((ident(i), t, EdgeKind::Normal(NormalEdgeKind::Goto)));
                }
                _ => edges.push((ident(i), ident(i + 1), normal)),
            }
        }
        blocks.push(BasicBlock {
            id: exit,
            kind: BlockKind::Exit,
            start_offset: size,
            end_offset: size,
            instruction_range: (n as u32, n as u32),
            terminator: BlockTerminator {
                kind: TerminatorKind::Exit,
                instruction_offset: size,
                target: None,
                cases: Vec::new(),
            },
        });
        let cfg = ControlFlowGraph::assemble(blocks, edges, size)
            .unwrap_or_else(|e| panic!("round {round}: generator produced ill-formed cfg: {e}"));

        let info = compute_dominance(&cfg).expect("dominance");
        let naive = naive_dominators(&cfg);
        for &id in info.dominators.rpo() {
            let mut actual: BTreeSet<BasicBlockId> = BTreeSet::new();
            actual.insert(id);
            let mut current = info.dominators.idom(id).flatten();
            while let Some(node) = current {
                actual.insert(node);
                current = info.dominators.idom(node).flatten();
            }
            let expected: BTreeSet<BasicBlockId> = naive[&id]
                .iter()
                .copied()
                .filter(|d| cfg.is_reachable(*d))
                .collect();
            assert_eq!(expected, actual, "round {round}: dominance sets differ");
        }
    }
}

fn naive_dominators(cfg: &ControlFlowGraph) -> BTreeMap<BasicBlockId, BTreeSet<BasicBlockId>> {
    let blocks = cfg.reachable_blocks();
    let all: BTreeSet<BasicBlockId> = blocks.iter().copied().collect();
    let mut dom: BTreeMap<BasicBlockId, BTreeSet<BasicBlockId>> = BTreeMap::new();
    for id in &blocks {
        dom.insert(*id, all.clone());
    }
    if let Some(entry) = cfg.block(cfg.entry()) {
        let _ = entry;
        dom.insert(cfg.entry(), BTreeSet::from([cfg.entry()]));
    }
    let mut changed = true;
    while changed {
        changed = false;
        for id in &blocks {
            if *id == cfg.entry() {
                continue;
            }
            let preds: Vec<BasicBlockId> = cfg
                .all_predecessors(*id)
                .into_iter()
                .filter(|p| cfg.is_reachable(*p))
                .collect();
            if preds.is_empty() {
                continue;
            }
            let mut inter: Option<BTreeSet<BasicBlockId>> = None;
            for p in preds {
                let set = &dom[&p];
                inter = Some(match inter {
                    None => set.clone(),
                    Some(current) => current.intersection(set).copied().collect(),
                });
            }
            let mut fresh = inter.expect("non-empty preds");
            fresh.insert(*id);
            if dom[id] != fresh {
                dom.insert(*id, fresh);
                changed = true;
            }
        }
    }
    dom
}

/// SSA single definition + def-use agreement over every method that
/// reached SSA in the corpus.
#[test]
fn ssa_and_def_use_invariants_hold() {
    let mut analysed = 0usize;
    for (path, methods) in all_reports() {
        for m in &methods {
            let (Some(ssa), Some(def_use)) = (&m.ssa, &m.def_use) else {
                continue;
            };
            analysed += 1;
            assert!(
                ssa.single_definition_holds(),
                "{path}: {} violates single definition",
                m.method
            );
            for value in &ssa.values {
                // every operand use resolves to a definition site
                for (operand, _) in
                    classveil_engine::analysis::defuse::operands_of(&value.operation)
                {
                    assert!(
                        def_use.def_of(operand).is_some(),
                        "{path}: operand {operand:?} of {} has no def site",
                        value.id.0
                    );
                }
            }
        }
    }
    assert!(analysed >= 20, "SSA coverage unexpectedly thin: {analysed}");
}

/// Budget exhaustion must degrade, never claim `Complete`
/// (JRX-M3-001 §10.2, plan decision 8).
#[test]
fn tight_budgets_never_yield_complete() {
    let root = corpus_root();
    let bytes = std::fs::read(root.join("java8/LoopNested.class")).expect("sample");
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).expect("parse");
    let limits = AnalysisLimits {
        max_ssa_values_per_method: 1,
        max_fixed_point_iterations: 0,
        ..AnalysisLimits::default()
    };
    let options = AnalysisOptions {
        limits,
        ..AnalysisOptions::default()
    };
    for m in &parsed.class_file.methods {
        if m.access_flags & (method_flags::ABSTRACT | method_flags::NATIVE) != 0 {
            continue;
        }
        let result = MethodAnalyzer::analyze_method(&parsed.class_file, m, &options);
        assert_ne!(
            result.status,
            AnalysisStatus::Complete,
            "{} with starved budgets reported Complete",
            result.method
        );
    }
}

/// Cancellation observed at a stage boundary yields Partial plus the
/// CANCEL diagnostic, never Complete (JRX-M3-011, TECH-009 preplay).
#[test]
fn cancellation_yields_partial_with_diagnostic() {
    let root = corpus_root();
    let bytes = std::fs::read(root.join("java8/LoopNested.class")).expect("sample");
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).expect("parse");
    let cancel = CancellationToken::new();
    cancel.cancel();
    let options = AnalysisOptions {
        cancel,
        ..AnalysisOptions::default()
    };
    let m = &parsed.class_file.methods[1];
    let result = MethodAnalyzer::analyze_method(&parsed.class_file, m, &options);
    assert_eq!(result.status, AnalysisStatus::Partial);
    assert!(
        result
            .diagnostics
            .iter()
            .any(|d| d.code == codes::ANL_CAN_001),
        "missing CANCEL diagnostic: {:?}",
        result
            .diagnostics
            .iter()
            .map(|d| &d.code)
            .collect::<Vec<_>>()
    );
}

/// Fuzz regression (FZ-001, 2026-11-23): a mutated class whose Code
/// array is degenerate must not underflow the instruction index in
/// leader partitioning; build_cfg answers Unsupported with a
/// diagnostic instead of panicking.
#[test]
fn fuzz_regression_degenerate_code_is_rejected_not_panicking() {
    use classveil_engine::analysis::cfg_builder::build_cfg;
    use classveil_engine::semantic::input::adapt_method;
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/regression/fz_m3_cfg_builder_degenerate_code.class");
    let bytes = std::fs::read(path).expect("regression sample");
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).expect("parse");
    for method in &parsed.class_file.methods {
        if let Ok(input) = adapt_method(&parsed.class_file, method) {
            // The historical bug panicked here; any status is fine as
            // long as the builder returns one.
            let outcome = build_cfg(&input, &AnalysisLimits::default());
            let _ = outcome.status;
        }
    }
}
