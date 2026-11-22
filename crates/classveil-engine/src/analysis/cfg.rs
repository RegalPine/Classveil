//! Control flow graph and basic block model (JRX-M3-002).
//!
//! A CFG is bounded to a single method. Blocks carry their bytecode
//! leader offset, instruction range and terminator; edges are strictly
//! split into normal and exceptional kinds (frozen plan decision 6):
//! exceptional edges remember the guarded region, the exception table
//! entry and the catch type, so handler semantics are never flattened
//! into ordinary branches.
//!
//! The model is immutable after assembly: [`ControlFlowGraph::assemble`]
//! validates the JRX-M3-002 §10 invariants and computes determinism
//! (offset-ordered ids, stable adjacency, BFS reachability).

use serde::Serialize;

use crate::classfile::constant_pool::ConstantPoolIndex;

use super::error::AnalysisError;

/// Identifier of a basic block (dense, offset-ordered).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct BasicBlockId(pub u32);

/// Identifier of a control flow edge (dense, deterministic order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct EdgeId(pub u32);

/// Role of a basic block (JRX-M3-002 §4/§7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum BlockKind {
    /// The method entry block starting at offset 0.
    Entry,
    /// An ordinary block.
    Normal,
    /// An exception handler entry block (`handler_pc`).
    Handler,
    /// The virtual exit node (no bytecode, no outgoing edges).
    Exit,
}

/// Terminator class of a block (JRX-M3-002 §8, from M2 `ControlContract`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TerminatorKind {
    /// An `if*` branch: fall-through plus one conditional target.
    ConditionalBranch,
    /// A `goto`: single unconditional target.
    Goto,
    /// `tableswitch` / `lookupswitch`: default plus case targets.
    Switch,
    /// Any `*return`.
    Return,
    /// `athrow`.
    Throw,
    /// Code ends without an explicit terminator (truncated layout).
    FallThrough,
    /// Virtual exit node.
    Exit,
    /// Legacy subroutine instruction (jsr/jsr_w/ret): unsupported.
    Subroutine,
}

/// Terminator facts of one block, in bytecode-offset view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockTerminator {
    /// Terminator classification.
    pub kind: TerminatorKind,
    /// Offset of the terminating instruction.
    pub instruction_offset: u32,
    /// Primary target offset (branch/goto/switch default), when any.
    pub target: Option<u32>,
    /// Switch case target offsets in case-value order (may repeat).
    pub cases: Vec<u32>,
}

impl BlockTerminator {
    /// Whether control can leave the block normally without an explicit
    /// successor edge (fall-through possible for branches and switches).
    pub fn may_fall_through(&self) -> bool {
        matches!(
            self.kind,
            TerminatorKind::ConditionalBranch
                | TerminatorKind::Switch
                | TerminatorKind::FallThrough
        )
    }
}

/// Normal edge provenance (JRX-M3-002 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum NormalEdgeKind {
    /// Sequential execution into the next block.
    FallThrough,
    /// Taken `if*` branch.
    ConditionalBranch,
    /// `goto` target.
    Goto,
    /// Switch default target.
    SwitchDefault,
    /// Switch case target.
    SwitchCase,
}

/// Exceptional edge provenance: the guarded region and the exact
/// exception table entry that produced this edge (JRX-M3-003 §9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ExceptionalEdgeInfo {
    /// Inclusive start of the protected region.
    pub guard_start: u32,
    /// Exclusive end of the protected region.
    pub guard_end: u32,
    /// Index into the Code attribute exception table (file order).
    pub handler_index: u32,
    /// Catch type class index; `None` (catch_type 0) catches Throwable.
    pub catch_type: Option<ConstantPoolIndex>,
}

/// Edge discriminant: normal versus exceptional (never conflated).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EdgeKind {
    /// Normal control transfer.
    Normal(NormalEdgeKind),
    /// Exceptional transfer into a handler.
    Exceptional(ExceptionalEdgeInfo),
}

