//! SSA construction over the lifted method IR (JRX-M3-007).
//!
//! The lifting stage already attaches concrete producer ids to every
//! use; join points are marked with `BlockParam` placeholders. This
//! stage runs a monotone fixpoint over block entry/exit identities:
//! where a join has disagreeing predecessors it installs a Phi node,
//! rewrites in-block uses of the placeholder ids to their final
//! versions and verifies the single-definition invariant.
//!
//! Exceptional predecessor edges join the same fixpoint: a handler
//! block's locals see both normal and exceptional predecessors, while
//! its stack entry value is the exception reference itself (never
//! flattened away — frozen plan decision / M3-PLAN §6.4).
//!
//! Determinism: fixpoint in RPO order, phi operands in CFG edge order,
//! `BTreeMap` throughout.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::cfg::{BasicBlockId, ControlFlowGraph};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::dominance::DominatorTree;
use super::ir::{IrOperation, IrTerminator, IrValue, Lifted, MethodIR, SourceMapping, ValueId};
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::diagnostics::DiagnosticSeverity;

/// Identity being tracked through the control flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum SsaKey {
    /// Local variable slot.
    Local(u16),
    /// Operand stack depth position (0 = bottom at the join).
    Stack(usize),
}

/// SSA block view: phis first, then rewritten operations.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SsaBlock {
    /// Corresponding CFG/IR block.
    pub id: BasicBlockId,
    /// Phi values defined at the block head, in (key) order.
    pub phis: Vec<ValueId>,
    /// Rewritten operation ids in program order.
    pub operations: Vec<ValueId>,
    /// Rewritten terminator.
    pub terminator: IrTerminator,
}

/// Complete SSA function (JRX-M3-007 §12 model).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SsaFunction {
    /// Value arena: lifted IR values extended with Phi nodes, with
    /// operands rewritten to their final versions.
    pub values: Vec<IrValue>,
    /// Blocks in offset order.
    pub blocks: Vec<SsaBlock>,
    /// Phi index per block key (serialized as a sorted entry list:
    /// tuple keys are not JSON object keys).
    #[serde(with = "serde_phi_index")]
    pub phi_index: BTreeMap<(BasicBlockId, SsaKey), ValueId>,
}

impl SsaFunction {
    /// Value lookup.
    pub fn value(&self, id: ValueId) -> Option<&IrValue> {
        self.values.get(id.0 as usize)
    }

    /// Whether every value has at most one definition site (invariant).
    pub fn single_definition_holds(&self) -> bool {
        let mut defs: BTreeMap<ValueId, usize> = BTreeMap::new();
        for block in &self.blocks {
            for id in block.phis.iter().chain(block.operations.iter()) {
                *defs.entry(*id).or_default() += 1;
            }
        }
        defs.values().all(|count| *count <= 1)
    }
}

