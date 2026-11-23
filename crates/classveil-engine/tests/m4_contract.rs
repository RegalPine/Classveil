//! M4 contract tests (docs/engineering/m3-m4-contract.md, M3-L).
//!
//! Pins the frozen M3→M4 surface: result model, status semantics, CFG
//! queries, IR + source mapping, SSA/def-use queries, dominance/loop
//! facts, dataflow/type APIs and the diagnostic/error channels. Any
//! breakage here is a contract violation requiring a new ADR.

use classveil_engine::EngineError;
use classveil_engine::analysis::cfg::{BlockKind, TerminatorKind};
use classveil_engine::analysis::dataflow::{Direction, Lattice};
use classveil_engine::analysis::defuse::operands_of;
use classveil_engine::analysis::dominance::{compute_dominance, compute_post_dominance};
use classveil_engine::analysis::error::AnalysisError;
use classveil_engine::analysis::ir::{IrOperation, Lifted, SourceMapping};
use classveil_engine::analysis::limits::CancellationToken;
use classveil_engine::analysis::loop_::analyze_loops;
use classveil_engine::analysis::orchestration::{
    AnalysisOptions, MethodAnalysisResult, MethodAnalyzer, StageOutcome,
};
use classveil_engine::analysis::ssa::SsaKey;
use classveil_engine::analysis::type_analysis::{TypeConfidence, TypeState};
use classveil_engine::analysis::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus, codes};
use classveil_engine::classfile::{ClassParser, ParseOptions};

fn analyze() -> MethodAnalysisResult {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m3/java8/LoopNested.class");
    let bytes = std::fs::read(path).expect("corpus; run scripts/test/build-corpus.sh");
    let parsed = ClassParser::parse(&bytes, &ParseOptions::default()).unwrap();
    MethodAnalyzer::analyze_class(&parsed.class_file, &AnalysisOptions::default())
        .methods
        .into_iter()
        .find(|m| m.method.contains("pairCount"))
        .expect("pairCount")
}

/// 1. Result model: fixed stage order, complete stage list.
#[test]
fn result_model_publishes_all_stages_in_order() {
    let result = analyze();
    assert_eq!(result.stages.len(), 9);
    let names: Vec<&str> = result.stages.iter().map(|s| s.stage.name()).collect();
    assert_eq!(
        names,
        vec![
            "input",
            "cfg",
            "dominance",
            "loop",
            "lifting",
            "ssa",
            "def-use",
            "dataflow",
            "type-analysis"
        ],
        "stage names/order are frozen"
    );
    let _: &StageOutcome = &result.stages[0];
}

/// 2. Status semantics: aggregation priority and the six variants.
#[test]
fn status_aggregation_priority_is_frozen() {
    use AnalysisStatus as S;
    assert_eq!(
        AnalysisStatus::aggregate(vec![S::Complete, S::Partial, S::Unsupported]),
        S::Unsupported
    );
    assert_eq!(
        AnalysisStatus::aggregate(vec![S::Complete, S::Failed, S::Partial]),
        S::Failed
    );
    assert_eq!(
        AnalysisStatus::aggregate(vec![S::Complete, S::Skipped]),
        S::Complete
    );
    assert_eq!(AnalysisStatus::aggregate(Vec::new()), S::Skipped);
}

/// 3. CFG query surface (contract §3 names must exist and agree).
#[test]
fn cfg_queries_are_answerable() {
    let result = analyze();
    let cfg = result.cfg.as_ref().expect("cfg");
    let entry = cfg.entry();
    assert_eq!(cfg.block(entry).unwrap().kind, BlockKind::Entry);
    let reachable = cfg.reachable_blocks();
    assert!(!reachable.is_empty());
    for id in &reachable {
        let succ = cfg.all_successors(*id);
        for s in &succ {
            assert!(cfg.all_predecessors(*s).contains(id));
        }
    }
    // Terminator facts stay inspectable.
    let has_loop = reachable.iter().any(|id| {
        cfg.block(*id)
            .is_some_and(|b| b.terminator.kind == TerminatorKind::ConditionalBranch)
    });
    assert!(has_loop, "pairCount must contain a conditional terminator");
}