impl EdgeKind {
    /// Whether this is an exceptional edge.
    pub fn is_exceptional(&self) -> bool {
        matches!(self, Self::Exceptional(_))
    }
}

/// One directed control flow edge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlFlowEdge {
    /// Dense edge id.
    pub id: EdgeId,
    /// Source block.
    pub source: BasicBlockId,
    /// Target block.
    pub target: BasicBlockId,
    /// Edge provenance.
    pub kind: EdgeKind,
}

/// One basic block: a maximal straight-line instruction sequence with a
/// single leader and a single terminator (JRX-M3-002 §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BasicBlock {
    /// Dense block id (index in the graph).
    pub id: BasicBlockId,
    /// Block role.
    pub kind: BlockKind,
    /// Leader offset within Code; for the virtual exit this equals the
    /// code length.
    pub start_offset: u32,
    /// Exclusive end offset; equals `start_offset` for the virtual exit.
    pub end_offset: u32,
    /// Instruction index range `[start, end)` into the decoded stream.
    pub instruction_range: (u32, u32),
    /// Terminator facts.
    pub terminator: BlockTerminator,
}

impl BasicBlock {
    /// Whether the block holds no instructions (virtual exit only).
    pub fn is_empty(&self) -> bool {
        self.instruction_range.0 >= self.instruction_range.1
    }

    /// Number of instructions in the block.
    pub fn instruction_count(&self) -> u32 {
        self.instruction_range
            .1
            .saturating_sub(self.instruction_range.0)
    }
}

/// Immutable method-level control flow graph (JRX-M3-002 §9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlFlowGraph {
    /// Blocks ordered by start offset; the block id is the index.
    blocks: Vec<BasicBlock>,
    /// Edges in deterministic order (source, kind, target); the edge id
    /// is the index.
    edges: Vec<ControlFlowEdge>,
    /// Per-block successor edge ids (edge id order).
    succ: Vec<Vec<EdgeId>>,
    /// Per-block predecessor edge ids (edge id order).
    pred: Vec<Vec<EdgeId>>,
    /// Per-block reachability from entry over all edge kinds.
    reachable: Vec<bool>,
    entry: BasicBlockId,
    exit: BasicBlockId,
    code_length: u32,
}

/// Assembled block input for [`ControlFlowGraph::assemble`].
#[derive(Debug, Clone)]
struct RawEdge {
    source: BasicBlockId,
    target: BasicBlockId,
    kind: EdgeKind,
}

impl ControlFlowGraph {
    /// Validates invariants, builds adjacency and reachability.
    ///
    /// Blocks must already be sorted by `start_offset` with ids equal to
    /// indices, ending with the virtual exit block. Any violated
    /// invariant returns [`AnalysisError::InvariantViolation`] rather
    /// than silently repairing the input (JRX-M3-002 §10).
    pub fn assemble(
        blocks: Vec<BasicBlock>,
        edges: Vec<(BasicBlockId, BasicBlockId, EdgeKind)>,
        code_length: u32,
    ) -> Result<Self, AnalysisError> {
        let raw_edges: Vec<RawEdge> = edges
            .into_iter()
            .map(|(source, target, kind)| RawEdge {
                source,
                target,
                kind,
            })
            .collect();
        let exit = BasicBlockId(blocks.len().saturating_sub(1) as u32);
        let mut graph = Self {
            blocks,
            edges: Vec::new(),
            succ: Vec::new(),
            pred: Vec::new(),
            reachable: Vec::new(),
            entry: BasicBlockId(0),
            exit,
            code_length,
        };
        graph.validate_shape()?;
        graph.edges = raw_edges
            .into_iter()
            .enumerate()
            .map(|(id, raw)| ControlFlowEdge {
                id: EdgeId(id as u32),
                source: raw.source,
                target: raw.target,
                kind: raw.kind,
            })
            .collect();
        let count = graph.blocks.len();
        graph.succ = vec![Vec::new(); count];
        graph.pred = vec![Vec::new(); count];
        for edge in &graph.edges {
            graph.succ[edge.source.0 as usize].push(edge.id);
            graph.pred[edge.target.0 as usize].push(edge.id);
        }
        graph.reachable = graph.compute_reachable();
        graph.validate_invariants()?;
        Ok(graph)
    }

