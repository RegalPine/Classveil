//! Dominance and post-dominance analysis (JRX-M3-004).
//!
//! Iterative bitvector data-flow over the reachable subgraph (frozen
//! plan decision 4): dominators use *all* predecessor kinds — an
//! exception handler can be entered from any guarded block, so only
//! conservative dominance facts are sound. Post-dominance is computed
//! on normal edges backwards from the virtual exit; methods without a
//! normal exit report `Unknown` for post-dominance instead of guessing.
//!
//! Determinism: bitvector words in block-id order, RPO iteration,
//! `BTreeMap`/sorted outputs throughout.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::cfg::{BasicBlockId, ControlFlowGraph};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::error::AnalysisError;
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::diagnostics::DiagnosticSeverity;

/// Bitvector word size for the iterative framework.
const WORD_BITS: usize = 64;

/// Dense mapping between reachable block ids and bit positions.
#[derive(Debug, Clone)]
struct Positions {
    /// Bit index for each block id (`usize::MAX` when unreachable and
    /// for irrelevant blocks).
    index: Vec<usize>,
    /// Block id for each bit index, in RPO order.
    order: Vec<BasicBlockId>,
}

impl Positions {
    fn build(cfg: &ControlFlowGraph) -> Self {
        let mut index = vec![usize::MAX; cfg.block_count()];
        let mut order = Vec::new();
        for id in cfg.reverse_post_order() {
            index[id.0 as usize] = order.len();
            order.push(id);
        }
        Self { index, order }
    }

    fn of(&self, id: BasicBlockId) -> Option<usize> {
        self.index
            .get(id.0 as usize)
            .copied()
            .filter(|i| *i != usize::MAX)
    }
}

/// Fixed-point bitvector framework shared by dominance directions.
///
/// `successor_of` supplies predecessors of a node in the analysed
/// direction; intersection computes the meet.
fn iterate_bitvector(
    count: usize,
    order: &[usize],
    preds: &impl Fn(usize) -> Vec<usize>,
) -> Vec<Vec<u64>> {
    let words = count.div_ceil(WORD_BITS);
    let mut sets: Vec<Vec<u64>> = vec![vec![u64::MAX; words]; count];
    if let Some(&root) = order.first() {
        sets[root] = singleton(root, words);
    }
    let mut changed = true;
    while changed {
        changed = false;
        for &node in &order[1..] {
            let node_preds = preds(node);
            // meet over predecessor sets, then union the node itself.
            let mut acc: Option<Vec<u64>> = None;
            for p in node_preds {
                acc = Some(match acc {
                    None => sets[p].clone(),
                    Some(current) => current.iter().zip(&sets[p]).map(|(a, b)| a & b).collect(),
                });
            }
            let mut new = acc.unwrap_or_else(|| vec![u64::MAX; words]);
            new[node / WORD_BITS] |= 1u64 << (node % WORD_BITS);
            if new != sets[node] {
                sets[node] = new;
                changed = true;
            }
        }
    }
    sets
}

fn singleton(bit: usize, words: usize) -> Vec<u64> {
    let mut v = vec![0u64; words];
    v[bit / WORD_BITS] |= 1u64 << (bit % WORD_BITS);
    v
}

fn contains(set: &[u64], bit: usize) -> bool {
    set.get(bit / WORD_BITS)
        .is_some_and(|word| word & (1u64 << (bit % WORD_BITS)) != 0)
}

/// Dominator tree over the reachable subgraph (JRX-M3-004 §5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DominatorTree {
    /// Immediate dominator per reachable block; entry maps to `None`.
    #[serde(with = "serde_id_map")]
    idoms: BTreeMap<BasicBlockId, Option<BasicBlockId>>,
    /// Children in the dominator tree, ascending block order.
    #[serde(rename = "children", with = "serde_id_map_vec")]
    children_map: BTreeMap<BasicBlockId, Vec<BasicBlockId>>,
    /// Reachable blocks in RPO.
    #[serde(with = "serde_ids")]
    rpo: Vec<BasicBlockId>,
}

/// Dominance result: tree plus frontiers (JRX-M3-004 §12 unified model).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DominanceInfo {
    /// Dominator tree (all predecessor kinds).
    pub dominators: DominatorTree,
    /// Dominance frontier per block (normal edges only), sorted.
    #[serde(with = "serde_id_map_frontier")]
    pub frontier_normal: BTreeMap<BasicBlockId, Vec<BasicBlockId>>,
    /// Dominance frontier including exceptional edges, sorted.
    #[serde(with = "serde_id_map_frontier")]
    pub frontier_all: BTreeMap<BasicBlockId, Vec<BasicBlockId>>,
}