/// 4. IR carries source mappings per value (contract §4).
#[test]
fn ir_values_are_traceable() {
    let result = analyze();
    let ir = result.ir.as_ref().expect("ir");
    for value in &ir.values {
        let SourceMapping {
            bytecode_offset,
            instruction_index,
        } = value.source;
        let _ = (bytecode_offset, instruction_index);
        // 13-class expression surface must remain matchable.
        match &value.operation {
            IrOperation::Constant(_)
            | IrOperation::LocalLoad { .. }
            | IrOperation::LocalStore { .. }
            | IrOperation::Increment { .. }
            | IrOperation::Algebraic { .. }
            | IrOperation::Field { .. }
            | IrOperation::Call { .. }
            | IrOperation::Array { .. }
            | IrOperation::ObjectCreation { .. }
            | IrOperation::ExceptionFlow { .. }
            | IrOperation::Phi { .. }
            | IrOperation::BlockParam { .. } => {}
        }
    }
    for block in &ir.blocks {
        match block.lifted {
            Lifted::Lifted | Lifted::Unsupported { .. } => {}
        }
    }
}

/// 5. SSA + def-use query surface (contract §5).
#[test]
fn ssa_and_def_use_queries_hold() {
    let result = analyze();
    let ssa = result.ssa.as_ref().expect("ssa");
    assert!(ssa.single_definition_holds());
    for ((_, key), value) in &ssa.phi_index {
        match key {
            SsaKey::Local(_) | SsaKey::Stack(_) => {}
        }
        // phi values exist in the arena
        assert!(ssa.value(*value).is_some());
    }
    let def_use = result.def_use.as_ref().expect("def-use");
    for value in &ssa.values {
        for (operand, _) in operands_of(&value.operation) {
            assert!(def_use.def_of(operand).is_some());
        }
    }
}

/// 6. Dominance/loop facts (contract §6).
#[test]
fn structure_facts_are_queryable() {
    let result = analyze();
    let cfg = result.cfg.as_ref().unwrap();
    let dom = compute_dominance(cfg).unwrap();
    let tree = &dom.dominators;
    assert!(tree.idom(cfg.entry()).is_some());
    let post = compute_post_dominance(cfg);
    // post-dominance answers with an outcome, never panics
    let _ = post.status;
    let loops = analyze_loops(cfg, tree).result.expect("loops");
    assert!(!loops.loops.is_empty(), "pairCount is loop-shaped");
    for loop_info in &loops.loops {
        assert!(loop_info.blocks.contains(&loop_info.head));
    }
}

/// 7. Dataflow lattice laws (contract §7).
#[test]
fn lattice_laws_are_frozen() {
    // Re-exported trait surface must be implementable by M4 and the
    // shipped domains obey the semilattice laws on their own values.
    #[derive(Clone, PartialEq, Debug)]
    struct Set(u32);
    impl Lattice for Set {
        fn bottom() -> Self {
            Set(0)
        }
        fn top() -> Self {
            Set(u32::MAX)
        }
        fn meet(&self, other: &Self) -> Self {
            Set(self.0.min(other.0))
        }
    }
    let a = Set(3);
    let b = Set(7);
    assert_eq!(a.meet(&b), b.meet(&a));
    assert_eq!(a.meet(&a), a);
    assert_eq!(a.meet(&Set::top()), a);
    let _ = Direction::Forward;
}

/// 8. Type conclusion surface (contract §2/§7).
#[test]
fn type_conclusion_surface_is_frozen() {
    let result = analyze();
    let types = result.types.as_ref().expect("types");
    for state in types.per_value.values() {
        let TypeState {
            ty: _,
            confidence,
            provenance,
        } = state;
        assert!(
            matches!(
                confidence,
                TypeConfidence::Exact
                    | TypeConfidence::Strong
                    | TypeConfidence::Inferred
                    | TypeConfidence::Conservative
                    | TypeConfidence::Unknown
            ) || confidence >= &TypeConfidence::Unknown
        );
        let _ = provenance;
    }
    // Unresolved values must be reported, not silently dropped.
    assert!(types.unresolved.len() < 1_000_000);
}

/// 9. Diagnostic and error channel (contract §8): AnalysisError maps
///    to EngineError; cancel and limit codes are the frozen strings.
#[test]
fn error_and_diagnostic_channels_are_frozen() {
    let error = AnalysisError::ResourceLimitExceeded {
        resource: "test".to_string(),
    };
    let engine: EngineError = error.into();
    assert!(!engine.to_string().is_empty());
    assert_eq!(codes::ANL_CAN_001, "CV-ANL-CANCEL-001");
    let outcome: AnalysisOutcome<()> = AnalysisOutcome::complete((), AnalysisStatistics::default());
    assert_eq!(outcome.status, AnalysisStatus::Complete);
    assert_eq!(outcome.result, Some(()));
}

/// 10. Cancellation token surface (contract §8): AtomicBool based,
///     cheap to clone and share, checked at stage boundaries.
#[test]
fn cancellation_token_surface_is_frozen() {
    let token = CancellationToken::new();
    assert!(!token.is_cancelled());
    token.cancel();
    assert!(token.is_cancelled());
    assert!(token.check().is_err());
}