    fn validate_shape(&self) -> Result<(), AnalysisError> {
        if self.blocks.is_empty() {
            return Err(AnalysisError::InvariantViolation {
                detail: "cfg has no blocks".to_string(),
            });
        }
        for (index, block) in self.blocks.iter().enumerate() {
            if block.id != BasicBlockId(index as u32) {
                return Err(AnalysisError::InvariantViolation {
                    detail: format!("block id {} does not match its index {index}", block.id.0),
                });
            }
        }
        Ok(())
    }

    /// JRX-M3-002 §10 invariant set.
    fn validate_invariants(&self) -> Result<(), AnalysisError> {
        let violation = |detail: String| AnalysisError::InvariantViolation { detail };
        let last = self.blocks.len() - 1;
        // Entry first, virtual exit last.
        if self.blocks[0].kind != BlockKind::Entry || self.blocks[0].start_offset != 0 {
            return Err(violation(
                "first block must be the entry at offset 0".to_string(),
            ));
        }
        let exit = &self.blocks[last];
        if exit.kind != BlockKind::Exit {
            return Err(violation("last block must be the virtual exit".to_string()));
        }
        if exit.start_offset != self.code_length || exit.end_offset != self.code_length {
            return Err(violation(
                "virtual exit must sit at the code length".to_string(),
            ));
        }
        if !self.succ_of(exit.id).is_empty() {
            return Err(violation(
                "virtual exit must have no successors".to_string(),
            ));
        }
        // Note: the entry may legitimately have predecessors — bytecode
        // loops commonly jump back to offset 0 (JRX-M3-002 §10 requires
        // edge self-consistency and coverage, not entry indegree zero).
        // Disjoint contiguous ranges covering [0, code_length).
        let mut cursor = 0u32;
        for block in &self.blocks[..last] {
            if block.start_offset != cursor {
                return Err(violation(format!(
                    "block@{} does not continue coverage from {cursor}",
                    block.start_offset
                )));
            }
            if block.end_offset <= block.start_offset {
                return Err(violation(format!(
                    "block@{} has empty real range",
                    block.start_offset
                )));
            }
            if block.end_offset > self.code_length {
                return Err(violation(format!(
                    "block@{} exceeds code length {}",
                    block.start_offset, self.code_length
                )));
            }
            if block.kind == BlockKind::Exit {
                return Err(violation("only the final block may be Exit".to_string()));
            }
            cursor = block.end_offset;
        }
        if cursor != self.code_length {
            return Err(violation(
                "real blocks do not cover the whole code".to_string(),
            ));
        }
        // Edge endpoints and terminator consistency for reachable blocks.
        let mut seen = std::collections::BTreeSet::new();
        for edge in &self.edges {
            let source = edge.source.0 as usize;
            let target = edge.target.0 as usize;
            if source >= self.blocks.len() || target >= self.blocks.len() {
                return Err(violation(format!(
                    "edge {source}->{target} references an unknown block"
                )));
            }
            if target == self.blocks.len() - 1 && !matches!(edge.kind, EdgeKind::Normal(_)) {
                return Err(violation(
                    "exceptional edges must not target the virtual exit".to_string(),
                ));
            }
            let key = (
                source,
                target,
                match edge.kind {
                    EdgeKind::Normal(kind) => (0u8, kind as u32),
                    EdgeKind::Exceptional(info) => (1u8, info.handler_index),
                },
            );
            if !seen.insert(key) {
                return Err(violation(format!(
                    "duplicate edge {}->{} of the same kind",
                    edge.source.0, edge.target.0
                )));
            }
        }
        for block in &self.blocks[..last] {
            if !self.reachable[block.id.0 as usize] {
                continue;
            }
            let normal_successors: Vec<&ControlFlowEdge> = self
                .succ_of(block.id)
                .iter()
                .filter_map(|id| self.edge(*id))
                .filter(|edge| matches!(edge.kind, EdgeKind::Normal(_)))
                .collect();
            match block.terminator.kind {
                TerminatorKind::Return => {
                    // A return may only hand control to the virtual exit.
                    if normal_successors
                        .iter()
                        .any(|edge| edge.target != self.exit)
                    {
                        return Err(violation(format!(
                            "block@{} return must target only the virtual exit",
                            block.start_offset
                        )));
                    }
                }
                TerminatorKind::Throw => {
                    if !normal_successors.is_empty() {
                        return Err(violation(format!(
                            "block@{} athrow has normal successors",
                            block.start_offset
                        )));
                    }
                }
                TerminatorKind::Exit | TerminatorKind::Subroutine => {
                    return Err(violation(format!(
                        "block@{} carries role {:?} as a real terminator",
                        block.start_offset, block.terminator.kind
                    )));
                }
                TerminatorKind::Goto => {
                    if normal_successors.len() != 1 {
                        return Err(violation(format!(
                            "block@{} goto must have exactly one normal successor",
                            block.start_offset
                        )));
                    }
                }
                TerminatorKind::ConditionalBranch => {
                    if normal_successors.len() != 2 {
                        return Err(violation(format!(
                            "block@{} conditional branch must have two normal successors",
                            block.start_offset
                        )));
                    }
                }
                TerminatorKind::Switch | TerminatorKind::FallThrough => {
                    if normal_successors.is_empty() {
                        return Err(violation(format!(
                            "block@{} switch/fall-through needs at least one successor",
                            block.start_offset
                        )));
                    }
                }
            }
            // Handler blocks must be entered by an exceptional edge.
            if block.kind == BlockKind::Handler
                && !self
                    .pred_of(block.id)
                    .iter()
                    .filter_map(|id| self.edge(*id))
                    .any(|edge| edge.kind.is_exceptional())
            {
                return Err(violation(format!(
                    "handler block@{} has no exceptional predecessor",
                    block.start_offset
                )));
            }
        }
        Ok(())
    }

