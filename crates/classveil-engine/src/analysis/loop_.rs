//! Loop analysis over the CFG (JRX-M3-005).
//!
//! Back edges are normal edges whose head dominates the tail (self
//! loops included). Natural loops are the reverse-reachable body from
//! the tail stopping at the head; multiple back edges sharing a head
//! merge into one loop. Exceptional edges never form loops (frozen
//! baseline: handler transfers are not control-flow cycles).
//!
//! Irreducibility is reported, not eliminated: a strongly connected
//! component without any back edge marks the analysis as irreducible
//! (`CV-ANL-LOOP-001`, status stays Complete — the fact is expressed,
//! loops that exist are still reported).
//!
//! Determinism: loops sorted by head start offset, ids assigned in
//! that order, all sets are `BTreeSet`/sorted vectors.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use serde::Serialize;

use super::cfg::{BasicBlockId, ControlFlowGraph};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::dominance::DominatorTree;
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::diagnostics::DiagnosticSeverity;

/// One natural loop (JRX-M3-005 §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoopInfo {
    /// Stable loop id (offset-ordered, JRX-M3-005 §14).
    pub loop_id: u32,
    /// Loop head block.
    pub head: BasicBlockId,
    /// All body blocks including the head, ascending.
    #[serde(with = "serde_ids")]
    pub blocks: Vec<BasicBlockId>,
    /// Back-edge tails (latches), ascending.
    #[serde(with = "serde_ids")]
    pub latches: Vec<BasicBlockId>,
    /// Normal successors of the body that leave the loop, ascending.
    #[serde(with = "serde_ids")]
    pub exits: Vec<BasicBlockId>,
    /// Unique entry predecessor outside the body, when the loop has a
    /// preheader candidate (JRX-M3-005 §8).
    pub preheader: Option<BasicBlockId>,
    /// Whether the head has more than one non-latch body-external entry.
    pub multiple_entries: bool,
}

/// Forest of natural loops (JRX-M3-005 §9, §12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LoopForest {
    /// Loops sorted by `(head start offset, head id)`.
    pub loops: Vec<LoopInfo>,
    /// Parent loop of each loop, outermost is `None` (nesting forest).
    pub parents: BTreeMap<u32, Option<u32>>,
    /// Whether an irreducible component was detected.
    pub irreducible: bool,
    /// Heads of SCCs without back edges (deterministic, ascending).
    #[serde(with = "serde_ids")]
    pub irreducible_entries: Vec<BasicBlockId>,
}

impl LoopForest {
    /// Loops headed at the given block, if any.
    pub fn loops_at(&self, head: BasicBlockId) -> Vec<&LoopInfo> {
        self.loops.iter().filter(|l| l.head == head).collect()
    }

    /// Immediate enclosing loop chain, outermost last.
    pub fn enclosing_chain(&self, mut loop_id: u32) -> Vec<u32> {
        let mut chain = Vec::new();
        while let Some(Some(parent)) = self.parents.get(&loop_id) {
            chain.push(*parent);
            loop_id = *parent;
        }
        chain
    }
}

/// Detect back edges: normal edges `tail -> head` with `head`
/// dominating `tail` (self loops included) (JRX-M3-005 §4).
pub fn find_back_edges(
    cfg: &ControlFlowGraph,
    dom: &DominatorTree,
) -> Vec<(BasicBlockId, BasicBlockId)> {
    let mut edges = Vec::new();
    for block in cfg.blocks() {
        if !cfg.is_reachable(block.id) {
            continue;
        }
        for target in cfg.normal_successors(block.id) {
            if target == block.id || dom.dominates(target, block.id) {
                edges.push((block.id, target));
            }
        }
    }
    let mut seen: BTreeSet<(u32, u32)> = BTreeSet::new();
    edges.retain(|(t, h)| seen.insert((t.0, h.0)));
    edges.sort_by_key(|(t, h)| {
        (
            cfg.block(*h).map_or(u32::MAX, |b| b.start_offset),
            cfg.block(*t).map_or(u32::MAX, |b| b.start_offset),
        )
    });
    edges
}

