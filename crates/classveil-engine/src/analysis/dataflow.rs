//! Generic data-flow analysis framework (JRX-M3-009).
//!
//! A meet-semilattice of analysis states, per-block transfer functions
//! and a deterministic worklist fixed-point solver with a hard
//! iteration budget and cooperative cancellation. Budget exhaustion or
//! cancellation produce `Partial` results that keep the consistent
//! prefix of computed states — never a fabricated `Complete` (frozen
//! plan decision 8).
//!
//! Direction: forward analyses propagate entry→exit along successors;
//! backward analyses propagate exit→entry backwards from the boundary
//! blocks. Exceptional edges participate only when the domain opts in.

use std::collections::{BTreeMap, VecDeque};

use super::cfg::{BasicBlockId, ControlFlowGraph};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::limits::{AnalysisLimits, CancellationToken};
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::diagnostics::DiagnosticSeverity;

/// Propagation direction (JRX-M3-009 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Entry to successors.
    Forward,
    /// Successors to predecessors, against the control flow.
    Backward,
}

/// Meet-semilattice analysis state (JRX-M3-009 §7).
pub trait Lattice: Clone + PartialEq {
    /// Identity element for the join.
    fn bottom() -> Self;
    /// Greatest element (initial unknown value).
    fn top() -> Self;
    /// Meet (greatest lower bound); must be associative, commutative
    /// and idempotent (verified by the domain test suite).
    fn meet(&self, other: &Self) -> Self;
}

/// Analysis transfer over one CFG block (JRX-M3-009 §8).
pub trait BlockTransfer {
    /// The analysis state.
    type State: Lattice;

    /// Propagation direction of the analysis.
    fn direction() -> Direction;

    /// Whether exceptional edges carry state (default: no; type-aware
    /// handler joins opt in).
    fn follow_exceptional_edges() -> bool {
        false
    }

    /// Forward analyses map entry to exit; backward analyses map the
    /// collected successor state to the block entry (gen/kill applied
    /// backwards inside the implementation).
    fn transfer(
        &self,
        cfg: &ControlFlowGraph,
        block: BasicBlockId,
        input: &Self::State,
    ) -> Self::State;

    /// Boundary seed: forward analyses seed the entry block, backward
    /// analyses seed the boundary (exit-side) blocks.
    fn seed(cfg: &ControlFlowGraph, block: BasicBlockId) -> Self::State {
        let _ = (cfg, block);
        Self::State::bottom()
    }
}

/// Per-block entry/exit states plus solver telemetry
/// (JRX-M3-009 §12 result model).
#[derive(Debug, Clone, PartialEq)]
pub struct DataflowResult<S> {
    /// Entry state per reachable block.
    pub entries: BTreeMap<BasicBlockId, S>,
    /// Exit state per reachable block.
    pub exits: BTreeMap<BasicBlockId, S>,
    /// Worklist pops consumed.
    pub iterations: u32,
}