    fn compute_reachable(&self) -> Vec<bool> {
        let mut reachable = vec![false; self.blocks.len()];
        let mut queue = std::collections::VecDeque::from([self.entry]);
        reachable[self.entry.0 as usize] = true;
        while let Some(id) = queue.pop_front() {
            for edge_id in &self.succ[id.0 as usize] {
                let edge = &self.edges[edge_id.0 as usize];
                if !reachable[edge.target.0 as usize] {
                    reachable[edge.target.0 as usize] = true;
                    queue.push_back(edge.target);
                }
            }
        }
        reachable
    }

    /// Entry block id.
    pub fn entry(&self) -> BasicBlockId {
        self.entry
    }

    /// Virtual exit block id.
    pub fn exit(&self) -> BasicBlockId {
        self.exit
    }

    /// Declared Code length.
    pub fn code_length(&self) -> u32 {
        self.code_length
    }

    /// All blocks, offset-ordered.
    pub fn blocks(&self) -> &[BasicBlock] {
        &self.blocks
    }

    /// Block by id.
    pub fn block(&self, id: BasicBlockId) -> Option<&BasicBlock> {
        self.blocks.get(id.0 as usize)
    }

    /// The block whose `[start, end)` contains `offset` (exit excluded).
    pub fn block_at_offset(&self, offset: u32) -> Option<BasicBlockId> {
        let real = self.blocks.len() - 1;
        let index = match self.blocks[..real].binary_search_by_key(&offset, |b| b.start_offset) {
            Ok(index) => index,
            Err(0) => return None,
            Err(index) => index - 1,
        };
        let block = &self.blocks[index];
        if offset < block.end_offset {
            Some(block.id)
        } else {
            None
        }
    }

    /// All edges, deterministically ordered.
    pub fn edges(&self) -> &[ControlFlowEdge] {
        &self.edges
    }