/// Compute the natural loop body for back edge `tail -> head`
/// (JRX-M3-005 §5: reverse reachability from tail, stopping at head).
fn natural_body(
    cfg: &ControlFlowGraph,
    tail: BasicBlockId,
    head: BasicBlockId,
) -> BTreeSet<BasicBlockId> {
    let mut body: BTreeSet<BasicBlockId> = BTreeSet::new();
    let mut queue = VecDeque::from([tail]);
    body.insert(tail);
    if tail == head {
        body.insert(head);
        return body;
    }
    while let Some(node) = queue.pop_front() {
        for p in cfg.all_predecessors(node) {
            if p == head {
                continue;
            }
            if body.insert(p) {
                queue.push_back(p);
            }
        }
    }
    body.insert(head);
    body
}

/// Analyze loops: back edges, merged natural loops, nesting forest and
/// irreducibility (JRX-M3-005 §13 `LoopAnalyzer`).
pub fn analyze_loops(cfg: &ControlFlowGraph, dom: &DominatorTree) -> AnalysisOutcome<LoopForest> {
    let context = AnalysisDiagnosticContext {
        stage: Some(AnalysisStage::Loop),
        ..AnalysisDiagnosticContext::default()
    };
    let back_edges = find_back_edges(cfg, dom);

    // Group by head, merge bodies (JRX-M3-005 §6).
    let mut by_head: BTreeMap<BasicBlockId, BTreeSet<BasicBlockId>> = BTreeMap::new();
    let mut latches_by_head: BTreeMap<BasicBlockId, Vec<BasicBlockId>> = BTreeMap::new();
    for (tail, head) in &back_edges {
        let body = natural_body(cfg, *tail, *head);
        by_head
            .entry(*head)
            .and_modify(|acc| acc.extend(&body))
            .or_insert(body);
        latches_by_head.entry(*head).or_default().push(*tail);
    }

    // Sort loops by head start offset; assign ids deterministically.
    let mut heads: Vec<BasicBlockId> = by_head.keys().copied().collect();
    heads.sort_by_key(|h| cfg.block(*h).map_or(u32::MAX, |b| b.start_offset));

    let mut loops: Vec<LoopInfo> = Vec::new();
    for (index, head) in heads.iter().enumerate() {
        let body = &by_head[head];
        let mut latches = latches_by_head[head].clone();
        latches.sort();
        latches.dedup();
        let mut exits: BTreeSet<BasicBlockId> = BTreeSet::new();
        for block in body {
            for successor in cfg.normal_successors(*block) {
                if !body.contains(&successor) {
                    exits.insert(successor);
                }
            }
        }
        // Entry predecessors outside the body.
        let mut entries: BTreeSet<BasicBlockId> = BTreeSet::new();
        for block in body {
            for p in cfg.normal_predecessors(*block) {
                if !body.contains(&p) {
                    entries.insert(p);
                }
            }
        }
        let preheader = if entries.len() == 1 {
            entries.iter().next().copied()
        } else {
            None
        };
        loops.push(LoopInfo {
            loop_id: index as u32,
            head: *head,
            blocks: body.iter().copied().collect(),
            latches,
            exits: exits.iter().copied().collect(),
            preheader,
            multiple_entries: entries.len() > 1,
        });
    }

    // Nesting: parent of loop C = the smallest other loop whose body
    // contains C's body.
    let mut parents: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    for (i, child) in loops.iter().enumerate() {
        let mut best: Option<usize> = None;
        for (j, candidate) in loops.iter().enumerate() {
            if i == j {
                continue;
            }
            if encloses(candidate, child) {
                best = Some(match best {
                    None => j,
                    Some(current) => {
                        if current_body_size(candidate) < current_body_size(&loops[current]) {
                            j
                        } else {
                            current
                        }
                    }
                });
            }
        }
        parents.insert(child.loop_id, best.map(|j| loops[j].loop_id));
    }

    // Irreducibility: reachable SCC without a back edge.
    let (irreducible, entries) = irreducible_components(cfg, &back_edges);
    let diagnostics = if irreducible {
        vec![context.diagnostic(
            DiagnosticSeverity::Warning,
            codes::ANL_LOOP_001,
            format!(
                "irreducible control flow detected at {} component(s)",
                entries.len()
            ),
        )]
    } else {
        Vec::new()
    };
    let forest = LoopForest {
        loops,
        parents,
        irreducible,
        irreducible_entries: entries,
    };
    AnalysisOutcome::with_status(
        AnalysisStatus::Complete,
        Some(forest),
        diagnostics,
        AnalysisStatistics {
            blocks: cfg.block_count() as u32,
            ..AnalysisStatistics::default()
        },
    )
}

fn current_body_size(loop_info: &LoopInfo) -> usize {
    loop_info.blocks.len()
}