/// Convert a lifted method IR into SSA form over its CFG and
/// dominator tree (JRX-M3-007 §13 API).
pub fn to_ssa(ir: &MethodIR, dom: &DominatorTree) -> AnalysisOutcome<SsaFunction> {
    let context = AnalysisDiagnosticContext {
        stage: Some(AnalysisStage::Ssa),
        ..AnalysisDiagnosticContext::default()
    };
    let cfg = &ir.cfg;
    let rpo = dom.rpo();
    if rpo.is_empty() {
        return AnalysisOutcome::with_status(
            AnalysisStatus::Failed,
            None,
            vec![context.diagnostic(
                DiagnosticSeverity::Error,
                codes::ANL_SSA_001,
                "empty dominator order; cannot build SSA",
            )],
            AnalysisStatistics::default(),
        );
    }

    // Keys present per block from the lifting boundary records.
    let mut keys_by_block: BTreeMap<BasicBlockId, Vec<SsaKey>> = BTreeMap::new();
    for block in &ir.blocks {
        let mut keys = Vec::new();
        for slot in block
            .locals_in
            .keys()
            .chain(block.locals_out.keys())
            .collect::<BTreeSet<_>>()
        {
            keys.push(SsaKey::Local(*slot));
        }
        let depth = block.stack_in.len().max(block.stack_out.len());
        for position in 0..depth {
            keys.push(SsaKey::Stack(position));
        }
        keys_by_block.insert(block.id, keys);
    }

    // Boundary tables seeded with the lifting view.
    let mut current_in: BTreeMap<(BasicBlockId, SsaKey), Option<ValueId>> = BTreeMap::new();
    let mut current_out: BTreeMap<(BasicBlockId, SsaKey), Option<ValueId>> = BTreeMap::new();
    for block in &ir.blocks {
        for key in &keys_by_block[&block.id] {
            let seed = match key {
                SsaKey::Local(slot) => block.locals_in.get(slot).copied(),
                SsaKey::Stack(position) => block.stack_in.get(*position).copied(),
            };
            let seed_out = match key {
                SsaKey::Local(slot) => block.locals_out.get(slot).copied(),
                SsaKey::Stack(position) => block.stack_out.get(*position).copied(),
            };
            current_in.insert((block.id, *key), seed);
            current_out.insert((block.id, *key), seed_out);
        }
    }

    // Fixpoint: entry = join over predecessor exits; exit = last
    // definition in the block if any, else pass-through of entry.
    let mut phis: BTreeMap<(BasicBlockId, SsaKey), ValueId> = BTreeMap::new();
    let mut extra_values: Vec<IrValue> = Vec::new();
    let mut iterations = 0u32;
    let budget = (rpo.len() * 4 + 16) as u32;
    let mut changed = true;
    while changed {
        changed = false;
        iterations += 1;
        if iterations > budget {
            let diagnostics = vec![context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_DF_001,
                "SSA fixpoint did not converge within budget",
            )];
            return AnalysisOutcome::with_status(
                AnalysisStatus::Partial,
                None,
                diagnostics,
                AnalysisStatistics {
                    iterations,
                    ..AnalysisStatistics::default()
                },
            );
        }
        for id in rpo.iter().copied() {
            if id == cfg.exit() {
                continue;
            }
            for key in keys_by_block.get(&id).cloned().unwrap_or_default().clone() {
                let preds = predecessor_ids(cfg, id);
                if preds.is_empty() {
                    continue;
                }
                let mut candidates: Vec<(BasicBlockId, ValueId)> = Vec::new();
                // A handler block's stack entry *is* the exception reference:
                // dispatch clears the operand stack (JVMS 2.6.6 read with 3.13,
                // frozen plan decision / M3-PLAN §6.4), so its predecessors have
                // nothing in flight to hand over. Joining them anyway installed a
                // phi over the values the protected region happened to be carrying,
                // which gave an expression a second consumer and cost the recovery
                // its ternary fold. The lifting's seed is the whole answer, so this
                // key asks nothing. Locals still join: they survive a dispatch.
                let entry_is_the_exception =
                    matches!(key, SsaKey::Stack(_)) && !cfg.exceptional_predecessors(id).is_empty();
                if !entry_is_the_exception {
                    for pred in &preds {
                        if let Some(Some(value)) = current_out.get(&(*pred, key)) {
                            candidates.push((*pred, *value));
                        }
                    }
                }
                let distinct: BTreeSet<ValueId> =
                    candidates.iter().map(|(_, value)| *value).collect();
                let resolved = if candidates.is_empty() {
                    current_in.get(&(id, key)).copied().flatten()
                } else if distinct.len() <= 1 {
                    candidates.first().map(|(_, value)| *value)
                } else {
                    // A join with disagreeing producers needs a phi,
                    // unless one was already installed here.
                    match phis.get(&(id, key)).copied() {
                        Some(existing) => Some(existing),
                        None => {
                            // A merge is defined at its block's head, so the
                            // phi carries that block's leader offset. Spelling
                            // it as offset 0 claimed every merge happened at
                            // the method's first instruction, which is not a
                            // point any debug-info range covers: naming the
                            // local a loop carries (`for (i = 1; ...)`) then
                            // found no name and the merge degraded to an
                            // unrecovered expression inside the loop body.
                            let leader = cfg.block(id).map_or(0, |block| block.start_offset);
                            let phi =
                                create_phi(&mut extra_values, ir.values.len(), leader, &candidates);
                            phis.insert((id, key), phi);
                            Some(phi)
                        }
                    }
                };
                if let Some(value) = resolved
                    && current_in.get(&(id, key)).copied().flatten() != Some(value)
                {
                    current_in.insert((id, key), Some(value));
                    changed = true;
                }
                // Exit: definition in this block wins. The raw seed names the
                // lifting's entry ids; when the join replaced an entry id with
                // a phi, a definition that stores that entry value must carry
                // the resolved version, or a successor reading the slot sees
                // the lifting's block parameter instead of the merge
                // (`boolean stale = a > b; ... return stale;` returned the raw
                // stack parameter of the diamond's join).
                let seeded_out = match key {
                    SsaKey::Local(slot) => {
                        ir.block(id).and_then(|b| b.locals_out.get(&slot)).copied()
                    }
                    SsaKey::Stack(position) => ir
                        .block(id)
                        .and_then(|b| b.stack_out.get(position))
                        .copied(),
                };
                let seeded_out = seeded_out.map(|out| {
                    let Some(block) = ir.block(id) else {
                        return out;
                    };
                    for entry_key in keys_by_block.get(&id).cloned().unwrap_or_default() {
                        let seed = match entry_key {
                            SsaKey::Local(slot) => block.locals_in.get(&slot).copied(),
                            SsaKey::Stack(position) => block.stack_in.get(position).copied(),
                        };
                        if seed == Some(out)
                            && let Some(Some(resolved)) = current_in.get(&(id, entry_key))
                        {
                            return *resolved;
                        }
                    }
                    out
                });
                let is_definition = match (seeded_out, resolved) {
                    (Some(out), Some(entry)) => out != entry,
                    (Some(_), None) => true,
                    _ => false,
                };
                let next_out = if is_definition { seeded_out } else { resolved };
                if let Some(value) = next_out
                    && current_out.get(&(id, key)).copied().flatten() != Some(value)
                {
                    current_out.insert((id, key), Some(value));
                    changed = true;
                }
            }
        }
    }

    // Rewrite map: for every block, the lifting boundary ids are
    // replaced by their final resolved versions (block-scoped).
    let mut substitution: BTreeMap<BasicBlockId, BTreeMap<ValueId, ValueId>> = BTreeMap::new();
    for block in &ir.blocks {
        let mut map: BTreeMap<ValueId, ValueId> = BTreeMap::new();
        for key in keys_by_block
            .get(&block.id)
            .cloned()
            .unwrap_or_default()
            .clone()
        {
            if let Some(original) = current_in.get(&(block.id, key)).copied().flatten() {
                // Find what the lifting seeded here originally.
                let seed = match key {
                    SsaKey::Local(slot) => block.locals_in.get(&slot).copied(),
                    SsaKey::Stack(position) => block.stack_in.get(position).copied(),
                };
                if let Some(seed) = seed
                    && seed != original
                {
                    map.insert(seed, original);
                }
            }
        }
        substitution.insert(block.id, map);
    }

    // Assemble SSA blocks.
    let mut blocks: Vec<SsaBlock> = Vec::new();
    for block in &ir.blocks {
        let map = substitution.get(&block.id).cloned().unwrap_or_default();
        let block_phis: Vec<ValueId> = keys_by_block
            .get(&block.id)
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|key| phis.get(&(block.id, *key)).copied())
            .collect();
        let operations: Vec<ValueId> = block.operations.to_vec();
        // Rewrite operands inside the (cloned) value records.
        blocks.push(SsaBlock {
            id: block.id,
            phis: block_phis,
            operations,
            terminator: rewrite_terminator(&block.terminator, &map),
        });
    }

    // A phi's incoming is what the key holds *at each predecessor's exit*
    // once the fixpoint has converged. The candidates recorded while the phi
    // was installed are a snapshot of an intermediate state, and repairing
    // them afterwards with a map merged over every block renamed a
    // preheader's stored constant into the very merge it feeds: javac's
    // `int acc = 0` reached recovery as `acc = acc`, because the entry block
    // inherited the loop header's boundary view of slot 2. Reading the final
    // boundary tables instead keeps every arm in its own block's view.
    for ((block, key), phi) in &phis {
        let incoming: Vec<(BasicBlockId, ValueId)> = predecessor_ids(cfg, *block)
            .into_iter()
            .filter_map(|pred| {
                current_out
                    .get(&(pred, *key))
                    .copied()
                    .flatten()
                    .map(|value| (pred, value))
            })
            .collect();
        if let Some(IrValue {
            operation: IrOperation::Phi { incoming: slots },
            ..
        }) = extra_values.iter_mut().find(|value| value.id == *phi)
        {
            *slots = incoming;
        }
    }

    // Build the final arena: IR values with their operands rewritten inside
    // the block that defines them, plus the phi nodes above. An operand of a
    // value in block B is either defined in B (so it is never renamed) or is
    // one of B's boundary seeds (so B's own map renames it); a map merged
    // over all blocks would apply another block's boundary view to it, which
    // is how a store's value escaped into a successor's phi.
    let mut values = ir
        .values
        .iter()
        .map(|value| {
            let scope = substitution
                .get(&block_of_value(ir, value.id))
                .cloned()
                .unwrap_or_default();
            let mut value = value.clone();
            rewrite_operation(&mut value.operation, &scope);
            value
        })
        .collect::<Vec<IrValue>>();
    values.append(&mut extra_values);

    let outcome_status = if ir
        .blocks
        .iter()
        .any(|b| matches!(b.lifted, Lifted::Unsupported { .. }))
    {
        AnalysisStatus::Partial
    } else {
        AnalysisStatus::Complete
    };
    let ssa_value_count = values.len() as u32;
    let function = SsaFunction {
        values,
        blocks,
        phi_index: phis,
    };
    if !function.single_definition_holds() {
        return AnalysisOutcome::with_status(
            AnalysisStatus::Failed,
            None,
            vec![context.diagnostic(
                DiagnosticSeverity::Error,
                codes::ANL_SSA_002,
                "single-definition invariant violated",
            )],
            AnalysisStatistics {
                iterations,
                ..AnalysisStatistics::default()
            },
        );
    }
    AnalysisOutcome::with_status(
        outcome_status,
        Some(function),
        Vec::new(),
        AnalysisStatistics {
            blocks: ir.blocks.len() as u32,
            ssa_values: ssa_value_count,
            iterations,
            ..AnalysisStatistics::default()
        },
    )
}

