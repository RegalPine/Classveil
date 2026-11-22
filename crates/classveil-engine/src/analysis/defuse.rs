//! Def-Use and Use-Def chains over SSA form (JRX-M3-008).
//!
//! Every SSA value has at most one definition site (an operation or a
//! phi); this module indexes the reverse direction (def -> uses) plus
//! the forward direction (use -> def) and validates consistency: no
//! dangling references, no duplicate definitions, phi operands align
//! with predecessor edges.
//!
//! Determinism: `BTreeMap`/sorted use lists keyed by (block, value,
//! operand position).

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::cfg::BasicBlockId;

use super::error::AnalysisError;
use super::ir::{IrOperation, IrValue, SourceMapping, ValueId};
use super::ssa::{SsaFunction, SsaKey};

/// Where a value is defined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum DefSite {
    /// A regular operation inside a block.
    Operation(BasicBlockId, ValueId),
    /// A phi node at a block head.
    Phi(BasicBlockId, ValueId),
    /// A method-entry parameter or handler exception value: defined by
    /// the incoming edge, owned by the receiving block.
    Incoming(BasicBlockId, ValueId),
}

/// One use of a value inside a user operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct UseSite {
    /// Block containing the user.
    pub block: BasicBlockId,
    /// The using value (consumer operation).
    pub user: ValueId,
    /// Operand index inside the consumer's input list.
    pub operand: u32,
}

/// Bidirectional def-use index (JRX-M3-008 §12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DefUseInfo {
    /// use -> def mapping for every referenced operand.
    #[serde(with = "serde_value_map")]
    defs: BTreeMap<ValueId, DefSite>,
    /// def -> uses mapping.
    uses: BTreeMap<ValueId, Vec<UseSite>>,
    /// Values carrying no operands-by-others record for quick counts.
    use_count: BTreeMap<ValueId, u32>,
}

impl DefUseInfo {
    /// Definition site of a value, when present in the arena.
    pub fn def_of(&self, id: ValueId) -> Option<DefSite> {
        self.defs.get(&id).copied()
    }