    /// Edge by id.
    pub fn edge(&self, id: EdgeId) -> Option<&ControlFlowEdge> {
        self.edges.get(id.0 as usize)
    }

    /// Outgoing edge ids (stable order).
    pub fn succ_of(&self, id: BasicBlockId) -> &[EdgeId] {
        &self.succ[id.0 as usize]
    }

    /// Incoming edge ids (stable order).
    pub fn pred_of(&self, id: BasicBlockId) -> &[EdgeId] {
        &self.pred[id.0 as usize]
    }

    /// Normal successors, edge order.
    pub fn normal_successors(&self, id: BasicBlockId) -> Vec<BasicBlockId> {
        self.successors_filtered(id, false)
    }

    /// Exceptional successors (handler entries), edge order.
    pub fn exceptional_successors(&self, id: BasicBlockId) -> Vec<BasicBlockId> {
        self.successors_filtered(id, true)
    }

    fn successors_filtered(&self, id: BasicBlockId, exceptional: bool) -> Vec<BasicBlockId> {
        self.succ_of(id)
            .iter()
            .filter_map(|edge_id| self.edge(*edge_id))
            .filter(|edge| edge.kind.is_exceptional() == exceptional)
            .map(|edge| edge.target)
            .collect()
    }

    /// Normal predecessors, edge order.
    pub fn normal_predecessors(&self, id: BasicBlockId) -> Vec<BasicBlockId> {
        self.predecessors_filtered(id, false)
    }

    /// Exceptional predecessors (guarded blocks), edge order.
    pub fn exceptional_predecessors(&self, id: BasicBlockId) -> Vec<BasicBlockId> {
        self.predecessors_filtered(id, true)
    }

    fn predecessors_filtered(&self, id: BasicBlockId, exceptional: bool) -> Vec<BasicBlockId> {
        self.pred_of(id)
            .iter()
            .filter_map(|edge_id| self.edge(*edge_id))
            .filter(|edge| edge.kind.is_exceptional() == exceptional)
            .map(|edge| edge.source)
            .collect()
    }

    /// Reachable predecessors (either kind), edge order.
    pub fn all_predecessors(&self, id: BasicBlockId) -> Vec<BasicBlockId> {
        self.pred_of(id)
            .iter()
            .filter_map(|edge_id| self.edge(*edge_id))
            .map(|edge| edge.source)
            .collect()
    }

    /// Reachable successors (either kind), edge order.
    pub fn all_successors(&self, id: BasicBlockId) -> Vec<BasicBlockId> {
        self.succ_of(id)
            .iter()
            .filter_map(|edge_id| self.edge(*edge_id))
            .map(|edge| edge.target)
            .collect()
    }

    /// Whether the block is reachable from entry (exit included).
    pub fn is_reachable(&self, id: BasicBlockId) -> bool {
        self.reachable.get(id.0 as usize).copied().unwrap_or(false)
    }

    /// Reachable blocks in offset order.
    pub fn reachable_blocks(&self) -> Vec<BasicBlockId> {
        self.blocks
            .iter()
            .zip(&self.reachable)
            .filter(|(_, reachable)| **reachable)
            .map(|(block, _)| block.id)
            .collect()
    }

    /// Handler entry blocks in offset order.
    pub fn handler_blocks(&self) -> Vec<BasicBlockId> {
        self.blocks
            .iter()
            .filter(|block| block.kind == BlockKind::Handler)
            .map(|block| block.id)
            .collect()
    }

    /// Whether any block in the graph carries a legacy subroutine
    /// terminator (drives the whole-graph Unsupported decision).
    pub fn has_subroutine(&self) -> bool {
        self.blocks
            .iter()
            .any(|block| block.terminator.kind == TerminatorKind::Subroutine)
    }

    /// Graph block count (including the virtual exit).
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Graph edge count.
    pub fn edge_count(&self) -> usize {
        self.edges.len()
    }
}