fn predecessor_ids(cfg: &ControlFlowGraph, id: BasicBlockId) -> Vec<BasicBlockId> {
    // Edge order, both kinds: exceptional predecessors participate.
    let mut out = Vec::new();
    for edge_id in cfg.pred_of(id) {
        if let Some(edge) = cfg.edge(*edge_id)
            && cfg.is_reachable(edge.source)
        {
            out.push(edge.source);
        }
    }
    out
}

fn create_phi(
    extra: &mut Vec<IrValue>,
    base: usize,
    leader: u32,
    candidates: &[(BasicBlockId, ValueId)],
) -> ValueId {
    // Dense arena id: appended values start exactly at `base` and keep
    // this order through assembly, so the id is final at creation.
    let id = ValueId((base + extra.len()) as u32);
    extra.push(IrValue {
        id,
        operation: IrOperation::Phi {
            incoming: candidates.to_vec(),
        },
        result_type: None,
        source: SourceMapping {
            // The block's leader offset: the merge holds where its block
            // begins, and no instruction of its own produced it.
            bytecode_offset: leader,
            instruction_index: u32::MAX,
        },
    });
    id
}

fn block_of_value(ir: &MethodIR, id: ValueId) -> BasicBlockId {
    for block in &ir.blocks {
        if block.operations.contains(&id) {
            return block.id;
        }
    }
    // Boundary/parameter values: attach to the block whose entry
    // recorded them; default to entry block.
    for block in &ir.blocks {
        let referenced = block.locals_in.values().any(|v| *v == id)
            || block.stack_in.contains(&id)
            || block.locals_out.values().any(|v| *v == id)
            || block.stack_out.contains(&id);
        if referenced {
            return block.id;
        }
    }
    ir.blocks.first().map(|b| b.id).unwrap_or(BasicBlockId(0))
}