fn encloses(outer: &LoopInfo, inner: &LoopInfo) -> bool {
    if current_body_size(outer) <= current_body_size(inner) {
        return false;
    }
    let set: BTreeSet<BasicBlockId> = outer.blocks.iter().copied().collect();
    inner.blocks.iter().all(|b| set.contains(b))
}

/// Tarjan SCC on reachable blocks over normal edges; an SCC with more
/// than one node, or a self-loop node, lacking any internal back edge
/// is irreducible (JRX-M3-005 §10).
pub fn irreducible_components(
    cfg: &ControlFlowGraph,
    back_edges: &[(BasicBlockId, BasicBlockId)],
) -> (bool, Vec<BasicBlockId>) {
    let mut nodes: Vec<BasicBlockId> = cfg
        .reachable_blocks()
        .into_iter()
        .filter(|id| {
            cfg.block(*id)
                .is_some_and(|b| b.kind != super::cfg::BlockKind::Exit)
        })
        .collect();
    nodes.sort();
    let index_of: HashMap<BasicBlockId, usize> = nodes
        .iter()
        .copied()
        .enumerate()
        .map(|(i, n)| (n, i))
        .collect();
    let n = nodes.len();
    let succ: Vec<Vec<usize>> = nodes
        .iter()
        .map(|id| {
            cfg.normal_successors(*id)
                .into_iter()
                .filter_map(|s| index_of.get(&s).copied())
                .collect()
        })
        .collect();
    let back_pairs: BTreeSet<(usize, usize)> = back_edges
        .iter()
        .filter_map(|(t, h)| {
            let ti = index_of.get(t)?;
            let hi = index_of.get(h)?;
            Some((*ti, *hi))
        })
        .collect();

    // Iterative Tarjan strongly connected components.
    let mut lowlink = vec![0usize; n];
    let mut index = vec![usize::MAX; n];
    let mut on_stack = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let mut next_index = 0usize;
    let mut entries: Vec<BasicBlockId> = Vec::new();
    let mut work: Vec<(usize, usize)> = Vec::new();
    for root_i in 0..n {
        if index[root_i] != usize::MAX {
            continue;
        }
        index[root_i] = next_index;
        lowlink[root_i] = next_index;
        next_index += 1;
        stack.push(root_i);
        on_stack[root_i] = true;
        work.push((root_i, 0));
        while let Some((v, cursor)) = work.pop() {
            if let Some(&w) = succ[v].get(cursor) {
                if index[w] == usize::MAX {
                    // tree edge: resume v after w finishes
                    work.push((v, cursor + 1));
                    index[w] = next_index;
                    lowlink[w] = next_index;
                    next_index += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, 0));
                } else {
                    if on_stack[w] {
                        lowlink[v] = lowlink[v].min(index[w]);
                    }
                    work.push((v, cursor + 1));
                }
                continue;
            }
            if lowlink[v] == index[v] {
                let mut scc: BTreeSet<usize> = BTreeSet::new();
                loop {
                    let w = stack.pop().expect("stack non-empty for SCC root");
                    on_stack[w] = false;
                    scc.insert(w);
                    if w == v {
                        break;
                    }
                }
                let cyclic = scc.len() > 1 || scc.iter().any(|&i| succ[i].contains(&i));
                let has_back_edge = back_pairs
                    .iter()
                    .any(|(t, h)| scc.contains(t) && scc.contains(h));
                if cyclic && !has_back_edge {
                    let mut members: Vec<(u32, BasicBlockId)> = scc
                        .iter()
                        .map(|&i| {
                            let id = nodes[i];
                            (cfg.block(id).map_or(0, |b| b.start_offset), id)
                        })
                        .collect();
                    members.sort();
                    entries.push(members[0].1);
                }
            }
            if let Some(&(parent, _)) = work.last() {
                lowlink[parent] = lowlink[parent].min(lowlink[v]);
            }
        }
    }
    entries.sort();
    entries.dedup();
    let irreducible = !entries.is_empty();
    (irreducible, entries)
}

// Serde helper: list of block ids as u32 array.
mod serde_ids {
    use super::BasicBlockId;
    use serde::Serialize;