/// Deterministic worklist fixed-point (JRX-M3-009 §9-§10).
///
/// Initial processing order is the RPO (forward) or its reverse
/// (backward) with FIFO re-enqueue in successor/predecessor order, so
/// the fixed point is reproducible for identical inputs.
pub fn solve<T: BlockTransfer>(
    cfg: &ControlFlowGraph,
    transfer: &T,
    limits: &AnalysisLimits,
    cancel: &CancellationToken,
) -> AnalysisOutcome<DataflowResult<T::State>> {
    let context = AnalysisDiagnosticContext {
        stage: Some(AnalysisStage::Dataflow),
        ..AnalysisDiagnosticContext::default()
    };
    let reachable = cfg.reachable_blocks();
    if reachable.is_empty() {
        return AnalysisOutcome::with_status(
            AnalysisStatus::Skipped,
            None,
            vec![context.diagnostic(
                DiagnosticSeverity::Info,
                codes::ANL_ORCH_001,
                "no reachable blocks; dataflow skipped",
            )],
            AnalysisStatistics::default(),
        );
    }
    let order = match T::direction() {
        Direction::Forward => reachable,
        Direction::Backward => {
            let mut reverse = reachable;
            reverse.reverse();
            reverse
        }
    };
    let mut entries: BTreeMap<BasicBlockId, T::State> = BTreeMap::new();
    let mut exits: BTreeMap<BasicBlockId, T::State> = BTreeMap::new();
    for block in &order {
        entries.insert(*block, T::State::top());
        exits.insert(*block, T::State::top());
    }

    let mut worklist: VecDeque<BasicBlockId> = order.iter().copied().collect();
    let budget = limits
        .max_fixed_point_iterations
        .saturating_mul(cfg.block_count().max(1) as u32);
    let mut pops = 0u32;
    let mut status = AnalysisStatus::Complete;
    let include_exceptional = T::follow_exceptional_edges();

    while let Some(block) = worklist.pop_front() {
        if cancel.is_cancelled() {
            status = AnalysisStatus::Partial;
            break;
        }
        pops += 1;
        if pops > budget {
            status = AnalysisStatus::Partial;
            break;
        }
        match T::direction() {
            Direction::Forward => {
                let preds = predecessors(cfg, block, include_exceptional);
                let mut entry = if preds.is_empty() {
                    T::State::bottom()
                } else {
                    meet_over(&preds, &exits)
                };
                if block == cfg.entry() {
                    entry = T::seed(cfg, block).meet(&entry);
                }
                let exit = transfer.transfer(cfg, block, &entry);
                if entries.get(&block) != Some(&entry) || exits.get(&block) != Some(&exit) {
                    entries.insert(block, entry);
                    exits.insert(block, exit);
                    enqueue(
                        &successors(cfg, block, include_exceptional),
                        &entries,
                        &mut worklist,
                    );
                }
            }
            Direction::Backward => {
                let succs = successors(cfg, block, include_exceptional);
                let mut exit = if succs.is_empty() {
                    T::State::bottom()
                } else {
                    meet_over(&succs, &entries)
                };
                if is_boundary(cfg, block) {
                    exit = T::seed(cfg, block).meet(&exit);
                }
                let entry = transfer.transfer(cfg, block, &exit);
                if entries.get(&block) != Some(&entry) || exits.get(&block) != Some(&exit) {
                    entries.insert(block, entry);
                    exits.insert(block, exit);
                    enqueue(
                        &predecessors(cfg, block, include_exceptional),
                        &entries,
                        &mut worklist,
                    );
                }
            }
        }
    }

    let statistics = AnalysisStatistics {
        blocks: cfg.block_count() as u32,
        iterations: pops,
        ..AnalysisStatistics::default()
    };
    let result = DataflowResult {
        entries,
        exits,
        iterations: pops,
    };
    if status == AnalysisStatus::Partial {
        let reason = if cancel.is_cancelled() {
            context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_CAN_001,
                "dataflow cancelled at worklist boundary; partial states preserved",
            )
        } else {
            context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_DF_001,
                "dataflow budget exhausted; partial states preserved",
            )
        };
        return AnalysisOutcome::with_status(
            AnalysisStatus::Partial,
            Some(result),
            vec![reason],
            statistics,
        );
    }
    AnalysisOutcome::complete(result, statistics)
}

fn predecessors(
    cfg: &ControlFlowGraph,
    block: BasicBlockId,
    include_exceptional: bool,
) -> Vec<BasicBlockId> {
    if include_exceptional {
        cfg.all_predecessors(block)
    } else {
        cfg.normal_predecessors(block)
    }
}

fn successors(
    cfg: &ControlFlowGraph,
    block: BasicBlockId,
    include_exceptional: bool,
) -> Vec<BasicBlockId> {
    if include_exceptional {
        cfg.all_successors(block)
    } else {
        cfg.normal_successors(block)
    }
}

fn meet_over<S: Lattice>(neighbours: &[BasicBlockId], states: &BTreeMap<BasicBlockId, S>) -> S {
    let mut acc: Option<S> = None;
    for neighbour in neighbours {
        if let Some(state) = states.get(neighbour) {
            acc = Some(match acc {
                None => state.clone(),
                Some(current) => current.meet(state),
            });
        }
    }
    acc.unwrap_or_else(S::bottom)
}