impl DominatorTree {
    /// Immediate dominator, when the block is reachable.
    pub fn idom(&self, id: BasicBlockId) -> Option<Option<BasicBlockId>> {
        self.idoms.get(&id).copied()
    }

    /// Tree children of a block, ascending.
    pub fn children(&self, id: BasicBlockId) -> &[BasicBlockId] {
        self.children_map.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Reachable blocks in reverse post order.
    pub fn rpo(&self) -> &[BasicBlockId] {
        &self.rpo
    }

    /// Whether `a` dominates `b` (reflexive).
    pub fn dominates(&self, a: BasicBlockId, b: BasicBlockId) -> bool {
        if a == b {
            return self.idoms.contains_key(&b);
        }
        self.ancestors(b).any(|ancestor| ancestor == a)
    }

    /// Whether `a` strictly dominates `b`.
    pub fn strictly_dominates(&self, a: BasicBlockId, b: BasicBlockId) -> bool {
        a != b && self.dominates(a, b)
    }

    fn ancestors(&self, b: BasicBlockId) -> impl Iterator<Item = BasicBlockId> {
        let mut current = self.idoms.get(&b).copied().flatten();
        std::iter::from_fn(move || {
            let at = current?;
            current = self.idoms.get(&at).copied().flatten();
            Some(at)
        })
    }

    /// All blocks dominated by `a` (including itself), ascending.
    pub fn dominated_by(&self, a: BasicBlockId) -> Vec<BasicBlockId> {
        let mut out: Vec<BasicBlockId> = self
            .idoms
            .keys()
            .copied()
            .filter(|&b| self.dominates(a, b))
            .collect();
        out.sort();
        out
    }
}

/// Compute dominators and dominance frontiers for a CFG
/// (JRX-M3-004 §10 iterative algorithm, Cooper–Harvey–Kennedy style
/// postorder scan on the reachable subgraph).
pub fn compute_dominance(cfg: &ControlFlowGraph) -> Result<DominanceInfo, AnalysisError> {
    let positions = Positions::build(cfg);
    let count = positions.order.len();
    if count == 0 {
        return Err(AnalysisError::InvariantViolation {
            detail: "cfg has no reachable blocks".to_string(),
        });
    }
    let entry = cfg.entry();
    let entry_pos = positions
        .of(entry)
        .ok_or_else(|| AnalysisError::InvariantViolation {
            detail: "entry block missing from RPO".to_string(),
        })?;

    // Predecessor bit lists over *all* edge kinds (handler soundness).
    let pred_bits: Vec<Vec<usize>> = positions
        .order
        .iter()
        .map(|&id| {
            let mut bits: Vec<usize> = cfg
                .all_predecessors(id)
                .into_iter()
                .filter_map(|p| positions.of(p))
                .collect();
            bits.sort_unstable();
            bits.dedup();
            bits
        })
        .collect();
    // Ensure the root has no predecessors in the iteration.
    let mut preds_mutable = pred_bits.clone();
    preds_mutable[entry_pos].clear();
    let bit_order: Vec<usize> = (0..count).collect();
    let sets = iterate_bitvector(count, &bit_order, &|node| preds_mutable[node].clone());

    // Immediate dominators: nearest strict dominator (largest dominated set).
    let mut idoms: BTreeMap<BasicBlockId, Option<BasicBlockId>> = BTreeMap::new();
    for (position, &block) in positions.order.iter().enumerate() {
        if block == entry {
            idoms.insert(block, None);
            continue;
        }
        let mut best: Option<(usize, BasicBlockId)> = None;
        for (candidate, &candidate_block) in positions.order.iter().enumerate() {
            if candidate == position {
                continue;
            }
            if !contains(&sets[position], candidate) {
                continue;
            }
            // Candidate dominates; the strict dominator with the largest
            // dominated set is the immediate dominator.
            let dominated_count = sets[candidate]
                .iter()
                .map(|word| word.count_ones() as usize)
                .sum::<usize>();
            match best {
                Some((best_count, best_block)) if best_count >= dominated_count => {
                    let _ = best_block;
                }
                _ => best = Some((dominated_count, candidate_block)),
            }
        }
        // Every reachable non-entry block has at least entry as a strict
        // dominator, so a candidate exists; defensive fallback to entry.
        let idom = best.map(|(_, block)| block).unwrap_or(entry);
        idoms.insert(block, Some(idom));
    }

    let mut children_map: BTreeMap<BasicBlockId, Vec<BasicBlockId>> = BTreeMap::new();
    for (&block, &parent) in &idoms {
        if let Some(parent) = parent {
            children_map.entry(parent).or_default().push(block);
        }
    }
    for children in children_map.values_mut() {
        children.sort();
    }

    let tree = DominatorTree {
        idoms,
        children_map,
        rpo: positions.order.clone(),
    };
    verify_dominator_tree(cfg, &tree)?;
    let frontier_normal = dominance_frontier(cfg, &tree, false);
    let frontier_all = dominance_frontier(cfg, &tree, true);
    Ok(DominanceInfo {
        dominators: tree,
        frontier_normal,
        frontier_all,
    })
}

/// Dominance frontier via the dominator tree walk (JRX-M3-004 §11).
pub fn dominance_frontier(
    cfg: &ControlFlowGraph,
    tree: &DominatorTree,
    include_exceptional: bool,
) -> BTreeMap<BasicBlockId, Vec<BasicBlockId>> {
    let mut frontier: BTreeMap<BasicBlockId, BTreeSet<BasicBlockId>> = BTreeMap::new();
    for id in tree.rpo() {
        let preds: Vec<BasicBlockId> = if include_exceptional {
            cfg.all_predecessors(*id)
        } else {
            cfg.normal_predecessors(*id)
        };
        if preds.len() < 2 {
            continue;
        }
        for p in preds {
            // Walk up the dominator tree from p, stopping at idom(b):
            // every visited node has b in its frontier (Cytron et al.).
            let stop = tree.idom(*id).flatten();
            let mut runner = Some(p);
            while let Some(node) = runner {
                if Some(node) == stop {
                    break;
                }
                frontier.entry(node).or_default().insert(*id);
                runner = tree.idom(node).flatten();
            }
        }
    }
    frontier
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect()
}

/// Structural validation of a computed dominator tree (JRX-M3-004 §15).
pub fn verify_dominator_tree(
    cfg: &ControlFlowGraph,
    tree: &DominatorTree,
) -> Result<(), AnalysisError> {
    for &block in tree.rpo() {
        let mut hops = 0usize;
        let mut current = tree.idom(block).flatten();
        while let Some(node) = current {
            if node == block && hops == 0 {
                return Err(AnalysisError::InvariantViolation {
                    detail: format!("block {} dominates itself as idom", block.0),
                });
            }
            hops += 1;
            if hops > tree.rpo().len() {
                return Err(AnalysisError::InvariantViolation {
                    detail: "idom chain does not terminate at entry".to_string(),
                });
            }
            current = tree.idom(node).flatten();
            if current == Some(block) {
                return Err(AnalysisError::InvariantViolation {
                    detail: format!("idom cycle at block {}", block.0),
                });
            }
        }
        if block != cfg.entry() && tree.idom(block).is_none() {
            return Err(AnalysisError::InvariantViolation {
                detail: format!("reachable block {} has no idom", block.0),
            });
        }
        if block == cfg.entry() && tree.idom(block).flatten().is_some() {
            return Err(AnalysisError::InvariantViolation {
                detail: "entry block must not have an idom".to_string(),
            });
        }
    }
    Ok(())
}

/// Post-dominance over normal edges from the virtual exit
/// (JRX-M3-004 §7/§8). Blocks that cannot reach the exit normally are
/// reported as not post-dominated (`Unknown` for those blocks); a
/// method without any normal-exiting reachable block yields an
/// outcome with status `Unknown` and no tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostDominatorTree {
    /// Immediate post-dominator per block; exit maps to `None`.
    #[serde(with = "serde_id_map")]
    idoms: BTreeMap<BasicBlockId, Option<BasicBlockId>>,
}