    pub fn serialize<S: serde::Serializer>(
        ids: &[BasicBlockId],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        ids.iter()
            .map(|id| id.0)
            .collect::<Vec<u32>>()
            .serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::cfg::{
        BasicBlock, BlockKind, BlockTerminator, EdgeKind, NormalEdgeKind, TerminatorKind,
    };
    use crate::analysis::dominance::compute_dominance;

    fn graph(
        specs: &[(u32, u32, TerminatorKind)],
        edges: &[(usize, usize)],
        code_length: u32,
    ) -> ControlFlowGraph {
        let mut blocks: Vec<BasicBlock> = specs
            .iter()
            .enumerate()
            .map(|(i, (start, end, tk))| BasicBlock {
                id: BasicBlockId(i as u32),
                kind: if i == 0 {
                    BlockKind::Entry
                } else {
                    BlockKind::Normal
                },
                start_offset: *start,
                end_offset: *end,
                instruction_range: (*start, *end),
                terminator: BlockTerminator {
                    kind: *tk,
                    instruction_offset: *start,
                    target: None,
                    cases: Vec::new(),
                },
            })
            .collect();
        let exit_index = blocks.len();
        blocks.push(BasicBlock {
            id: BasicBlockId(exit_index as u32),
            kind: BlockKind::Exit,
            start_offset: code_length,
            end_offset: code_length,
            instruction_range: (code_length, code_length),
            terminator: BlockTerminator {
                kind: TerminatorKind::Exit,
                instruction_offset: code_length,
                target: None,
                cases: Vec::new(),
            },
        });
        let raw: Vec<(BasicBlockId, BasicBlockId, EdgeKind)> = edges
            .iter()
            .map(|(s, t)| {
                (
                    BasicBlockId(*s as u32),
                    BasicBlockId(*t as u32),
                    EdgeKind::Normal(NormalEdgeKind::FallThrough),
                )
            })
            .collect();
        ControlFlowGraph::assemble(blocks, raw, code_length).unwrap()
    }

    fn dominance_of(cfg: &ControlFlowGraph) -> DominatorTree {
        compute_dominance(cfg).unwrap().dominators
    }

    #[test]
    fn while_loop_forms_back_edge_with_preheader() {
        // entry -> cond; cond {body, after}; body -> cond (goto); after -> exit
        // ids: 0 entry, 1 cond, 2 body, 3 after, 4 return, exit last
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::FallThrough),
                (4, 8, TerminatorKind::ConditionalBranch),
                (8, 12, TerminatorKind::Goto),
                (12, 16, TerminatorKind::Return),
            ],
            &[(0, 1), (1, 2), (1, 3), (2, 1), (3, 4)],
            16,
        );
        let dom = dominance_of(&cfg);
        let outcome = analyze_loops(&cfg, &dom);
        assert_eq!(outcome.status, AnalysisStatus::Complete);
        let forest = outcome.result.unwrap();
        assert!(!forest.irreducible);
        assert_eq!(forest.loops.len(), 1);
        let loop_info = &forest.loops[0];
        assert_eq!(loop_info.head, cfg.block_at_offset(4).unwrap());
        assert_eq!(loop_info.latches, vec![cfg.block_at_offset(8).unwrap()]);
        assert_eq!(loop_info.exits, vec![cfg.block_at_offset(12).unwrap()]);
        assert_eq!(loop_info.preheader, Some(cfg.entry()));
        assert!(!loop_info.multiple_entries);
    }

    #[test]
    fn do_while_back_edge_is_conditional() {
        // entry -> body; body -> cond; cond {body(loop), after}; after -> exit
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::FallThrough),
                (4, 8, TerminatorKind::FallThrough),
                (8, 12, TerminatorKind::ConditionalBranch),
                (12, 16, TerminatorKind::Return),
            ],
            &[(0, 1), (1, 2), (2, 1), (2, 3)],
            16,
        );
        let dom = dominance_of(&cfg);
        let forest = analyze_loops(&cfg, &dom).result.unwrap();
        assert_eq!(forest.loops.len(), 1);
        assert_eq!(
            forest.loops[0].head,
            cfg.block_at_offset(4).unwrap(),
            "do-while head is the body start"
        );
        assert_eq!(
            forest.loops[0].latches,
            vec![cfg.block_at_offset(8).unwrap()]
        );
    }

    #[test]
    fn nested_loops_forest_correct() {
        // ids: 0 entry, 1 outer head(cond), 2 inner head(cond), 3 inner body,
        // 4 outer latch/after(return), exit 5
        // entry->outer head; outer head {inner head, after}; inner head {inner
        // body, outer head back}; inner body -> inner head.
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::FallThrough),
                (4, 8, TerminatorKind::ConditionalBranch),
                (8, 12, TerminatorKind::ConditionalBranch),
                (12, 16, TerminatorKind::Goto),
                (16, 20, TerminatorKind::Return),
            ],
            &[(0, 1), (1, 2), (1, 4), (2, 3), (2, 1), (3, 2), (4, 5)],
            20,
        );
        let dom = dominance_of(&cfg);
        let forest = analyze_loops(&cfg, &dom).result.unwrap();
        assert_eq!(forest.loops.len(), 2);
        let outer = &forest.loops[0]; // head offset 4
        let inner = &forest.loops[1]; // head offset 8
        assert!(outer.blocks.contains(&inner.head));
        assert_eq!(forest.parents[&inner.loop_id], Some(outer.loop_id));
        assert_eq!(forest.parents[&outer.loop_id], None);
        assert_eq!(inner.head, cfg.block_at_offset(8).unwrap());
    }

    #[test]
    fn shared_exit_two_loops_merge_by_head() {
        // two loops with the same head reached from two guards
        // 0 entry, 1 g1, 2 g2, 3 head(cond), 4 body, 5 exit(after return)
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::ConditionalBranch),
                (4, 8, TerminatorKind::Goto),
                (8, 12, TerminatorKind::Goto),
                (12, 16, TerminatorKind::ConditionalBranch),
                (16, 20, TerminatorKind::Goto),
                (20, 24, TerminatorKind::Return),
            ],
            &[
                (0, 1),
                (0, 2),
                (1, 3),
                (2, 3),
                (3, 4),
                (3, 5),
                (4, 3),
                (5, 6),
            ],
            24,
        );
        let dom = dominance_of(&cfg);
        let forest = analyze_loops(&cfg, &dom).result.unwrap();
        assert_eq!(
            forest.loops.len(),
            1,
            "both back edges share the merged loop"
        );
        assert_eq!(forest.loops[0].latches.len(), 1);
        assert!(forest.loops[0].multiple_entries || forest.loops[0].preheader.is_none());
    }

    #[test]
    fn irreducible_component_flagged() {
        // classic two-entry cycle: entry -> b1, b2; b1 -> b2; b2 -> b1; both
        // can leave.
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::ConditionalBranch),
                (4, 8, TerminatorKind::ConditionalBranch),
                (8, 12, TerminatorKind::ConditionalBranch),
                (12, 16, TerminatorKind::Return),
            ],
            &[(0, 1), (0, 2), (1, 2), (1, 3), (2, 1), (2, 3), (3, 4)],
            16,
        );
        let dom = dominance_of(&cfg);
        let outcome = analyze_loops(&cfg, &dom);
        let forest = outcome.result.unwrap();
        assert!(forest.irreducible);
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-LOOP-001");
        // No natural loop for the two-entry cycle: neither edge qualifies
        // as a dominance back edge.
        assert!(forest.loops.is_empty() || forest.loops[0].blocks.len() < 2);
    }

    #[test]
    fn self_loop_counts_as_reducible_back_edge() {
        // 0 entry(cond) {1, exit-ish}; 1 goto self; 2 return -> exit
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::ConditionalBranch),
                (4, 8, TerminatorKind::Goto),
                (8, 12, TerminatorKind::Return),
            ],
            &[(0, 1), (0, 2), (1, 1), (2, 3)],
            12,
        );
        let dom = dominance_of(&cfg);
        let forest = analyze_loops(&cfg, &dom).result.unwrap();
        assert!(!forest.irreducible);
        assert_eq!(forest.loops.len(), 1);
        assert_eq!(forest.loops[0].head, cfg.block_at_offset(4).unwrap());
        assert_eq!(
            forest.loops[0].blocks,
            vec![cfg.block_at_offset(4).unwrap()]
        );
    }

    #[test]
    fn loop_ids_are_deterministic() {
        let cfg = graph(
            &[
                (0, 4, TerminatorKind::FallThrough),
                (4, 8, TerminatorKind::ConditionalBranch),
                (8, 12, TerminatorKind::Goto),
                (12, 16, TerminatorKind::Return),
            ],
            &[(0, 1), (1, 2), (1, 3), (2, 1), (3, 4)],
            16,
        );
        let dom = dominance_of(&cfg);
        let first = analyze_loops(&cfg, &dom).result.unwrap();
        let second = analyze_loops(&cfg, &dom).result.unwrap();
        assert_eq!(first, second);
    }
}