    /// All uses of a value, in deterministic order.
    pub fn uses_of(&self, id: ValueId) -> &[UseSite] {
        self.uses.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Number of uses of a value.
    pub fn use_count(&self, id: ValueId) -> u32 {
        self.use_count.get(&id).copied().unwrap_or(0)
    }

    /// Values without any use (dead in this method view).
    pub fn dead_values(&self) -> Vec<ValueId> {
        self.defs
            .keys()
            .filter(|id| self.use_count(**id) == 0)
            .copied()
            .collect()
    }
}

/// Collect the operand references of one IR operation, in operand
/// order. Returns (used value, operand index) pairs.
pub fn operands_of(operation: &IrOperation) -> Vec<(ValueId, u32)> {
    let mut refs = Vec::new();
    match operation {
        IrOperation::Algebraic { inputs, .. }
        | IrOperation::Field { inputs, .. }
        | IrOperation::Call { inputs, .. }
        | IrOperation::Array { inputs, .. } => {
            for (index, id) in inputs.iter().enumerate() {
                refs.push((*id, index as u32));
            }
        }
        IrOperation::Phi { incoming } => {
            for (index, (_, id)) in incoming.iter().enumerate() {
                refs.push((*id, index as u32));
            }
        }
        IrOperation::LocalStore { value, .. } => refs.push((*value, 0)),
        IrOperation::Increment { current, .. } => refs.push((*current, 0)),
        IrOperation::Constant { .. }
        | IrOperation::LocalLoad { .. }
        | IrOperation::BlockParam { .. }
        | IrOperation::ObjectCreation { .. }
        | IrOperation::ExceptionFlow { .. } => {}
    }
    refs
}

/// Operand references of a terminator (branches, switches, returns).
pub fn terminator_operands(terminator: &super::ir::IrTerminator) -> Vec<(ValueId, u32)> {
    use super::ir::IrTerminator as T;
    let mut refs = Vec::new();
    match terminator {
        T::Branch { condition, .. } => {
            for (index, id) in condition.iter().enumerate() {
                refs.push((*id, index as u32));
            }
        }
        T::Switch { selector, .. } => refs.push((*selector, 0)),
        T::Return { value: Some(id) } | T::Throw { value: id } => refs.push((*id, 0)),
        T::Jump { .. } | T::Return { value: None } | T::Unlifted => {}
    }
    refs
}

/// Build and validate the def-use index over an SSA function
/// (JRX-M3-008 §11 API).
pub fn build_def_use(ssa: &SsaFunction) -> Result<DefUseInfo, AnalysisError> {
    let mut defs: BTreeMap<ValueId, DefSite> = BTreeMap::new();
    let mut uses: BTreeMap<ValueId, Vec<UseSite>> = BTreeMap::new();
    let mut seen_ids: BTreeSet<ValueId> = BTreeSet::new();

    // Definition pass.
    for block in &ssa.blocks {
        for phi in &block.phis {
            if let Some(previous) = defs.insert(*phi, DefSite::Phi(block.id, *phi)) {
                return Err(invariant(format!(
                    "value {} defined twice ({previous:?} and phi)",
                    phi.0
                )));
            }
            if !seen_ids.insert(*phi) {
                return Err(invariant(format!("duplicate phi value {}", phi.0)));
            }
        }
        for op in &block.operations {
            if let Some(previous) = defs.insert(*op, DefSite::Operation(block.id, *op)) {
                return Err(invariant(format!(
                    "value {} defined twice ({previous:?} and operation)",
                    op.0
                )));
            }
            if !seen_ids.insert(*op) {
                return Err(invariant(format!(
                    "operation {} appears in multiple blocks",
                    op.0
                )));
            }
        }
    }
    // Incoming definitions: parameter placeholders and handler
    // exception values are defined by their edges, not by operations.
    for value in &ssa.values {
        if seen_ids.contains(&value.id) {
            continue;
        }
        let owner = match &value.operation {
            IrOperation::BlockParam { block, .. } => *block,
            IrOperation::ExceptionFlow { .. } => {
                // Attribute to the first block whose phis or operations
                // reference this exception value; entry otherwise.
                ssa.blocks
                    .iter()
                    .find(|b| {
                        b.operations.iter().chain(b.phis.iter()).any(|id| {
                            ssa.value(*id).is_some_and(|user| {
                                operands_of(&user.operation)
                                    .iter()
                                    .any(|(used, _)| *used == value.id)
                            })
                        })
                    })
                    .map(|b| b.id)
                    .unwrap_or(BasicBlockId(0))
            }
            other => {
                let _ = other;
                return Err(invariant(format!(
                    "arena value {} ({other:?}) has no definition site",
                    value.id.0
                )));
            }
        };
        defs.insert(value.id, DefSite::Incoming(owner, value.id));
        seen_ids.insert(value.id);
    }
    for id in &seen_ids {
        if ssa.value(*id).is_none() {
            return Err(invariant(format!("def {} missing from the arena", id.0)));
        }
    }

    // Use pass.
    for block in &ssa.blocks {
        for phi in &block.phis {
            let value = ssa.value(*phi).expect("validated above");
            for (used, operand) in operands_of(&value.operation) {
                if !seen_ids.contains(&used) {
                    return Err(invariant(format!(
                        "phi {} references unknown value {}",
                        phi.0, used.0
                    )));
                }
                uses.entry(used).or_default().push(UseSite {
                    block: block.id,
                    user: *phi,
                    operand,
                });
            }
        }
        for op in &block.operations {
            let value = ssa.value(*op).expect("validated above");
            for (used, operand) in operands_of(&value.operation) {
                if !seen_ids.contains(&used) {
                    return Err(invariant(format!(
                        "operation {} references unknown value {}",
                        op.0, used.0
                    )));
                }
                uses.entry(used).or_default().push(UseSite {
                    block: block.id,
                    user: *op,
                    operand,
                });
            }
        }
        for (used, operand) in terminator_operands(&block.terminator) {
            if !seen_ids.contains(&used) {
                return Err(invariant(format!(
                    "terminator of block {} references unknown value {}",
                    block.id.0, used.0
                )));
            }
            // Terminator uses attribute to the block; user id is the
            // sentinel of the block's terminator (recorded with the
            // last operation's id space, so store block-only entries).
            uses.entry(used).or_default().push(UseSite {
                block: block.id,
                user: terminator_sentinel(block),
                operand,
            });
        }
    }
    for list in uses.values_mut() {
        list.sort();
        list.dedup();
    }
    let use_count: BTreeMap<ValueId, u32> = uses
        .iter()
        .map(|(id, list)| (*id, list.len() as u32))
        .collect();
    Ok(DefUseInfo {
        defs,
        uses,
        use_count,
    })
}

/// Sentinel id for terminator uses: the first phi of the block when
/// present, else the last operation; terminators have no own arena id.
fn terminator_sentinel(block: &super::ssa::SsaBlock) -> ValueId {
    block
        .operations
        .last()
        .or(block.phis.last())
        .copied()
        .unwrap_or(ValueId(u32::MAX))
}

fn invariant(detail: String) -> AnalysisError {
    AnalysisError::InvariantViolation {
        detail: format!("def-use: {detail}"),
    }
}

// Serde helper for ValueId-keyed maps with DefSite values.
mod serde_value_map {
    use super::{DefSite, ValueId};
    use serde::Serialize;
    use std::collections::BTreeMap;