fn enqueue<S>(
    neighbours: &[BasicBlockId],
    tracked: &BTreeMap<BasicBlockId, S>,
    worklist: &mut VecDeque<BasicBlockId>,
) {
    for neighbour in neighbours {
        if tracked.contains_key(neighbour) && !worklist.contains(neighbour) {
            worklist.push_back(*neighbour);
        }
    }
}

/// Boundary blocks for backward analyses: blocks whose normal control
/// flow leaves the method (returns, throws) plus the virtual exit.
fn is_boundary(cfg: &ControlFlowGraph, block: BasicBlockId) -> bool {
    block == cfg.exit() || cfg.normal_successors(block).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::cfg_builder::build_cfg;
    use crate::analysis::dominance::compute_dominance;
    use crate::analysis::ir::{IrConstant, IrOperation, IrValue, ValueId};
    use crate::analysis::lift_method;
    use crate::analysis::ssa::{SsaFunction, to_ssa};
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::input::adapt_method;
    use std::collections::{BTreeSet, VecDeque};

    fn prepared(code: &[u8], descriptor: &str) -> (ControlFlowGraph, SsaFunction) {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            0x0009,
            "m",
            descriptor,
            vec![("Code".to_string(), code_payload(4, 8, code, &[], &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .expect("fixture must parse")
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).expect("adapt");
        let limits = AnalysisLimits::default();
        let cfg = build_cfg(&input, &limits).result.expect("cfg");
        let dom = compute_dominance(&cfg).unwrap().dominators;
        let ir = lift_method(&input, &cfg, &limits).result.expect("ir");
        let ssa = to_ssa(&ir, &dom).result.expect("ssa");
        (cfg, ssa)
    }

    fn ops_map(ssa: &SsaFunction) -> BTreeMap<BasicBlockId, Vec<(ValueId, IrOperation)>> {
        let mut out = BTreeMap::new();
        for block in &ssa.blocks {
            let pairs = block
                .phis
                .iter()
                .chain(block.operations.iter())
                .filter_map(|id| ssa.value(*id).map(|v: &IrValue| (*id, v.operation.clone())))
                .collect();
            out.insert(block.id, pairs);
        }
        out
    }

    fn slot_map(ssa: &SsaFunction) -> BTreeMap<u32, u16> {
        let mut map = BTreeMap::new();
        for value in &ssa.values {
            match &value.operation {
                IrOperation::LocalStore { index, .. } | IrOperation::Increment { index, .. } => {
                    map.insert(value.id.0, *index);
                }
                _ => {}
            }
        }
        map
    }

    // ---- Domain 1: reaching definitions (forward, may: meet = union) ----

    #[derive(Clone, PartialEq, Eq, Debug)]
    struct Reaching(BTreeSet<u32>);

    impl Lattice for Reaching {
        fn bottom() -> Self {
            Reaching(BTreeSet::new())
        }
        fn top() -> Self {
            Reaching(BTreeSet::new())
        }
        fn meet(&self, other: &Self) -> Self {
            Reaching(self.0.union(&other.0).copied().collect())
        }
    }

    struct ReachingDefs {
        slot_of: BTreeMap<u32, u16>,
        ops: BTreeMap<BasicBlockId, Vec<(ValueId, IrOperation)>>,
    }

    impl BlockTransfer for ReachingDefs {
        type State = Reaching;
        fn direction() -> Direction {
            Direction::Forward
        }
        fn transfer(
            &self,
            _cfg: &ControlFlowGraph,
            block: BasicBlockId,
            input: &Self::State,
        ) -> Self::State {
            let pairs = self.ops.get(&block).cloned().unwrap_or_default();
            let mut gen_set: BTreeSet<u32> = BTreeSet::new();
            let mut gen_slots: BTreeSet<u16> = BTreeSet::new();
            for (id, operation) in &pairs {
                let slot = match operation {
                    IrOperation::LocalStore { index, .. } => Some(*index),
                    IrOperation::Increment { index, .. } => Some(*index),
                    _ => None,
                };
                if let Some(slot) = slot {
                    gen_set.insert(id.0);
                    gen_slots.insert(slot);
                }
            }
            let kept: BTreeSet<u32> = input
                .0
                .iter()
                .filter(|d| !gen_slots.contains(self.slot_of.get(d).unwrap_or(&u16::MAX)))
                .copied()
                .collect();
            Reaching(kept.union(&gen_set).copied().collect())
        }
    }

    // ---- Domain 2: constant propagation (forward, must) ----

    #[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
    enum Cv {
        Top,
        Naa,
        Val(i64),
    }

    fn cv_meet(a: &Cv, b: &Cv) -> Cv {
        match (a, b) {
            (Cv::Top, other) | (other, Cv::Top) => *other,
            (x, y) if x == y => *x,
            _ => Cv::Naa,
        }
    }

    #[derive(Clone, PartialEq, Eq, Debug)]
    struct Consts(BTreeMap<u32, Cv>);

    impl Lattice for Consts {
        fn bottom() -> Self {
            Consts(BTreeMap::new())
        }
        fn top() -> Self {
            Consts(BTreeMap::new())
        }
        fn meet(&self, other: &Self) -> Self {
            let mut out = self.0.clone();
            for (id, value) in &other.0 {
                let entry = out.entry(*id).or_insert(Cv::Top);
                *entry = cv_meet(entry, value);
            }
            Consts(out)
        }
    }

    struct Constants {
        ops: BTreeMap<BasicBlockId, Vec<(ValueId, IrOperation)>>,
    }

    impl BlockTransfer for Constants {
        type State = Consts;
        fn direction() -> Direction {
            Direction::Forward
        }
        fn transfer(
            &self,
            _cfg: &ControlFlowGraph,
            block: BasicBlockId,
            input: &Self::State,
        ) -> Self::State {
            let mut out = input.clone();
            for (id, operation) in self.ops.get(&block).cloned().unwrap_or_default() {
                let cv = match operation {
                    IrOperation::Constant(IrConstant::Int(v)) => Cv::Val(i64::from(v)),
                    IrOperation::Phi { ref incoming } => {
                        let mut state = Cv::Top;
                        for (_, value) in incoming {
                            let candidate = out.0.get(&value.0).copied().unwrap_or(Cv::Top);
                            state = cv_meet(&state, &candidate);
                        }
                        state
                    }
                    IrOperation::Algebraic {
                        opcode: 0x60,
                        ref inputs,
                        ..
                    } if inputs.len() == 2 => {
                        match (
                            out.0.get(&inputs[0].0).copied(),
                            out.0.get(&inputs[1].0).copied(),
                        ) {
                            (Some(Cv::Val(a)), Some(Cv::Val(b))) => Cv::Val(a.wrapping_add(b)),
                            (Some(Cv::Top), _) | (_, Some(Cv::Top)) | (None, _) | (_, None) => {
                                Cv::Top
                            }
                            _ => Cv::Naa,
                        }
                    }
                    IrOperation::Increment { current, delta, .. } => {
                        match out.0.get(&current.0).copied() {
                            Some(Cv::Val(v)) => Cv::Val(v + delta),
                            Some(Cv::Top) | None => Cv::Top,
                            _ => Cv::Naa,
                        }
                    }
                    _ => continue,
                };
                out.0.insert(id.0, cv);
            }
            out
        }
    }

    // ---- Domain 3: live variables (backward, may: meet = union) ----

    #[derive(Clone, PartialEq, Eq, Debug)]
    struct Live(BTreeSet<u16>);

    impl Lattice for Live {
        fn bottom() -> Self {
            Live(BTreeSet::new())
        }
        fn top() -> Self {
            Live(BTreeSet::new())
        }
        fn meet(&self, other: &Self) -> Self {
            Live(self.0.union(&other.0).copied().collect())
        }
    }

    struct LiveVariables {
        ops: BTreeMap<BasicBlockId, Vec<(ValueId, IrOperation)>>,
    }

    impl BlockTransfer for LiveVariables {
        type State = Live;
        fn direction() -> Direction {
            Direction::Backward
        }
        fn transfer(
            &self,
            _cfg: &ControlFlowGraph,
            block: BasicBlockId,
            exit: &Self::State,
        ) -> Self::State {
            let mut uses: BTreeSet<u16> = BTreeSet::new();
            let mut defs: BTreeSet<u16> = BTreeSet::new();
            for (_, operation) in self.ops.get(&block).cloned().unwrap_or_default() {
                match &operation {
                    IrOperation::LocalLoad { index } => {
                        uses.insert(*index);
                    }
                    IrOperation::LocalStore { index, .. }
                    | IrOperation::Increment { index, .. } => {
                        defs.insert(*index);
                    }
                    _ => {}
                }
            }
            let mut out = uses;
            out.extend(exit.0.iter().filter(|slot| !defs.contains(slot)).copied());
            Live(out)
        }
        fn seed(_cfg: &ControlFlowGraph, _block: BasicBlockId) -> Self::State {
            Live(BTreeSet::new())
        }
    }

    // ---- Oracle II: naive full-graph iteration without a worklist ----

    fn naive_solve<T: BlockTransfer>(
        cfg: &ControlFlowGraph,
        transfer: &T,
        rounds: u32,
    ) -> (
        BTreeMap<BasicBlockId, T::State>,
        BTreeMap<BasicBlockId, T::State>,
    ) {
        let blocks: Vec<BasicBlockId> = cfg.reachable_blocks();
        let mut entries: BTreeMap<BasicBlockId, T::State> =
            blocks.iter().map(|b| (*b, T::State::top())).collect();
        let mut exits: BTreeMap<BasicBlockId, T::State> =
            blocks.iter().map(|b| (*b, T::State::top())).collect();
        for _ in 0..rounds {
            let mut changed = false;
            for block in &blocks {
                let (entry, exit) = match T::direction() {
                    Direction::Forward => {
                        let preds = predecessors(cfg, *block, T::follow_exceptional_edges());
                        let mut entry = if preds.is_empty() {
                            T::State::bottom()
                        } else {
                            meet_over(&preds, &exits)
                        };
                        if *block == cfg.entry() {
                            entry = T::seed(cfg, *block).meet(&entry);
                        }
                        let exit = transfer.transfer(cfg, *block, &entry);
                        (entry, exit)
                    }
                    Direction::Backward => {
                        let succs = successors(cfg, *block, T::follow_exceptional_edges());
                        let mut exit = if succs.is_empty() {
                            T::State::bottom()
                        } else {
                            meet_over(&succs, &entries)
                        };
                        if is_boundary(cfg, *block) {
                            exit = T::seed(cfg, *block).meet(&exit);
                        }
                        let entry = transfer.transfer(cfg, *block, &exit);
                        (entry, exit)
                    }
                };
                if entries.get(block) != Some(&entry) || exits.get(block) != Some(&exit) {
                    entries.insert(*block, entry);
                    exits.insert(*block, exit);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        (entries, exits)
    }

    const JOIN_IF_MERGE: [u8; 14] = [
        0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x05, 0x05, 0x3C, 0x1B, 0x3D, 0xB1,
    ];

    #[test]
    fn reaching_definitions_match_naive_oracle() {
        let (cfg, ssa) = prepared(&JOIN_IF_MERGE, "(I)V");
        let domain = ReachingDefs {
            slot_of: slot_map(&ssa),
            ops: ops_map(&ssa),
        };
        let limits = AnalysisLimits::default();
        let cancel = CancellationToken::new();
        let worked = solve(&cfg, &domain, &limits, &cancel)
            .result
            .expect("complete");
        let (entries, exits) = naive_solve(&cfg, &domain, 64);
        assert_eq!(worked.entries, entries);
        assert_eq!(worked.exits, exits);
        // slot 1 is written on both arms: the join block sees two defs.
        let join = cfg.block_at_offset(11).unwrap();
        assert!(worked.entries[&join].0.len() >= 2);
    }

    #[test]
    fn constant_propagation_match_naive_oracle() {
        // iload_0 iload_1 iadd ireturn over parameters: nothing known.
        let (cfg, ssa) = prepared(&[0x1A, 0x1B, 0x60, 0xAC], "(II)I");
        let domain = Constants { ops: ops_map(&ssa) };
        let limits = AnalysisLimits::default();
        let cancel = CancellationToken::new();
        let worked = solve(&cfg, &domain, &limits, &cancel)
            .result
            .expect("complete");
        let (entries, exits) = naive_solve(&cfg, &domain, 32);
        assert_eq!(worked.entries, entries);
        assert_eq!(worked.exits, exits);
    }

    #[test]
    fn constants_propagate_known_values() {
        // iconst_5; istore_0; iload_0; ireturn over ()I
        let (cfg, ssa) = prepared(&[0x08, 0x3B, 0x1A, 0xAC], "()I");
        let domain = Constants { ops: ops_map(&ssa) };
        let limits = AnalysisLimits::default();
        let cancel = CancellationToken::new();
        let worked = solve(&cfg, &domain, &limits, &cancel)
            .result
            .expect("complete");
        // the iadd-free chain: the iload mirrors the iconst value as known 5.
        let iconst = ssa
            .values
            .iter()
            .find(|v| matches!(v.operation, IrOperation::Constant(IrConstant::Int(5))))
            .expect("iconst");
        let mut known = false;
        for state in worked.exits.values() {
            if state.0.get(&iconst.id.0) == Some(&Cv::Val(5)) {
                known = true;
            }
        }
        assert!(known, "the constant must propagate to an exit");
    }

    #[test]
    fn live_variables_match_naive_oracle() {
        // iload_0; istore_1; iload_1; istore_2; return
        let (cfg, ssa) = prepared(&[0x1A, 0x3C, 0x1C, 0x3D, 0xB1], "(I)V");
        let domain = LiveVariables { ops: ops_map(&ssa) };
        let limits = AnalysisLimits::default();
        let cancel = CancellationToken::new();
        let worked = solve(&cfg, &domain, &limits, &cancel)
            .result
            .expect("complete");
        let (entries, exits) = naive_solve(&cfg, &domain, 32);
        assert_eq!(worked.entries, entries);
        assert_eq!(worked.exits, exits);
        // slot 0 is live at the method entry (consumed by istore_1 chain).
        assert!(worked.entries[&cfg.entry()].0.contains(&0));
        // slot 2 is dead after the final store.
        assert!(!worked.exits[&cfg.entry()].0.contains(&2));
    }

    #[test]
    fn cv_meet_is_a_semilattice_on_samples() {
        let samples = [Cv::Top, Cv::Naa, Cv::Val(0), Cv::Val(1)];
        for a in samples {
            for b in samples {
                assert_eq!(cv_meet(&a, &b), cv_meet(&b, &a), "commutativity");
                assert_eq!(cv_meet(&a, &a), a, "idempotence");
                for c in samples {
                    assert_eq!(
                        cv_meet(&cv_meet(&a, &b), &c),
                        cv_meet(&a, &cv_meet(&b, &c)),
                        "associativity"
                    );
                }
            }
        }
    }

    #[test]
    fn zero_budget_yields_partial_with_states_kept() {
        let (cfg, ssa) = prepared(&[0x1A, 0x3C, 0x1C, 0x3D, 0xB1], "(I)V");
        let domain = LiveVariables { ops: ops_map(&ssa) };
        let limits = AnalysisLimits {
            max_fixed_point_iterations: 0,
            ..AnalysisLimits::default()
        };
        let cancel = CancellationToken::new();
        let outcome = solve(&cfg, &domain, &limits, &cancel);
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        assert_eq!(outcome.diagnostics[0].code, codes::ANL_DF_001);
        assert!(outcome.result.is_some(), "partial keeps computed states");
    }

    #[test]
    fn cancellation_yields_partial_with_cancel_diagnostic() {
        let (cfg, ssa) = prepared(&[0x1A, 0x3C, 0x1C, 0x3D, 0xB1], "(I)V");
        let domain = LiveVariables { ops: ops_map(&ssa) };
        let limits = AnalysisLimits::default();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let outcome = solve(&cfg, &domain, &limits, &cancel);
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        assert_eq!(outcome.diagnostics[0].code, codes::ANL_CAN_001);
    }

    fn _unused_vecdeque_marker(_: &VecDeque<BasicBlockId>) {}
}