impl PostDominatorTree {
    /// Immediate post-dominator, when defined for the block.
    pub fn ipdom(&self, id: BasicBlockId) -> Option<Option<BasicBlockId>> {
        self.idoms.get(&id).copied()
    }

    /// Whether `a` post-dominates `b`.
    pub fn post_dominates(&self, a: BasicBlockId, b: BasicBlockId) -> bool {
        if a == b {
            return self.idoms.contains_key(&b);
        }
        let mut current = self.idoms.get(&b).copied().flatten();
        while let Some(node) = current {
            if node == a {
                return true;
            }
            current = self.idoms.get(&node).copied().flatten();
        }
        false
    }
}

/// Compute post-dominance; see [`PostDominatorTree`] semantics.
pub fn compute_post_dominance(cfg: &ControlFlowGraph) -> AnalysisOutcome<PostDominatorTree> {
    let context = AnalysisDiagnosticContext {
        stage: Some(AnalysisStage::Dominance),
        ..AnalysisDiagnosticContext::default()
    };
    let positions = Positions::build_reverse_exit_rooted(cfg);
    let count = positions.order.len();
    if count == 0 || !cfg.is_reachable(cfg.exit()) {
        return AnalysisOutcome::with_status(
            AnalysisStatus::Unknown,
            None,
            vec![context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_DOM_002,
                "no normal exit path: post-dominance undecidable",
            )],
            AnalysisStatistics::default(),
        );
    }
    let exit = cfg.exit();
    let pred_bits: Vec<Vec<usize>> = positions
        .order
        .iter()
        .map(|&id| {
            let mut bits: Vec<usize> = if id == exit {
                Vec::new()
            } else {
                cfg.normal_successors(id)
                    .into_iter()
                    .filter_map(|s| positions.of(s))
                    .collect()
            };
            bits.sort_unstable();
            bits.dedup();
            bits
        })
        .collect();
    let bit_order: Vec<usize> = (0..count).collect();
    let sets = iterate_bitvector(count, &bit_order, &|node| pred_bits[node].clone());

    let mut idoms: BTreeMap<BasicBlockId, Option<BasicBlockId>> = BTreeMap::new();
    for (position, &block) in positions.order.iter().enumerate() {
        if block == exit {
            idoms.insert(block, None);
            continue;
        }
        let mut best: Option<(usize, BasicBlockId)> = None;
        for (candidate, &candidate_block) in positions.order.iter().enumerate() {
            if candidate == position {
                continue;
            }
            if !contains(&sets[position], candidate) {
                continue;
            }
            let dominated_count = sets[candidate]
                .iter()
                .map(|word| word.count_ones() as usize)
                .sum::<usize>();
            match best {
                Some((best_count, _)) if best_count >= dominated_count => {}
                _ => best = Some((dominated_count, candidate_block)),
            }
        }
        if let Some((_, candidate)) = best {
            idoms.insert(block, Some(candidate));
        }
        // No candidate: block never post-dominated (cannot reach exit).
        // Left out of the tree: unknown for it.
    }
    let status = if idoms.len() == cfg.reachable_blocks().len() {
        AnalysisStatus::Complete
    } else {
        AnalysisStatus::Partial
    };
    let diagnostics = if status == AnalysisStatus::Partial {
        vec![context.diagnostic(
            DiagnosticSeverity::Warning,
            codes::ANL_DOM_002,
            "some blocks cannot reach the normal exit; post-dominance undefined for them",
        )]
    } else {
        Vec::new()
    };
    AnalysisOutcome::with_status(
        status,
        Some(PostDominatorTree { idoms }),
        diagnostics,
        AnalysisStatistics {
            blocks: positions.order.len() as u32,
            ..AnalysisStatistics::default()
        },
    )
}