/// Deterministic BFS reachability over a raw block/edge set is part of
/// assembly; standalone helpers live here for downstream stages.
impl ControlFlowGraph {
    /// Reverse post order of reachable blocks starting at entry,
    /// successors visited in ascending target offset (JRX-M3-002 §11).
    pub fn reverse_post_order(&self) -> Vec<BasicBlockId> {
        let mut post = Vec::with_capacity(self.blocks.len());
        let mut seen = vec![false; self.blocks.len()];
        let mut stack = vec![(self.entry, false)];
        // Iterative DFS: push children sorted by target offset.
        seen[self.entry.0 as usize] = true;
        while let Some((id, expanded)) = stack.pop() {
            if expanded {
                post.push(id);
                continue;
            }
            stack.push((id, true));
            let mut successors: Vec<BasicBlockId> = self
                .succ_of(id)
                .iter()
                .filter_map(|edge_id| self.edge(*edge_id))
                .map(|edge| edge.target)
                .collect();
            successors
                .sort_by_key(|target| self.block(*target).map_or(u32::MAX, |b| b.start_offset));
            successors.dedup();
            for target in successors {
                if !seen[target.0 as usize] {
                    seen[target.0 as usize] = true;
                    stack.push((target, false));
                }
            }
        }
        post.reverse();
        post
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(
        index: usize,
        kind: BlockKind,
        start: u32,
        end: u32,
        terminator: TerminatorKind,
    ) -> BasicBlock {
        BasicBlock {
            id: BasicBlockId(index as u32),
            kind,
            start_offset: start,
            end_offset: end,
            instruction_range: (start, end),
            terminator: BlockTerminator {
                kind: terminator,
                instruction_offset: start,
                target: None,
                cases: Vec::new(),
            },
        }
    }

    /// entry(0..4) --cond--> b1(4..8), exit(8); b1 return -> exit.
    fn diamond() -> ControlFlowGraph {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::ConditionalBranch);
        let mut left = block(1, BlockKind::Normal, 4, 8, TerminatorKind::Return);
        left.terminator.instruction_offset = 4;
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::ConditionalBranch),
            ),
            (
                BasicBlockId(0),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
            (
                BasicBlockId(1),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        ControlFlowGraph::assemble(vec![entry, left, exit], edges, 8).unwrap()
    }

    #[test]
    fn valid_graph_assembles_with_reachability() {
        let graph = diamond();
        assert_eq!(graph.block_count(), 3);
        assert_eq!(graph.edge_count(), 3);
        assert!(graph.is_reachable(BasicBlockId(2)));
        let order = graph.reverse_post_order();
        assert_eq!(order[0], graph.entry());
        assert_eq!(*order.last().unwrap(), graph.exit());
    }

    #[test]
    fn back_edge_to_entry_is_a_legal_loop() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::ConditionalBranch);
        let other = block(1, BlockKind::Normal, 4, 8, TerminatorKind::Goto);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![
            (
                BasicBlockId(1),
                BasicBlockId(0),
                EdgeKind::Normal(NormalEdgeKind::Goto),
            ),
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::ConditionalBranch),
            ),
            (
                BasicBlockId(0),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        let graph = ControlFlowGraph::assemble(vec![entry, other, exit], edges, 8).unwrap();
        assert_eq!(graph.pred_of(BasicBlockId(0)).len(), 1);
        assert!(graph.is_reachable(BasicBlockId(1)));
        assert!(graph.is_reachable(graph.exit()));
    }

    #[test]
    fn gap_in_coverage_is_rejected() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::Return);
        let mut hole = block(1, BlockKind::Normal, 6, 8, TerminatorKind::Return);
        hole.instruction_range = (6, 8);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![
            (
                BasicBlockId(0),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
            (
                BasicBlockId(1),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        let error = ControlFlowGraph::assemble(vec![entry, hole, exit], edges, 8).unwrap_err();
        assert!(matches!(error, AnalysisError::InvariantViolation { .. }));
    }

    #[test]
    fn return_with_normal_successor_is_rejected() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::Return);
        let other = block(1, BlockKind::Normal, 4, 8, TerminatorKind::Return);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
            (
                BasicBlockId(1),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        let error = ControlFlowGraph::assemble(vec![entry, other, exit], edges, 8).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("return must target only the virtual exit")
        );
    }

    #[test]
    fn duplicate_edges_are_rejected() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::ConditionalBranch);
        let b1 = block(1, BlockKind::Normal, 4, 8, TerminatorKind::Return);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::ConditionalBranch),
            ),
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::ConditionalBranch),
            ),
            (
                BasicBlockId(1),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        let error = ControlFlowGraph::assemble(vec![entry, b1, exit], edges, 8).unwrap_err();
        assert!(error.to_string().contains("duplicate edge"));
    }

    #[test]
    fn handler_requires_exceptional_predecessor() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::Goto);
        let handler = block(1, BlockKind::Handler, 4, 8, TerminatorKind::Return);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::Goto),
            ),
            (
                BasicBlockId(1),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        let error = ControlFlowGraph::assemble(vec![entry, handler, exit], edges, 8).unwrap_err();
        assert!(error.to_string().contains("no exceptional predecessor"));
    }

    #[test]
    fn block_at_offset_finds_containing_block() {
        let graph = diamond();
        assert_eq!(graph.block_at_offset(0), Some(BasicBlockId(0)));
        assert_eq!(graph.block_at_offset(6), Some(BasicBlockId(1)));
        assert_eq!(graph.block_at_offset(8), None);
        let empty = block(0, BlockKind::Entry, 0, 4, TerminatorKind::Return);
        let exit_only = block(1, BlockKind::Exit, 4, 4, TerminatorKind::Exit);
        let graph = ControlFlowGraph::assemble(
            vec![empty, exit_only],
            vec![(
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            )],
            4,
        )
        .unwrap();
        assert_eq!(graph.block_at_offset(2), Some(BasicBlockId(0)));
    }

    #[test]
    fn exceptional_edges_keep_region_provenance() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::Return);
        let handler = block(1, BlockKind::Handler, 4, 8, TerminatorKind::Return);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let info = ExceptionalEdgeInfo {
            guard_start: 0,
            guard_end: 4,
            handler_index: 0,
            catch_type: None,
        };
        let edges = vec![
            (
                BasicBlockId(0),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
            (
                BasicBlockId(0),
                BasicBlockId(1),
                EdgeKind::Exceptional(info),
            ),
            (
                BasicBlockId(1),
                BasicBlockId(2),
                EdgeKind::Normal(NormalEdgeKind::FallThrough),
            ),
        ];
        let graph = ControlFlowGraph::assemble(vec![entry, handler, exit], edges, 8).unwrap();
        assert_eq!(
            graph.exceptional_successors(BasicBlockId(0)),
            vec![BasicBlockId(1)]
        );
        assert_eq!(graph.normal_predecessors(BasicBlockId(1)), vec![]);
        assert_eq!(
            graph.exceptional_predecessors(BasicBlockId(1)),
            vec![BasicBlockId(0)]
        );
        assert_eq!(graph.handler_blocks(), vec![BasicBlockId(1)]);
    }

    #[test]
    fn subroutine_flag_detected() {
        let graph = diamond();
        assert!(!graph.has_subroutine());
    }

    #[test]
    fn unreachable_block_is_marked() {
        let entry = block(0, BlockKind::Entry, 0, 4, TerminatorKind::Return);
        let dead = block(1, BlockKind::Normal, 4, 8, TerminatorKind::Return);
        let exit = block(2, BlockKind::Exit, 8, 8, TerminatorKind::Exit);
        let edges = vec![(
            BasicBlockId(0),
            BasicBlockId(2),
            EdgeKind::Normal(NormalEdgeKind::FallThrough),
        )];
        let graph = ControlFlowGraph::assemble(vec![entry, dead, exit], edges, 8).unwrap();
        assert!(!graph.is_reachable(BasicBlockId(1)));
        assert_eq!(
            graph.reachable_blocks(),
            vec![BasicBlockId(0), BasicBlockId(2)]
        );
    }
}