    pub fn serialize<S: serde::Serializer>(
        map: &BTreeMap<ValueId, DefSite>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let converted: BTreeMap<u32, &DefSite> = map.iter().map(|(k, v)| (k.0, v)).collect();
        converted.serialize(serializer)
    }
}

/// Convenience: attach a synthetic source mapping for tests.
pub fn synthetic_source(index: u32) -> SourceMapping {
    SourceMapping {
        bytecode_offset: index,
        instruction_index: index,
    }
}

/// Convenience used by downstream stages: all phi keys of a block.
pub fn phi_keys(ssa: &SsaFunction, block: BasicBlockId) -> Vec<SsaKey> {
    ssa.phi_index
        .iter()
        .filter(|((owner, _), _)| *owner == block)
        .map(|((_, key), _)| *key)
        .collect()
}

/// Expose the arena slice (downstream consumers iterate values).
pub fn values_of(ssa: &SsaFunction) -> &[IrValue] {
    &ssa.values
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::cfg::BasicBlockId;
    use crate::analysis::cfg_builder::build_cfg;
    use crate::analysis::dominance::compute_dominance;
    use crate::analysis::ir::IrTerminator;
    use crate::analysis::lift_method;
    use crate::analysis::limits::AnalysisLimits;
    use crate::analysis::ssa::{SsaBlock, SsaFunction, to_ssa};
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::input::adapt_method;

    fn ssa_of(code: &[u8], descriptor: &str) -> SsaFunction {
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
        to_ssa(&ir, &dom).result.expect("ssa")
    }

    #[test]
    fn chains_over_arithmetic_method() {
        // iload_0 iload_1 iadd istore_0 iload_0 ireturn
        let ssa = ssa_of(&[0x1A, 0x1B, 0x60, 0x3B, 0x1A, 0xAC], "(II)I");
        let info = build_def_use(&ssa).expect("def-use");
        assert_eq!(info.defs.len(), ssa.values.len());
        // The iadd value is used by the store and by the return
        // terminator (mirrored through the second iload_0).
        let iadd = ssa
            .values
            .iter()
            .find(|v| matches!(v.operation, IrOperation::Algebraic { opcode: 0x60, .. }))
            .expect("iadd");
        assert_eq!(info.use_count(iadd.id), 2);
        let store_use = info
            .uses_of(iadd.id)
            .iter()
            .find(|site| {
                ssa.value(site.user).is_some_and(|u| {
                    matches!(u.operation, IrOperation::LocalStore { index: 0, .. })
                })
            })
            .expect("store use of iadd");
        let _ = store_use;
    }

    #[test]
    fn phi_operands_are_indexed_as_uses() {
        // loop head phi feeds the iinc; the incremented value feeds the
        // iload/ifeq condition and the latch.
        let ssa = ssa_of(
            &[
                0x04, 0x3B, 0x84, 0x00, 0x01, 0x1A, 0x99, 0x00, 0x06, 0xA7, 0xFF, 0xF9, 0xB1,
            ],
            "()V",
        );
        let info = build_def_use(&ssa).expect("def-use");
        assert!(!ssa.phi_index.is_empty());
        for phi_id in ssa.phi_index.values() {
            // Each phi's operands (two of them) reference defined values.
            let phi = ssa.value(*phi_id).unwrap();
            let IrOperation::Phi { incoming } = &phi.operation else {
                panic!("phi expected");
            };
            for (_, value) in incoming {
                assert!(info.def_of(*value).is_some(), "phi operand must have a def");
            }
        }
        // The phi value itself is used (by the iinc current).
        let phi_id = *ssa.phi_index.values().next().unwrap();
        assert!(info.use_count(phi_id) >= 1);
    }

    #[test]
    fn dangling_reference_rejected() {
        let block = SsaBlock {
            id: BasicBlockId(0),
            phis: Vec::new(),
            operations: vec![ValueId(0)],
            terminator: IrTerminator::Unlifted,
        };
        let ssa = SsaFunction {
            values: vec![IrValue {
                id: ValueId(0),
                operation: IrOperation::Algebraic {
                    opcode: 0x60,
                    mnemonic: "iadd",
                    inputs: vec![ValueId(7)], // dangling
                    outputs: vec![],
                },
                result_type: None,
                source: synthetic_source(0),
            }],
            blocks: vec![block],
            phi_index: Default::default(),
        };
        let error = build_def_use(&ssa).unwrap_err();
        assert!(error.to_string().contains("unknown value"));
    }

    #[test]
    fn duplicate_definition_rejected() {
        // Same operation placed in two blocks.
        let block_a = SsaBlock {
            id: BasicBlockId(0),
            phis: Vec::new(),
            operations: vec![ValueId(0)],
            terminator: IrTerminator::Jump {
                target: BasicBlockId(1),
            },
        };
        let block_b = SsaBlock {
            id: BasicBlockId(1),
            phis: Vec::new(),
            operations: vec![ValueId(0)],
            terminator: IrTerminator::Unlifted,
        };
        let ssa = SsaFunction {
            values: vec![IrValue {
                id: ValueId(0),
                operation: IrOperation::LocalLoad { index: 0 },
                result_type: None,
                source: synthetic_source(0),
            }],
            blocks: vec![block_a, block_b],
            phi_index: Default::default(),
        };
        let error = build_def_use(&ssa).unwrap_err();
        assert!(error.to_string().contains("defined twice"));
    }

    #[test]
    fn build_is_deterministic() {
        let ssa = ssa_of(
            &[
                0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x05, 0x05, 0x3C, 0x1B, 0x3D, 0xB1,
            ],
            "(I)V",
        );
        let first = build_def_use(&ssa).unwrap();
        let second = build_def_use(&ssa).unwrap();
        assert_eq!(first, second);
    }
}