impl Positions {
    /// RPO of the blocks that can reach the virtual exit over normal
    /// edges, exit-first ordering for reverse post-dominance iteration.
    fn build_reverse_exit_rooted(cfg: &ControlFlowGraph) -> Self {
        // Reverse-reachable set from exit along normal edges.
        let mut seen = vec![false; cfg.block_count()];
        let mut queue = std::collections::VecDeque::from([cfg.exit()]);
        seen[cfg.exit().0 as usize] = true;
        while let Some(id) = queue.pop_front() {
            for p in cfg.normal_predecessors(id) {
                if !seen[p.0 as usize] {
                    seen[p.0 as usize] = true;
                    queue.push_back(p);
                }
            }
        }
        // DFS on the reverse graph from exit, targets ascending; RPO.
        let mut index = vec![usize::MAX; cfg.block_count()];
        let mut order = Vec::new();
        let mut post = Vec::new();
        let mut visited = vec![false; cfg.block_count()];
        let mut stack = vec![(cfg.exit(), false)];
        visited[cfg.exit().0 as usize] = true;
        while let Some((id, expanded)) = stack.pop() {
            if expanded {
                post.push(id);
                continue;
            }
            stack.push((id, true));
            let mut preds: Vec<BasicBlockId> = cfg
                .normal_predecessors(id)
                .into_iter()
                .filter(|p| seen[p.0 as usize] && !visited[p.0 as usize])
                .collect();
            preds.sort_by_key(|p| cfg.block(*p).map_or(u32::MAX, |b| b.start_offset));
            preds.dedup();
            for p in preds {
                if !visited[p.0 as usize] {
                    visited[p.0 as usize] = true;
                    stack.push((p, false));
                }
            }
        }
        post.reverse();
        for (position, &block) in post.iter().enumerate() {
            index[block.0 as usize] = position;
            order.push(block);
        }
        Self { index, order }
    }
}