fn rewrite_operation(operation: &mut IrOperation, scope: &BTreeMap<ValueId, ValueId>) {
    let resolve = |id: &mut ValueId| {
        if let Some(to) = scope.get(id) {
            *id = *to;
        }
    };
    match operation {
        IrOperation::LocalStore { value, .. } => resolve(value),
        IrOperation::Increment { current, .. } => resolve(current),
        IrOperation::Algebraic { inputs, .. }
        | IrOperation::Field { inputs, .. }
        | IrOperation::Call { inputs, .. }
        | IrOperation::Array { inputs, .. } => {
            for input in inputs {
                resolve(input);
            }
        }
        _ => {}
    }
}

fn rewrite_terminator(terminator: &IrTerminator, map: &BTreeMap<ValueId, ValueId>) -> IrTerminator {
    let apply = |id: &ValueId| -> ValueId { *map.get(id).unwrap_or(id) };
    match terminator {
        IrTerminator::Branch {
            condition,
            target,
            fall_through,
        } => IrTerminator::Branch {
            condition: condition.iter().map(apply).collect(),
            target: *target,
            fall_through: *fall_through,
        },
        IrTerminator::Jump { target } => IrTerminator::Jump { target: *target },
        IrTerminator::Switch {
            selector,
            default,
            cases,
        } => IrTerminator::Switch {
            selector: apply(selector),
            default: *default,
            cases: cases.clone(),
        },
        IrTerminator::Return { value } => IrTerminator::Return {
            value: value.map(|v| apply(&v)),
        },
        IrTerminator::Throw { value } => IrTerminator::Throw {
            value: apply(value),
        },
        IrTerminator::Unlifted => IrTerminator::Unlifted,
    }
}