// Serde helpers mapping BasicBlockId keys/values through u32 for
// deterministic golden JSON shapes.
mod serde_id_map {
    use super::BasicBlockId;
    use serde::Serialize;
    use std::collections::BTreeMap;

    pub fn serialize<S: serde::Serializer>(
        map: &BTreeMap<BasicBlockId, Option<BasicBlockId>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let converted: BTreeMap<u32, Option<u32>> =
            map.iter().map(|(k, v)| (k.0, v.map(|b| b.0))).collect();
        converted.serialize(serializer)
    }
}

mod serde_id_map_frontier {
    use super::BasicBlockId;
    use serde::Serialize;
    use std::collections::BTreeMap;

    pub fn serialize<S: serde::Serializer>(
        map: &BTreeMap<BasicBlockId, Vec<BasicBlockId>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let converted: BTreeMap<u32, Vec<u32>> = map
            .iter()
            .map(|(k, v)| (k.0, v.iter().map(|b| b.0).collect()))
            .collect();
        converted.serialize(serializer)
    }
}

mod serde_id_map_vec {
    use super::BasicBlockId;
    use serde::Serialize;
    use std::collections::BTreeMap;

    pub fn serialize<S: serde::Serializer>(
        map: &BTreeMap<BasicBlockId, Vec<BasicBlockId>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let converted: BTreeMap<u32, Vec<u32>> = map
            .iter()
            .map(|(k, v)| (k.0, v.iter().map(|b| b.0).collect()))
            .collect();
        converted.serialize(serializer)
    }
}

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
    use crate::analysis::cfg::{BlockTerminator, EdgeKind, NormalEdgeKind, TerminatorKind};

    fn block(
        index: usize,
        start: u32,
        end: u32,
        kind: TerminatorKind,
    ) -> crate::analysis::cfg::BasicBlock {
        crate::analysis::cfg::BasicBlock {
            id: BasicBlockId(index as u32),
            kind: if index == 0 {
                crate::analysis::cfg::BlockKind::Entry
            } else if kind == TerminatorKind::Exit {
                crate::analysis::cfg::BlockKind::Exit
            } else {
                crate::analysis::cfg::BlockKind::Normal
            },
            start_offset: start,
            end_offset: end,
            instruction_range: (start, end),
            terminator: BlockTerminator {
                kind,
                instruction_offset: start,
                target: None,
                cases: Vec::new(),
            },
        }
    }

    fn ft(from: usize, to: usize) -> (BasicBlockId, BasicBlockId, EdgeKind) {
        (
            BasicBlockId(from as u32),
            BasicBlockId(to as u32),
            EdgeKind::Normal(NormalEdgeKind::FallThrough),
        )
    }

    fn br(from: usize, to: usize) -> (BasicBlockId, BasicBlockId, EdgeKind) {
        (
            BasicBlockId(from as u32),
            BasicBlockId(to as u32),
            EdgeKind::Normal(NormalEdgeKind::ConditionalBranch),
        )
    }

    /// if-then-else diamond: entry {b1, b2} -> merge -> exit.
    fn diamond() -> ControlFlowGraph {
        let blocks = vec![
            block(0, 0, 4, TerminatorKind::ConditionalBranch),
            block(1, 4, 8, TerminatorKind::FallThrough),
            block(2, 8, 12, TerminatorKind::FallThrough),
            block(3, 12, 16, TerminatorKind::Return),
            block(4, 16, 16, TerminatorKind::Exit),
        ];
        // Fix the kinds of blocks 1..3 (helper defaults).
        let blocks: Vec<_> = blocks
            .into_iter()
            .enumerate()
            .map(|(i, mut b)| {
                if i == 3 {
                    b.terminator.kind = TerminatorKind::Return;
                }
                b
            })
            .collect();
        ControlFlowGraph::assemble(
            blocks,
            vec![
                ft(0, 1),
                br(0, 2),
                ft(1, 3),
                ft(2, 3),
                (
                    BasicBlockId(3),
                    BasicBlockId(4),
                    EdgeKind::Normal(NormalEdgeKind::FallThrough),
                ),
            ],
            16,
        )
        .unwrap()
    }

    #[test]
    fn diamond_dominance_relations() {
        let cfg = diamond();
        let info = compute_dominance(&cfg).unwrap();
        let tree = &info.dominators;
        let entry = cfg.entry();
        for id in 0..5 {
            assert!(
                tree.dominates(entry, BasicBlockId(id)),
                "entry dominates {id}"
            );
        }
        assert!(tree.dominates(BasicBlockId(1), BasicBlockId(1)));
        assert!(!tree.dominates(BasicBlockId(1), BasicBlockId(2)));
        assert!(tree.dominates(BasicBlockId(3), BasicBlockId(4)));
        assert_eq!(tree.idom(BasicBlockId(1)), Some(Some(entry)));
        assert_eq!(tree.idom(BasicBlockId(2)), Some(Some(entry)));
        assert_eq!(tree.idom(BasicBlockId(3)), Some(Some(entry)));
        assert_eq!(tree.idom(BasicBlockId(4)), Some(Some(BasicBlockId(3))));
    }

    #[test]
    fn diamond_frontiers() {
        let cfg = diamond();
        let info = compute_dominance(&cfg).unwrap();
        // Classic: merge block is in the frontier of both arms.
        assert_eq!(
            info.frontier_normal.get(&BasicBlockId(1)),
            Some(&vec![BasicBlockId(3)])
        );
        assert_eq!(
            info.frontier_normal.get(&BasicBlockId(2)),
            Some(&vec![BasicBlockId(3)])
        );
        assert_eq!(info.frontier_normal.get(&BasicBlockId(0)), None);
    }

    #[test]
    fn loop_dominance_and_back_structure() {
        // entry -> cond {body, after}; body goto cond; after return exit
        let blocks = vec![
            block(0, 0, 4, TerminatorKind::FallThrough),
            block(1, 4, 8, TerminatorKind::ConditionalBranch),
            block(2, 8, 12, TerminatorKind::Goto),
            block(3, 12, 16, TerminatorKind::Return),
            block(4, 16, 16, TerminatorKind::Exit),
        ];
        let cfg = ControlFlowGraph::assemble(
            blocks,
            vec![
                ft(0, 1),
                br(1, 2),
                ft(1, 3),
                ft(2, 1),
                (
                    BasicBlockId(3),
                    BasicBlockId(4),
                    EdgeKind::Normal(NormalEdgeKind::FallThrough),
                ),
            ],
            16,
        )
        .unwrap();
        let info = compute_dominance(&cfg).unwrap();
        assert!(info.dominators.dominates(BasicBlockId(1), BasicBlockId(2)));
        assert!(info.dominators.dominates(BasicBlockId(1), BasicBlockId(1)));
        // body b2 dominates cond via the back edge cycle check.
        assert_eq!(
            info.dominators.idom(BasicBlockId(1)),
            Some(Some(cfg.entry()))
        );
        assert_eq!(
            info.dominators.idom(BasicBlockId(2)),
            Some(Some(BasicBlockId(1)))
        );
        assert_eq!(
            info.dominators.idom(BasicBlockId(3)),
            Some(Some(BasicBlockId(1)))
        );
        // Frontier of the loop body contains the cond block (back edge).
        assert_eq!(
            info.frontier_normal.get(&BasicBlockId(2)),
            Some(&vec![BasicBlockId(1)])
        );
    }

    #[test]
    fn handler_dominance_is_conservative() {
        // entry {then, handler}; then return; handler return.
        // Exceptional edge entry -> handler models guarded throw.
        let mut entry = block(0, 0, 4, TerminatorKind::ConditionalBranch);
        entry.terminator.target = Some(4);
        let then = block(1, 4, 8, TerminatorKind::Return);
        let mut handler = block(2, 8, 12, TerminatorKind::Return);
        handler.kind = crate::analysis::cfg::BlockKind::Handler;
        let exit = block(3, 12, 12, TerminatorKind::Exit);
        let cfg = ControlFlowGraph::assemble(
            vec![entry, then, handler, exit],
            vec![
                ft(0, 1),
                br(0, 2),
                (
                    BasicBlockId(1),
                    BasicBlockId(3),
                    EdgeKind::Normal(NormalEdgeKind::FallThrough),
                ),
                (
                    BasicBlockId(2),
                    BasicBlockId(3),
                    EdgeKind::Normal(NormalEdgeKind::FallThrough),
                ),
                (
                    BasicBlockId(0),
                    BasicBlockId(2),
                    EdgeKind::Exceptional(crate::analysis::cfg::ExceptionalEdgeInfo {
                        guard_start: 0,
                        guard_end: 4,
                        handler_index: 0,
                        catch_type: None,
                    }),
                ),
            ],
            12,
        )
        .unwrap();
        let info = compute_dominance(&cfg).unwrap();
        // Only entry dominates the handler; then does not (exception can
        // bypass it, and both edges reach the handler).
        assert!(info.dominators.dominates(cfg.entry(), BasicBlockId(2)));
        assert!(!info.dominators.dominates(BasicBlockId(1), BasicBlockId(2)));
        // The exceptional edge alone keeps the handler join conservative.
        assert_eq!(
            info.dominators.idom(BasicBlockId(2)),
            Some(Some(cfg.entry()))
        );
    }

    #[test]
    fn unreachable_blocks_are_excluded() {
        // entry -> exit; dead block 1 without predecessors.
        let blocks = vec![
            block(0, 0, 4, TerminatorKind::Return),
            block(1, 4, 8, TerminatorKind::Return),
            block(2, 8, 8, TerminatorKind::Exit),
        ];
        let cfg = ControlFlowGraph::assemble(
            blocks,
            vec![(
                BasicBlockId(0),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            )],
            8,
        )
        .unwrap();
        let info = compute_dominance(&cfg).unwrap();
        assert_eq!(info.dominators.rpo().len(), 2);
        assert!(info.dominators.idom(BasicBlockId(1)).is_none());
    }

    #[test]
    fn post_dominance_diamond() {
        let cfg = diamond();
        let outcome = compute_post_dominance(&cfg);
        assert_eq!(outcome.status, AnalysisStatus::Complete);
        let tree = outcome.result.unwrap();
        let exit = cfg.exit();
        assert!(tree.post_dominates(exit, cfg.entry()));
        assert!(!tree.post_dominates(BasicBlockId(1), BasicBlockId(2)));
        assert!(tree.post_dominates(BasicBlockId(3), BasicBlockId(0)));
        assert_eq!(tree.ipdom(cfg.entry()), Some(Some(BasicBlockId(3))));
    }

    #[test]
    fn post_dominance_unknown_without_normal_exit() {
        // Infinite loop: entry -> cond {body, cond}; body -> cond; no exit.
        let blocks = vec![
            block(0, 0, 4, TerminatorKind::ConditionalBranch),
            block(1, 4, 8, TerminatorKind::Goto),
            block(2, 8, 8, TerminatorKind::Exit),
        ];
        let cfg =
            ControlFlowGraph::assemble(blocks, vec![ft(0, 1), br(0, 1), ft(1, 0)], 8).unwrap();
        let outcome = compute_post_dominance(&cfg);
        assert_eq!(outcome.status, AnalysisStatus::Unknown);
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-DOM-002");
    }

    #[test]
    fn post_dominance_partial_for_non_exiting_blocks() {
        // entry -> loop (no way out) and entry -> return -> exit.
        // Loop blocks never reach exit: partial post-dominance.
        let blocks = vec![
            block(0, 0, 4, TerminatorKind::ConditionalBranch),
            block(1, 4, 8, TerminatorKind::Goto),
            block(2, 8, 12, TerminatorKind::Return),
            block(3, 12, 12, TerminatorKind::Exit),
        ];
        let cfg = ControlFlowGraph::assemble(
            blocks,
            vec![
                ft(0, 1),
                br(0, 2),
                ft(1, 1),
                (
                    BasicBlockId(2),
                    BasicBlockId(3),
                    EdgeKind::Normal(NormalEdgeKind::FallThrough),
                ),
            ],
            12,
        )
        .unwrap();
        let outcome = compute_post_dominance(&cfg);
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        let tree = outcome.result.unwrap();
        assert!(
            tree.ipdom(BasicBlockId(1)).is_none(),
            "loop block undefined"
        );
        assert!(tree.post_dominates(BasicBlockId(2), cfg.entry()));
    }

    #[test]
    fn verify_rejects_broken_tree() {
        let cfg = diamond();
        let mut info = compute_dominance(&cfg).unwrap();
        // Corrupt: make the entry dominated by block 1 (cycle).
        info.dominators
            .idoms
            .insert(cfg.entry(), Some(BasicBlockId(1)));
        let error = verify_dominator_tree(&cfg, &info.dominators).unwrap_err();
        assert_eq!(error.code(), "CV-ANL-CFG-002");
    }

    /// Oracle I: naive set-based dominance (full sets, fixed point in
    /// arbitrary representation, intersection over all predecessor
    /// kinds), independent of the bitvector implementation.
    fn naive_dominators(cfg: &ControlFlowGraph) -> BTreeMap<BasicBlockId, BTreeSet<BasicBlockId>> {
        let all: BTreeSet<BasicBlockId> = cfg.blocks().iter().map(|b| b.id).collect();
        let mut doms: BTreeMap<BasicBlockId, BTreeSet<BasicBlockId>> = BTreeMap::new();
        for &id in &all {
            doms.insert(
                id,
                if id == cfg.entry() {
                    BTreeSet::from([id])
                } else {
                    all.clone()
                },
            );
        }
        // Only reachable blocks converge; unreachable get the full set.
        let mut changed = true;
        while changed {
            changed = false;
            for &id in &all {
                if id == cfg.entry() {
                    continue;
                }
                if !cfg.is_reachable(id) {
                    continue;
                }
                let preds = cfg.all_predecessors(id);
                let mut intersection: Option<BTreeSet<BasicBlockId>> = None;
                for p in preds {
                    let set = doms[&p].clone();
                    intersection = Some(match intersection {
                        None => set,
                        Some(current) => current.intersection(&set).copied().collect(),
                    });
                }
                let mut next = intersection.unwrap_or_default();
                next.insert(id);
                if next != doms[&id] {
                    doms.insert(id, next);
                    changed = true;
                }
            }
        }
        doms
    }

    /// Deterministic pseudo-random well-formed CFGs (LCG, plan decision 10).
    fn random_cfgs(seed: u64, count: usize) -> Vec<ControlFlowGraph> {
        let mut state = seed;
        let next = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as usize
        };
        let mut next = next;
        let mut graphs = Vec::new();
        for _ in 0..count {
            let n = 3 + next() % 6; // real blocks; exit id is n
            let size = (n * 4) as u32;
            let exit_id = n;
            let mut blocks = Vec::new();
            let mut edges: Vec<(BasicBlockId, BasicBlockId, EdgeKind)> = Vec::new();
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
                let mut b = block(i, (i * 4) as u32, (i * 4 + 4) as u32, kind);
                b.terminator.kind = kind;
                blocks.push(b);
                match kind {
                    TerminatorKind::Return => {
                        edges.push(ft(i, exit_id));
                    }
                    TerminatorKind::ConditionalBranch => {
                        let t = if next() % 4 == 0 {
                            exit_id
                        } else {
                            1 + next() % n
                        };
                        edges.push(ft(i, i + 1));
                        edges.push(br(i, t));
                    }
                    TerminatorKind::Goto => {
                        let t = if next() % 4 == 0 {
                            exit_id
                        } else {
                            1 + next() % n
                        };
                        edges.push((
                            BasicBlockId(i as u32),
                            BasicBlockId(t as u32),
                            EdgeKind::Normal(NormalEdgeKind::Goto),
                        ));
                    }
                    _ => {
                        edges.push(ft(i, i + 1));
                    }
                }
            }
            blocks.push(block(n, size, size, TerminatorKind::Exit));
            let cfg = ControlFlowGraph::assemble(blocks, edges, size)
                .expect("generator must produce well-formed cfgs");
            graphs.push(cfg);
        }
        graphs
    }

    #[test]
    fn bitvector_matches_naive_sets_on_random_graphs() {
        let graphs = random_cfgs(0x5EED_2026, 60);
        assert_eq!(graphs.len(), 60);
        for cfg in &graphs {
            let info = compute_dominance(cfg).unwrap();
            let naive = naive_dominators(cfg);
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
                assert_eq!(expected, actual, "dominance sets differ for block {}", id.0);
            }
        }
    }
}