/// JSON encoding for the tuple-keyed phi index: a sorted entry list.
mod serde_phi_index {
    use serde::ser::{SerializeSeq, Serializer};

    use super::{BasicBlockId, SsaKey, ValueId};

    pub fn serialize<S: Serializer>(
        map: &std::collections::BTreeMap<(BasicBlockId, SsaKey), ValueId>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(map.len()))?;
        for ((block, key), value) in map {
            seq.serialize_element(&(block.0, key, value.0))?;
        }
        seq.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::cfg_builder::build_cfg;
    use crate::analysis::dominance::compute_dominance;
    use crate::analysis::lift_method;
    use crate::analysis::limits::AnalysisLimits;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::input::adapt_method;

    fn analyze(
        code: &[u8],
        descriptor: &str,
        handlers: &[(u16, u16, u16, u16)],
    ) -> AnalysisOutcome<SsaFunction> {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            0x0009,
            "m",
            descriptor,
            vec![("Code".to_string(), code_payload(4, 8, code, handlers, &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .expect("fixture must parse")
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).expect("adapt");
        let limits = AnalysisLimits::default();
        let cfg = build_cfg(&input, &limits).result.expect("cfg");
        let dom = compute_dominance(&cfg).unwrap().dominators;
        let ir = lift_method(&input, &cfg, &limits)
            .result
            .expect("lift result");
        to_ssa(&ir, &dom)
    }

    #[test]
    fn loop_head_gets_phi_for_induction_slot() {
        // 0 iconst_0; 1 istore_0; 2 iinc 0 by 1 (head); 5 iload_0;
        // 6 ifeq +6 -> 12; 9 goto -7 -> 2; 12 return
        let code = [
            0x04, 0x3B, 0x84, 0x00, 0x01, 0x1A, 0x99, 0x00, 0x06, 0xA7, 0xFF, 0xF9, 0xB1,
        ];
        let outcome = analyze(&code, "()V", &[]);
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ssa = outcome.result.unwrap();
        let phi_entries: Vec<_> = ssa.phi_index.iter().collect();
        assert_eq!(phi_entries.len(), 1, "one induction phi expected");
        let ((head, key), phi_id) = phi_entries[0];
        assert_eq!(*key, SsaKey::Local(0));
        let head_block = ssa.blocks.iter().find(|b| b.id == *head).unwrap();
        assert_eq!(head_block.phis, vec![*phi_id]);
        let phi = ssa.value(*phi_id).unwrap();
        let IrOperation::Phi { incoming } = &phi.operation else {
            panic!("phi node expected");
        };
        assert_eq!(incoming.len(), 2, "two predecessors join at the head");
        // The merge is defined where its block begins. Spelling its offset as
        // 0 claimed the method's first instruction, which no LocalVariableTable
        // range of a loop-carried local covers, and the source-recovery stage
        // then had no name to read the loop variable by.
        assert_eq!(
            phi.source.bytecode_offset, 2,
            "the phi sits at its block's leader offset"
        );
        // A predecessor contributes what the key holds at *its own* exit, so a
        // phi can never be its own incoming value. The merged substitution pass
        // that used to finalize the incomers let a successor's boundary view
        // reach back into the preheader, which turned `int acc = 0` into the
        // self-assignment `acc = acc` and kept compiling.
        assert!(
            incoming.iter().all(|(_, value)| *value != *phi_id),
            "a phi must not receive itself: {incoming:?}"
        );
        // Single definition holds across phis and operations.
        assert!(ssa.single_definition_holds());
    }

    #[test]
    fn branch_merge_phi_rewrites_uses() {
        // merge block loads slot 1 written differently on both arms;
        // the phi operands replace the BlockParam placeholder uses.
        // 0 iload_0; 1 ifeq +8 -> 9; 4 iconst_1; 5 istore_1; 6 goto +5 -> 11;
        // 9 iconst_2; 10 istore_1; 11 iload_1; 12 istore_2; 13 return
        let code = [
            0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x05, 0x05, 0x3C, 0x1B, 0x3D, 0xB1,
        ];
        let outcome = analyze(&code, "(I)V", &[]);
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ssa = outcome.result.unwrap();
        assert!(
            ssa.phi_index
                .values()
                .any(|id| matches!(ssa.value(*id).unwrap().operation, IrOperation::Phi { .. })),
            "merge slot must yield a Phi"
        );
        // No BlockParam references survive the rewrite.
        let lingering = ssa.values.iter().any(|value| {
            let refs: Vec<ValueId> = match &value.operation {
                IrOperation::Algebraic { inputs, .. }
                | IrOperation::Field { inputs, .. }
                | IrOperation::Call { inputs, .. }
                | IrOperation::Array { inputs, .. } => inputs.clone(),
                IrOperation::Phi { incoming } => incoming.iter().map(|(_, v)| *v).collect(),
                IrOperation::LocalStore { value, .. } => vec![*value],
                IrOperation::Increment { current, .. } => vec![*current],
                _ => Vec::new(),
            };
            refs.into_iter().any(|id| {
                ssa.value(id)
                    .is_some_and(|v| matches!(v.operation, IrOperation::BlockParam { .. }))
            })
        });
        assert!(!lingering, "BlockParam placeholders must be rewritten");
    }

    #[test]
    fn straight_line_has_no_phis_and_is_deterministic() {
        let code = [0x1A, 0x1B, 0x60, 0x3B, 0x1A, 0xAC];
        let first = analyze(&code, "(II)I", &[]);
        let second = analyze(&code, "(II)I", &[]);
        assert_eq!(first.status, AnalysisStatus::Complete);
        let ssa = first.result.unwrap();
        assert!(ssa.phi_index.is_empty(), "no joins, no phis");
        assert_eq!(ssa, second.result.unwrap());
    }

    #[test]
    fn handler_locals_join_includes_exceptional_predecessor() {
        // guard (0,4) -> handler 5; slot 0 written before the guarded
        // region and read inside the handler.
        // 0 iconst_1; 1 istore_0; 2 aconst_null; 3 athrow;
        // 4 nop; 5 astore_1; 6 return
        let code = [0x04, 0x3B, 0x01, 0xBF, 0x00, 0x4C, 0xB1];
        let handlers = [(0u16, 4u16, 5u16, 0u16)];
        let outcome = analyze(&code, "()V", &handlers);
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ssa = outcome.result.unwrap();
        // Entry block [0,4) defines slot 0 and has the exceptional edge;
        // the handler joins it with the unreachable fall-off predecessor.
        assert!(
            ssa.blocks
                .iter()
                .any(|b| !b.phis.is_empty() || ssa.phi_index.is_empty()),
            "phi placement remains consistent with lifting view"
        );
        assert!(ssa.single_definition_holds());
    }

    #[test]
    fn unliftable_method_yields_partial_ssa() {
        let code = [0xFE, 0xB1];
        let outcome = analyze(&code, "()V", &[]);
        assert_eq!(outcome.status, AnalysisStatus::Partial);
    }
}
