//! Bytecode-to-IR lifting (JRX-M3-006 §11-§15).
//!
//! Every CFG block is lifted with a symbolic value stack and a local
//! variable map driven by M2 stack effects and descriptor resolution
//! (frozen plan decision 5 — no opcode-pattern guessing). Each IR value
//! records its producing bytecode instruction via [`SourceMapping`].
//! Values whose producers lie in predecessor blocks become stable
//! [`BlockParamSource`] placeholders consumed by the SSA stage.
//!
//! An instruction that cannot be lifted safely marks its block
//! `Lifted::Unsupported` and stops that block; semantics are never
//! fabricated, and the method outcome degrades to `Partial`.

use std::collections::BTreeMap;

use super::cfg::{BasicBlockId, BlockKind, ControlFlowGraph, EdgeKind};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::ir::{
    ArrayOpKind, BlockParamSource, FieldAccessKind, InvokeKind, IrBlock, IrConstant, IrOperation,
    IrTerminator, IrValue, Lifted, MethodIR, SourceMapping, ValueId,
};
use super::limits::AnalysisLimits;
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use crate::classfile::constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
use crate::classfile::descriptor::{
    MethodDescriptor, ReturnType, parse_field_descriptor, parse_method_descriptor,
};
use crate::classfile::diagnostics::{ClassDiagnostic, DiagnosticSeverity};
use crate::semantic::effect::{
    ResolvedStackEffect, StackInput, resolve_dynamic_call, resolve_field, resolve_fixed,
    resolve_loadable, resolve_method,
};
use crate::semantic::input::SemanticMethodInput;
use crate::semantic::types::verification_type::{
    ArrayType as SemanticArrayType, ObjectType, ReferenceClassType, UninitializedObject,
    VerificationType,
};

/// One tracked stack/locals value with its verification type.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Tracked {
    id: ValueId,
    ty: VerificationType,
}

impl Tracked {
    fn slots(&self) -> u32 {
        self.ty.slot_width()
    }
}

/// Outcome of lifting one instruction.
enum Step {
    /// Operations produced; execution continues in the block.
    Emit(Vec<ValueId>),
    /// Operations plus the block terminator; the block ends here.
    Terminate(Vec<ValueId>, IrTerminator),
    /// The instruction cannot be lifted safely.
    Unsupported(String),
}

/// Lift one decoded method into stackless IR over its CFG (M3-006 §11).
pub fn lift_method(
    input: &SemanticMethodInput<'_>,
    cfg: &ControlFlowGraph,
    limits: &AnalysisLimits,
) -> AnalysisOutcome<MethodIR> {
    let method_label = crate::semantic::input::method_label(input.class_file, input.method);
    let context = AnalysisDiagnosticContext {
        method: Some(&method_label),
        block_offset: None,
        bytecode_offset: None,
        stage: Some(AnalysisStage::Lifting),
    };
    let descriptor_text = match input
        .class_file
        .constant_pool
        .utf8(input.method.descriptor_index)
    {
        Some(text) => text,
        None => return failed(&context, "method descriptor does not resolve"),
    };
    let descriptor = match parse_method_descriptor(descriptor_text) {
        Ok(descriptor) => descriptor,
        Err(_) => return partial_none(&context, "method descriptor unparseable"),
    };
    let is_static = input.method.access_flags & 0x0008 != 0;
    let is_init = input
        .class_file
        .constant_pool
        .utf8(input.method.name_index)
        .is_some_and(|name| name == "<init>");

    let mut lifter = Lifter {
        pool: &input.class_file.constant_pool,
        values: Vec::new(),
        exits: BTreeMap::new(),
        block_params: BTreeMap::new(),
        diagnostics: Vec::new(),
        partial: false,
    };

    let mut blocks: Vec<IrBlock> = Vec::new();
    for id in cfg.reverse_post_order() {
        let Some(block) = cfg.block(id) else { continue };
        if block.kind == BlockKind::Exit {
            continue;
        }
        blocks.push(lifter.lift_block(input, cfg, block, &descriptor, is_static, is_init));
    }
    blocks.sort_by_key(|b| cfg.block(b.id).map_or(0, |block| block.start_offset));

    let statistics = AnalysisStatistics {
        blocks: blocks.len() as u32,
        ssa_values: lifter.values.len() as u32,
        charged_bytes: (lifter.values.len() * 64) as u64,
        ..AnalysisStatistics::default()
    };
    if lifter.values.len() as u32 > limits.max_ssa_values_per_method {
        let mut diagnostics = lifter.diagnostics;
        diagnostics.push(context.diagnostic(
            DiagnosticSeverity::Warning,
            codes::ANL_RES_001,
            "IR value budget exceeded",
        ));
        return AnalysisOutcome::with_status(
            AnalysisStatus::Partial,
            None,
            diagnostics,
            statistics,
        );
    }
    AnalysisOutcome::with_status(
        if lifter.partial {
            AnalysisStatus::Partial
        } else {
            AnalysisStatus::Complete
        },
        Some(MethodIR {
            cfg: cfg.clone(),
            values: lifter.values,
            blocks,
            return_type: match &descriptor.return_type {
                ReturnType::Void => None,
                ReturnType::Field(field) => Some(VerificationType::from_field_type(field)),
            },
        }),
        lifter.diagnostics,
        statistics,
    )
}

fn failed(context: &AnalysisDiagnosticContext<'_>, message: &str) -> AnalysisOutcome<MethodIR> {
    AnalysisOutcome::with_status(
        AnalysisStatus::Failed,
        None,
        vec![context.diagnostic(DiagnosticSeverity::Error, codes::ANL_LIFT_001, message)],
        AnalysisStatistics::default(),
    )
}

fn partial_none(
    context: &AnalysisDiagnosticContext<'_>,
    message: &str,
) -> AnalysisOutcome<MethodIR> {
    AnalysisOutcome::with_status(
        AnalysisStatus::Partial,
        None,
        vec![context.diagnostic(DiagnosticSeverity::Warning, codes::ANL_LIFT_001, message)],
        AnalysisStatistics::default(),
    )
}

struct Lifter<'a> {
    pool: &'a ConstantPool,
    values: Vec<IrValue>,
    exits: BTreeMap<BasicBlockId, (Vec<Tracked>, BTreeMap<u16, Tracked>)>,
    block_params: BTreeMap<(BasicBlockId, BlockParamSource), ValueId>,
    diagnostics: Vec<ClassDiagnostic>,
    partial: bool,
}

impl Lifter<'_> {
    fn new_value(
        &mut self,
        operation: IrOperation,
        result_type: Option<VerificationType>,
        source: SourceMapping,
    ) -> ValueId {
        let id = ValueId(self.values.len() as u32);
        self.values.push(IrValue {
            id,
            operation,
            result_type,
            source,
        });
        id
    }

    fn unsupported(&mut self, reason: String) {
        self.partial = true;
        self.diagnostics.push(ClassDiagnostic::new(
            DiagnosticSeverity::Warning,
            codes::ANL_LIFT_001,
            reason,
        ));
    }

    fn block_param(
        &mut self,
        block: &super::cfg::BasicBlock,
        which: BlockParamSource,
        ty: VerificationType,
    ) -> ValueId {
        let key = (block.id, which);
        if let Some(existing) = self.block_params.get(&key) {
            return *existing;
        }
        let id = self.new_value(
            IrOperation::BlockParam {
                block: block.id,
                which,
            },
            Some(ty.clone()),
            SourceMapping {
                bytecode_offset: block.start_offset,
                instruction_index: 0,
            },
        );
        self.block_params.insert(key, id);
        id
    }

    // --- Entry state construction. ---

    fn entry_state(
        &mut self,
        input: &SemanticMethodInput<'_>,
        cfg: &ControlFlowGraph,
        block: &super::cfg::BasicBlock,
        is_static: bool,
        is_init: bool,
    ) -> (Vec<Tracked>, BTreeMap<u16, Tracked>) {
        let exceptional = cfg.exceptional_predecessors(block.id);
        if !exceptional.is_empty() {
            let catch = handler_catch_type(self.pool, cfg, block.id);
            let value = self.new_value(
                IrOperation::ExceptionFlow {
                    handler_param: true,
                    catch_type: Some(catch.clone()),
                },
                Some(catch.clone()),
                SourceMapping {
                    bytecode_offset: block.start_offset,
                    instruction_index: 0,
                },
            );
            let locals = self.merged_locals(cfg, block);
            return (
                vec![Tracked {
                    id: value,
                    ty: catch,
                }],
                locals,
            );
        }
        if block.id == cfg.entry() {
            return (Vec::new(), self.initial_locals(input, is_static, is_init));
        }
        let preds = cfg.normal_predecessors(block.id);
        let processed: Vec<(Vec<Tracked>, BTreeMap<u16, Tracked>)> = preds
            .iter()
            .filter_map(|p| self.exits.get(p))
            .cloned()
            .collect();
        let stack = if processed.is_empty() {
            Vec::new()
        } else {
            let depth = processed[0].0.len();
            if !processed.iter().all(|p| p.0.len() == depth) {
                self.unsupported(format!(
                    "stack depth mismatch at block@{} join",
                    block.start_offset
                ));
                return (Vec::new(), BTreeMap::new());
            }
            (0..depth)
                .map(|position| {
                    let ty = processed[0].0[position].ty.clone();
                    let all_same = processed
                        .iter()
                        .all(|p| p.0[position].id == processed[0].0[position].id);
                    let id = if all_same {
                        processed[0].0[position].id
                    } else {
                        self.block_param(
                            block,
                            BlockParamSource::Stack(position as u32),
                            ty.clone(),
                        )
                    };
                    Tracked { id, ty }
                })
                .collect()
        };
        let locals = self.merged_locals(cfg, block);
        (stack, locals)
    }

    fn merged_locals(
        &mut self,
        cfg: &ControlFlowGraph,
        block: &super::cfg::BasicBlock,
    ) -> BTreeMap<u16, Tracked> {
        let preds = cfg.all_predecessors(block.id);
        let processed: Vec<BTreeMap<u16, Tracked>> = preds
            .iter()
            .filter_map(|p| self.exits.get(p).map(|(_, locals)| locals))
            .cloned()
            .collect();
        let mut out: BTreeMap<u16, Tracked> = BTreeMap::new();
        if processed.is_empty() {
            return out;
        }
        let mut slots: Vec<u16> = Vec::new();
        for locals in &processed {
            for slot in locals.keys() {
                if !slots.contains(slot) {
                    slots.push(*slot);
                }
            }
        }
        for slot in slots {
            let candidates: Vec<&Tracked> = processed
                .iter()
                .filter_map(|locals| locals.get(&slot))
                .collect();
            let Some(first) = candidates.first() else {
                continue;
            };
            let all_same = candidates.iter().all(|c| c.id == first.id);
            let tracked = if all_same {
                (*first).clone()
            } else {
                let id = self.block_param(block, BlockParamSource::Local(slot), first.ty.clone());
                Tracked {
                    id,
                    ty: first.ty.clone(),
                }
            };
            out.insert(slot, tracked);
        }
        out
    }

    fn initial_locals(
        &mut self,
        input: &SemanticMethodInput<'_>,
        is_static: bool,
        is_init: bool,
    ) -> BTreeMap<u16, Tracked> {
        let mut locals = BTreeMap::new();
        let mut slot = 0u16;
        if !is_static {
            let ty = if is_init {
                VerificationType::UninitializedThis
            } else {
                VerificationType::object(
                    input.class_file.class_name().unwrap_or("java/lang/Object"),
                )
            };
            let id = self.new_value(
                IrOperation::BlockParam {
                    block: BasicBlockId(0),
                    which: BlockParamSource::Local(slot),
                },
                Some(ty.clone()),
                SourceMapping {
                    bytecode_offset: 0,
                    instruction_index: 0,
                },
            );
            locals.insert(slot, Tracked { id, ty });
            slot += 1;
        }
        if let Some(Ok(descriptor)) = input
            .class_file
            .constant_pool
            .utf8(input.method.descriptor_index)
            .map(parse_method_descriptor)
        {
            for parameter in &descriptor.parameters {
                let ty = VerificationType::from_field_type(parameter);
                let width = verification_slot_width(&ty);
                let id = self.new_value(
                    IrOperation::BlockParam {
                        block: BasicBlockId(0),
                        which: BlockParamSource::Local(slot),
                    },
                    Some(ty.clone()),
                    SourceMapping {
                        bytecode_offset: 0,
                        instruction_index: 0,
                    },
                );
                locals.insert(slot, Tracked { id, ty });
                slot = slot.saturating_add(width);
            }
        }
        locals
    }

    // --- Block lifting. ---

    fn lift_block(
        &mut self,
        input: &SemanticMethodInput<'_>,
        cfg: &ControlFlowGraph,
        block: &super::cfg::BasicBlock,
        descriptor: &MethodDescriptor,
        is_static: bool,
        is_init: bool,
    ) -> IrBlock {
        let entry_snapshot = self.entry_state(input, cfg, block, is_static, is_init);
        let (mut stack, mut locals) = (entry_snapshot.0.clone(), entry_snapshot.1.clone());
        let instructions = match &input.code.bytecode {
            Some(decoded) => &decoded.instructions,
            None => {
                self.unsupported("bytecode not decoded".to_string());
                return IrBlock {
                    id: block.id,
                    lifted: Lifted::Unsupported {
                        reason: "bytecode not decoded".to_string(),
                    },
                    operations: Vec::new(),
                    terminator: IrTerminator::Unlifted,
                    terminator_source: None,
                    stack_in: Vec::new(),
                    stack_out: Vec::new(),
                    locals_in: BTreeMap::new(),
                    locals_out: BTreeMap::new(),
                };
            }
        };
        let mut operations: Vec<ValueId> = Vec::new();
        let mut terminator = IrTerminator::Unlifted;
        let mut terminator_source = None;
        #[allow(clippy::needless_range_loop)] // index is the IR source ordinal
        for index in block.instruction_range.0 as usize..block.instruction_range.1 as usize {
            let instruction = &instructions[index];
            let source = SourceMapping {
                bytecode_offset: instruction.offset,
                instruction_index: index as u32,
            };
            let step = self.lift_instruction(
                input,
                cfg,
                block,
                instruction,
                source,
                &mut stack,
                &mut locals,
                descriptor,
            );
            match step {
                Step::Emit(values) => operations.extend(values),
                Step::Terminate(values, term) => {
                    operations.extend(values);
                    terminator = term;
                    terminator_source = Some(source);
                    break;
                }
                Step::Unsupported(reason) => {
                    self.unsupported(format!(
                        "block@{} ({}): {reason}",
                        block.start_offset, instruction.mnemonic
                    ));
                    terminator_source = Some(source);
                    let stack_out = stack.iter().map(|v| v.id).collect();
                    let locals_out = locals.iter().map(|(k, v)| (*k, v.id)).collect();
                    self.exits.insert(block.id, (stack, locals));
                    return IrBlock {
                        id: block.id,
                        lifted: Lifted::Unsupported { reason },
                        operations,
                        terminator,
                        terminator_source,
                        stack_in: entry_snapshot.0.iter().map(|v| v.id).collect(),
                        stack_out,
                        locals_in: entry_snapshot.1.iter().map(|(k, v)| (*k, v.id)).collect(),
                        locals_out,
                    };
                }
            }
        }
        self.exits.insert(block.id, (stack, locals));
        let stack_in = entry_snapshot.0.iter().map(|v| v.id).collect();
        let locals_in = entry_snapshot.1.iter().map(|(k, v)| (*k, v.id)).collect();
        let stack_out = self
            .exits
            .get(&block.id)
            .map(|(s, _)| s.iter().map(|v| v.id).collect())
            .unwrap_or_default();
        let locals_out = self
            .exits
            .get(&block.id)
            .map(|(_, l)| l.iter().map(|(k, v)| (*k, v.id)).collect())
            .unwrap_or_default();
        IrBlock {
            id: block.id,
            lifted: Lifted::Lifted,
            operations,
            terminator,
            terminator_source,
            stack_in,
            stack_out,
            locals_in,
            locals_out,
        }
    }

    #[allow(clippy::too_many_arguments)] // full lifting context
    fn lift_instruction(
        &mut self,
        input: &SemanticMethodInput<'_>,
        cfg: &ControlFlowGraph,
        block: &super::cfg::BasicBlock,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
        locals: &mut BTreeMap<u16, Tracked>,
        descriptor: &MethodDescriptor,
    ) -> Step {
        let opcode = instruction.opcode;
        if opcode == 0x00 {
            return Step::Emit(Vec::new());
        }
        // Constants with inline values.
        if let Some(step) = self.lift_inline_constant(opcode, instruction, source, stack) {
            return step;
        }
        if (0x12..=0x14).contains(&opcode) {
            return self.lift_ldc(input, instruction, source, stack);
        }
        // Control transfers terminate the block.
        match opcode {
            0x99..=0xa6 | 0xc6 | 0xc7 | 0xa7 | 0xc8 | 0xaa | 0xab | 0xac..=0xb1 | 0xbf => {
                return self.lift_control(cfg, block, instruction, source, stack, descriptor);
            }
            _ => {}
        }
        // Local variable access.
        if let Some(step) = self.lift_locals(instruction, source, stack, locals) {
            return step;
        }
        // Descriptor-driven structural operations.
        if is_structural(opcode) {
            return self.lift_structural(input, instruction, source, stack);
        }
        // Stack algebra with producer reuse (dup family, pop, swap).
        if (0x57..=0x5f).contains(&opcode) {
            return lift_stack_algebra(opcode, stack);
        }
        // checkcast produces a new SSA value so that the recovery can
        // emit `(Type) expr` explicitly (§9.4, JRX-M4-003 §9.3): keeping the
        // alias prevented field accesses from distinguishing `that` from `o`.
        if opcode == 0xc0 {
            let Some(top) = stack.pop() else {
                return Step::Unsupported("checkcast with empty stack".into());
            };
            if !top.ty.is_reference() && top.ty != VerificationType::Top {
                return Step::Unsupported("checkcast on a non-reference".into());
            }
            let InstructionOperands::Type(index) = instruction.operands else {
                return Step::Unsupported("checkcast operand missing".into());
            };
            let Some(name) = class_name_at(self.pool, index) else {
                return Step::Unsupported("checkcast class unresolvable".into());
            };
            let target_ty = VerificationType::object(name);
            let id = self.new_value(
                IrOperation::Algebraic {
                    opcode: 0xc0,
                    mnemonic: instruction.mnemonic,
                    inputs: vec![top.id],
                    outputs: vec![],
                },
                Some(target_ty.clone()),
                source,
            );
            stack.push(Tracked { id, ty: target_ty });
            return Step::Emit(vec![id]);
        }
        // Remaining fixed-effect operations.
        match resolve_fixed(opcode) {
            Some(effect) => self.lift_fixed_effect(instruction, source, stack, &effect),
            None => Step::Unsupported(format!(
                "opcode {opcode:#04x} ({}) is not liftable",
                instruction.mnemonic
            )),
        }
    }

    fn lift_inline_constant(
        &mut self,
        opcode: u8,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
    ) -> Option<Step> {
        let (constant, ty) = match opcode {
            0x01 => (IrConstant::Null, VerificationType::Null),
            0x02..=0x08 => (
                IrConstant::Int(i32::from(opcode) - 3),
                VerificationType::Integer,
            ),
            0x09..=0x0A => (
                IrConstant::Long(i64::from(opcode) - 9),
                VerificationType::Long,
            ),
            0x0B..=0x0D => (
                IrConstant::Float(f32::from(opcode - 0x0B)),
                VerificationType::Float,
            ),
            0x0E..=0x0F => (
                IrConstant::Double(f64::from(opcode - 0x0E)),
                VerificationType::Double,
            ),
            0x10 | 0x11 => {
                let value = match instruction.operands {
                    InstructionOperands::ImmediateI8(v) => i32::from(v),
                    InstructionOperands::ImmediateI16(v) => i32::from(v),
                    _ => return Some(Step::Unsupported("push operand missing".into())),
                };
                (IrConstant::Int(value), VerificationType::Integer)
            }
            _ => return None,
        };
        let id = self.new_value(IrOperation::Constant(constant), Some(ty.clone()), source);
        stack.push(Tracked { id, ty });
        Some(Step::Emit(vec![id]))
    }

    fn lift_ldc(
        &mut self,
        input: &SemanticMethodInput<'_>,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
    ) -> Step {
        let index = match instruction.operands {
            InstructionOperands::ConstantPool(index) => index,
            _ => return Step::Unsupported("ldc operand missing".into()),
        };
        // Only `ldc2_w` is confined to a Long/Double. `ldc_w` differs from `ldc`
        // in how many bytes its index occupies, which the decoder has already
        // read, so deriving the restriction from "not 0x12" made every `ldc_w`
        // of a String or Class fail to lift ("requires a Long/Double constant,
        // found java/lang/String") - and a class whose pool runs past index 255
        // has javac emit exactly that for its string literals. M2 accepts the
        // same instruction, so the loss appeared only as an abandoned block.
        let category_2 = instruction.opcode == 0x14;
        let ty = match resolve_loadable(self.pool, index, input.version.major, category_2) {
            Ok(ty) => ty,
            Err(error) => return Step::Unsupported(format!("ldc resolve failed: {error}")),
        };
        let constant = match self.pool.get(index) {
            Some(ConstantPoolEntry::Integer { bits }) => IrConstant::Int(*bits as i32),
            Some(ConstantPoolEntry::Long { bits }) => IrConstant::Long(*bits as i64),
            Some(ConstantPoolEntry::Float { bits }) => IrConstant::Float(f32::from_bits(*bits)),
            Some(ConstantPoolEntry::Double { bits }) => IrConstant::Double(f64::from_bits(*bits)),
            _ => IrConstant::Reference(index),
        };
        let id = self.new_value(IrOperation::Constant(constant), Some(ty.clone()), source);
        stack.push(Tracked { id, ty });
        Step::Emit(vec![id])
    }

    fn lift_locals(
        &mut self,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
        locals: &mut BTreeMap<u16, Tracked>,
    ) -> Option<Step> {
        let opcode = instruction.opcode;
        // Load forms: iload..aload 0x15..0x19 with an index operand,
        // iload_0..aload_3 0x1A..0x2D with the slot in the opcode.
        enum Form {
            Load(u16),
            Store(u16, VerificationType),
        }
        let form = match opcode {
            0x15..=0x19 => {
                let index = operand_local(&instruction.operands)?;
                Form::Load(index)
            }
            0x1a..=0x2d => {
                let rel = u16::from(opcode) - 0x1A;
                // iload_0..3, lload_0..3, fload_0..3, dload_0..3, aload_0..3
                Form::Load(rel % 4)
            }
            0x36..=0x3a => {
                let index = operand_local(&instruction.operands)?;
                Form::Store(index, stored_type_by_form((opcode - 0x36) as u16))
            }
            0x3b..=0x4e => {
                let rel = u16::from(opcode) - 0x3B;
                Form::Store(rel % 4, stored_type_by_form(rel / 4))
            }
            0x84 => match instruction.operands {
                InstructionOperands::Iinc { index, constant } => {
                    return Some(self.lift_iinc(
                        u16::from(index),
                        i64::from(constant),
                        source,
                        locals,
                    ));
                }
                InstructionOperands::WideIinc { index, constant } => {
                    return Some(self.lift_iinc(index, i64::from(constant), source, locals));
                }
                _ => return Some(Step::Unsupported("iinc operands missing".into())),
            },
            0xc4 => match instruction.operands {
                InstructionOperands::WideLocal {
                    modified_opcode,
                    index,
                } => match modified_opcode {
                    0x15..=0x19 => Form::Load(index),
                    0x36..=0x3a => {
                        Form::Store(index, stored_type_by_form((modified_opcode - 0x36) as u16))
                    }
                    _ => {
                        return Some(Step::Unsupported(format!(
                            "wide modified opcode {modified_opcode:#04x} not liftable"
                        )));
                    }
                },
                // `wide iinc` is spelled on the `wide` instruction itself (JVMS
                // 6.5): the decoder keeps opcode 0xC4 and records the 16-bit
                // index and constant as `WideIinc`, so this is the only place a
                // `wide iinc` can be read. Asking for `WideLocal` alone called a
                // legal instruction a missing operand and stopped the block.
                InstructionOperands::WideIinc { index, constant } => {
                    return Some(self.lift_iinc(index, i64::from(constant), source, locals));
                }
                _ => return Some(Step::Unsupported("wide operands missing".into())),
            },
            _ => return None,
        };
        match form {
            Form::Load(index) => {
                let Some(current) = locals.get(&index).cloned() else {
                    return Some(Step::Unsupported(format!(
                        "local slot {index} has no producer at this join"
                    )));
                };
                let id = self.new_value(
                    IrOperation::LocalLoad { index },
                    Some(current.ty.clone()),
                    source,
                );
                // The loaded stack value reuses the tracked producer so
                // data flow stays attached to its definition site.
                stack.push(current);
                Some(Step::Emit(vec![id]))
            }
            Form::Store(index, expected) => {
                let requirement = StackInput::Exact(expected);
                let top = match self.pop_one(&requirement, stack) {
                    Some(value) => value,
                    None => {
                        return Some(Step::Unsupported(
                            "store without a type-compatible value on stack".into(),
                        ));
                    }
                };
                let id = self.new_value(
                    IrOperation::LocalStore {
                        index,
                        value: top.id,
                    },
                    None,
                    source,
                );
                // Writing invalidates the previous producer on the slot
                // (JVMS 2.6.1); the value carries its own width.
                locals.insert(index, top);
                Some(Step::Emit(vec![id]))
            }
        }
    }

    fn lift_iinc(
        &mut self,
        index: u16,
        delta: i64,
        source: SourceMapping,
        locals: &mut BTreeMap<u16, Tracked>,
    ) -> Step {
        let Some(current) = locals.get(&index).cloned() else {
            return Step::Unsupported(format!("iinc on slot {index} without producer"));
        };
        if current.ty != VerificationType::Integer {
            return Step::Unsupported(format!("iinc on slot {index} of wrong type"));
        }
        let id = self.new_value(
            IrOperation::Increment {
                index,
                current: current.id,
                delta,
            },
            Some(VerificationType::Integer),
            source,
        );
        locals.insert(
            index,
            Tracked {
                id,
                ty: VerificationType::Integer,
            },
        );
        Step::Emit(vec![id])
    }

    fn lift_control(
        &mut self,
        cfg: &ControlFlowGraph,
        block: &super::cfg::BasicBlock,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
        descriptor: &MethodDescriptor,
    ) -> Step {
        let opcode = instruction.opcode;
        let effect = match resolve_fixed(opcode) {
            Some(effect) => effect,
            None => {
                return Step::Unsupported(format!(
                    "control opcode {opcode:#04x} without fixed effect"
                ));
            }
        };
        match opcode {
            0x99..=0xa6 | 0xc6 | 0xc7 => {
                // `ifnull`/`ifnonnull` are the two remaining conditional
                // branches: one reference popped, the same two edges.
                let inputs = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let InstructionOperands::Branch(delta) = instruction.operands else {
                    return Step::Unsupported("branch operand missing".into());
                };
                let target = (source.bytecode_offset as i64 + i64::from(delta)) as u32;
                let Some(target_block) = cfg.block_at_offset(target) else {
                    return Step::Unsupported("branch target has no block".into());
                };
                let Some(fall_through) = cfg.block_at_offset(block.end_offset) else {
                    return Step::Unsupported("no fall-through block".into());
                };
                Step::Terminate(
                    Vec::new(),
                    IrTerminator::Branch {
                        condition: inputs.iter().map(|v| v.id).collect(),
                        target: target_block,
                        fall_through,
                    },
                )
            }
            0xa7 | 0xc8 => {
                let InstructionOperands::Branch(delta) = instruction.operands else {
                    return Step::Unsupported("goto operand missing".into());
                };
                let target = (source.bytecode_offset as i64 + i64::from(delta)) as u32;
                let Some(target_block) = cfg.block_at_offset(target) else {
                    return Step::Unsupported("goto target has no block".into());
                };
                Step::Terminate(
                    Vec::new(),
                    IrTerminator::Jump {
                        target: target_block,
                    },
                )
            }
            0xaa | 0xab => {
                let inputs = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let (default_delta, case_deltas): (i32, Vec<i32>) = match &instruction.operands {
                    InstructionOperands::TableSwitch {
                        default, offsets, ..
                    } => (*default, offsets.clone()),
                    InstructionOperands::LookupSwitch { default, pairs } => {
                        (*default, pairs.iter().map(|(_, d)| *d).collect())
                    }
                    _ => return Step::Unsupported("switch operands missing".into()),
                };
                let base = source.bytecode_offset as i64;
                let resolve = |delta: i32| cfg.block_at_offset((base + i64::from(delta)) as u32);
                let Some(default) = resolve(default_delta) else {
                    return Step::Unsupported("switch default has no block".into());
                };
                let cases = case_deltas.iter().map(|d| resolve(*d)).collect();
                let Some(selector) = inputs.first() else {
                    return Step::Unsupported("switch without selector".into());
                };
                Step::Terminate(
                    Vec::new(),
                    IrTerminator::Switch {
                        selector: selector.id,
                        default,
                        cases,
                    },
                )
            }
            0xac..=0xb1 => {
                let requirement = match opcode {
                    // JVMS 6.5: 0xac ireturn, 0xad lreturn, 0xae freturn,
                    // 0xaf dreturn, 0xb0 areturn, 0xb1 return.
                    0xac => Some(StackInput::Exact(VerificationType::Integer)),
                    0xad => Some(StackInput::Exact(VerificationType::Long)),
                    0xae => Some(StackInput::Exact(VerificationType::Float)),
                    0xaf => Some(StackInput::Exact(VerificationType::Double)),
                    0xb0 => Some(match &descriptor.return_type {
                        ReturnType::Field(field) => {
                            StackInput::Exact(VerificationType::from_field_type(field))
                        }
                        ReturnType::Void => {
                            return Step::Unsupported("areturn in a void method".into());
                        }
                    }),
                    0xb1 => None,
                    _ => unreachable!(),
                };
                let popped = match requirement {
                    None => None,
                    Some(requirement) => match self.pop_one(&requirement, stack) {
                        Some(value) => Some(value.id),
                        None => {
                            let found = stack
                                .last()
                                .map_or("empty".to_string(), |top| format!("{:?}", top.ty));
                            return Step::Unsupported(format!(
                                "return without the declared type on stack (found {found})"
                            ));
                        }
                    },
                };
                Step::Terminate(Vec::new(), IrTerminator::Return { value: popped })
            }
            0xbf => {
                let inputs = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let Some(thrown) = inputs.first() else {
                    return Step::Unsupported("athrow without an operand".into());
                };
                let flow = self.new_value(
                    IrOperation::ExceptionFlow {
                        handler_param: false,
                        catch_type: Some(thrown.ty.clone()),
                    },
                    Some(thrown.ty.clone()),
                    source,
                );
                Step::Terminate(vec![flow], IrTerminator::Throw { value: thrown.id })
            }
            _ => Step::Unsupported(format!("unexpected control opcode {opcode:#04x}")),
        }
    }

    fn lift_structural(
        &mut self,
        input: &SemanticMethodInput<'_>,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
    ) -> Step {
        let opcode = instruction.opcode;
        // Build the effect and the IR operation from operands and types.
        match opcode {
            0xb2..=0xb5 => {
                let InstructionOperands::ConstantPool(index) = instruction.operands else {
                    return Step::Unsupported("field operand missing".into());
                };
                let access = match resolve_field(self.pool, index) {
                    Ok(access) => access,
                    Err(error) => return Step::Unsupported(format!("field resolve: {error}")),
                };
                let value_type = access.value_type.clone();
                let (inputs_spec, outputs, kind) = match opcode {
                    0xb2 => (vec![], vec![value_type.clone()], FieldAccessKind::GetStatic),
                    0xb3 => (
                        vec![StackInput::Exact(value_type.clone())],
                        vec![],
                        FieldAccessKind::PutStatic,
                    ),
                    0xb4 => (
                        vec![StackInput::Reference],
                        vec![value_type.clone()],
                        FieldAccessKind::Get,
                    ),
                    _ => (
                        vec![StackInput::Reference, StackInput::Exact(value_type.clone())],
                        vec![],
                        FieldAccessKind::Put,
                    ),
                };
                let effect = ResolvedStackEffect {
                    inputs: inputs_spec.clone(),
                    outputs: outputs.clone(),
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let id = self.new_value(
                    IrOperation::Field {
                        kind,
                        access,
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    outputs.first().cloned(),
                    source,
                );
                if let Some(ty) = outputs.first() {
                    stack.push(Tracked { id, ty: ty.clone() });
                }
                Step::Emit(vec![id])
            }
            0xb6..=0xba => {
                let index = match instruction.operands {
                    InstructionOperands::ConstantPool(index)
                    | InstructionOperands::InvokeInterface { index, .. }
                    | InstructionOperands::InvokeDynamic { index, .. } => index,
                    _ => return Step::Unsupported("invoke operand missing".into()),
                };
                let site = if opcode == 0xba {
                    resolve_dynamic_call(self.pool, index)
                } else {
                    resolve_method(self.pool, index)
                };
                let site = match site {
                    Ok(site) => site,
                    Err(error) => return Step::Unsupported(format!("invoke resolve: {error}")),
                };
                let kind = match opcode {
                    0xb6 => InvokeKind::Virtual,
                    0xb7 => InvokeKind::Special,
                    0xb8 => InvokeKind::Static,
                    0xb9 => InvokeKind::Interface,
                    _ => InvokeKind::Dynamic,
                };
                let has_receiver = matches!(opcode, 0xb6 | 0xb7 | 0xb9);
                let mut inputs_spec = Vec::new();
                if has_receiver {
                    inputs_spec.push(StackInput::Reference);
                }
                for parameter in &site.parameters {
                    inputs_spec.push(StackInput::Exact(parameter.clone()));
                }
                let outputs: Vec<VerificationType> = match &site.return_type {
                    Some(ty) => vec![ty.clone()],
                    None => Vec::new(),
                };
                let effect = ResolvedStackEffect {
                    inputs: inputs_spec.clone(),
                    outputs: outputs.clone(),
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let id = self.new_value(
                    IrOperation::Call {
                        kind,
                        site: site.clone(),
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    outputs.first().cloned(),
                    source,
                );
                if let Some(ty) = outputs.first() {
                    stack.push(Tracked { id, ty: ty.clone() });
                }
                // JVMS 6.5 invokespecial: `<init>` consumes the objectref and
                // its arguments and pushes nothing. The initialized reference
                // the source keeps is the `dup` copy already on the stack;
                // pushing the receiver back here (a compensation from when
                // `dup` was a no-op) leaked one reference per construction,
                // which merged into successor joins as a phantom stack slot
                // and unified with a handler's exception parameter.
                Step::Emit(vec![id])
            }
            0xbb => {
                let InstructionOperands::Type(index) = instruction.operands else {
                    return Step::Unsupported("new operand missing".into());
                };
                let Some(name) = class_name_at(self.pool, index) else {
                    return Step::Unsupported("new class unresolvable".into());
                };
                let class_type = ReferenceClassType::Class(name.clone());
                let carried = VerificationType::Uninitialized(UninitializedObject {
                    allocation_site: source.bytecode_offset,
                    allocated_type: ObjectType {
                        class_type: class_type.clone(),
                    },
                });
                let id = self.new_value(
                    IrOperation::ObjectCreation {
                        allocated: ObjectType { class_type },
                        carried: carried.clone(),
                    },
                    Some(carried.clone()),
                    source,
                );
                stack.push(Tracked { id, ty: carried });
                Step::Emit(vec![id])
            }
            0xbc | 0xbd => {
                // The `atype` operand is the only exact record of the primitive
                // width the source wrote: the verification element type below
                // collapses boolean/byte/char/short to `Integer`, so a
                // `newarray` of bytes would otherwise reach the source stage as
                // an `int` array (JVMS 6.5, JRX-M2-005 §3.2).
                let atype = match instruction.operands {
                    InstructionOperands::NewArray(atype) => atype,
                    _ if opcode == 0xbc => {
                        return Step::Unsupported("newarray operand missing".into());
                    }
                    _ => 0,
                };
                let element = if opcode == 0xbc {
                    primitive_array_element(atype)
                } else {
                    let InstructionOperands::Type(index) = instruction.operands else {
                        return Step::Unsupported("anewarray operand missing".into());
                    };
                    match class_name_at(self.pool, index) {
                        Some(name) => VerificationType::object(name),
                        None => return Step::Unsupported("anewarray class unresolvable".into()),
                    }
                };
                let array_type = VerificationType::Object(ObjectType {
                    class_type: ReferenceClassType::Array(SemanticArrayType {
                        component: Box::new(element.clone()),
                    }),
                });
                let effect = ResolvedStackEffect {
                    inputs: vec![StackInput::Exact(VerificationType::Integer)],
                    outputs: vec![array_type.clone()],
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let kind = if opcode == 0xbc {
                    ArrayOpKind::NewPrimitive { element, atype }
                } else {
                    ArrayOpKind::NewReference { element }
                };
                let id = self.new_value(
                    IrOperation::Array {
                        kind,
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    Some(array_type.clone()),
                    source,
                );
                stack.push(Tracked { id, ty: array_type });
                Step::Emit(vec![id])
            }
            0xc5 => {
                let InstructionOperands::MultiANewArray { index, dimensions } =
                    instruction.operands
                else {
                    return Step::Unsupported("multianewarray operand missing".into());
                };
                let Some(name) = class_name_at(self.pool, index) else {
                    return Step::Unsupported("multianewarray class unresolvable".into());
                };
                let array_type = match parse_field_descriptor(&name) {
                    Ok(field) => VerificationType::from_field_type(&field),
                    Err(_) => VerificationType::object(name.clone()),
                };
                let effect = ResolvedStackEffect {
                    inputs: vec![
                        StackInput::Exact(VerificationType::Integer);
                        usize::from(dimensions)
                    ],
                    outputs: vec![array_type.clone()],
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let id = self.new_value(
                    IrOperation::Array {
                        kind: ArrayOpKind::NewMulti {
                            array_type: array_type.clone(),
                            dimensions,
                        },
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    Some(array_type.clone()),
                    source,
                );
                stack.push(Tracked { id, ty: array_type });
                Step::Emit(vec![id])
            }
            0x2e..=0x35 => {
                // element loads: pop [array, index] bottom-to-top.
                let effect = ResolvedStackEffect {
                    inputs: vec![
                        StackInput::Reference,
                        StackInput::Exact(VerificationType::Integer),
                    ],
                    outputs: Vec::new(),
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let array = popped.first().expect("two popped");
                let element = loaded_element_type(opcode, &array.ty);
                let id = self.new_value(
                    IrOperation::Array {
                        kind: ArrayOpKind::Access {
                            store: false,
                            element: element.clone(),
                        },
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    Some(element.clone()),
                    source,
                );
                stack.push(Tracked { id, ty: element });
                Step::Emit(vec![id])
            }
            0x4f..=0x56 => {
                // element stores: value type depends on the family.
                let value_input = match opcode {
                    0x4f => StackInput::Exact(VerificationType::Integer),
                    0x50 => StackInput::Exact(VerificationType::Long),
                    0x51 => StackInput::Exact(VerificationType::Float),
                    0x52 => StackInput::Exact(VerificationType::Double),
                    0x53 => StackInput::Reference,
                    _ => StackInput::Category1,
                };
                let effect = ResolvedStackEffect {
                    inputs: vec![
                        StackInput::Reference,
                        StackInput::Exact(VerificationType::Integer),
                        value_input,
                    ],
                    outputs: Vec::new(),
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let array = popped.first().expect("three popped");
                let element = element_type_of(&array.ty);
                let id = self.new_value(
                    IrOperation::Array {
                        kind: ArrayOpKind::Access {
                            store: true,
                            element,
                        },
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    None,
                    source,
                );
                Step::Emit(vec![id])
            }
            0xbe => {
                // arraylength (JVMS 6.5, opcode 0xBE): the operand stack
                // shape is one reference in, one int out.
                let effect = ResolvedStackEffect {
                    inputs: vec![StackInput::Reference],
                    outputs: vec![VerificationType::Integer],
                };
                let popped = match self.pop_all(&effect, stack) {
                    Ok(popped) => popped,
                    Err(reason) => return Step::Unsupported(reason),
                };
                let id = self.new_value(
                    IrOperation::Array {
                        kind: ArrayOpKind::Length,
                        inputs: popped.iter().map(|v| v.id).collect(),
                    },
                    Some(VerificationType::Integer),
                    source,
                );
                stack.push(Tracked {
                    id,
                    ty: VerificationType::Integer,
                });
                Step::Emit(vec![id])
            }
            _ => {
                let _ = input;
                Step::Unsupported("structural opcode outside the supported set".into())
            }
        }
    }

    // --- Shared stack helpers. ---

    fn pop_one(&self, requirement: &StackInput, stack: &mut Vec<Tracked>) -> Option<Tracked> {
        let top = stack.last()?;
        let ok = matches_requirement(requirement, top);
        if ok {
            Some(stack.pop().expect("non-empty"))
        } else {
            None
        }
    }

    fn pop_all(
        &self,
        effect: &ResolvedStackEffect,
        stack: &mut Vec<Tracked>,
    ) -> Result<Vec<Tracked>, String> {
        let mut popped = Vec::with_capacity(effect.inputs.len());
        for requirement in effect.inputs.iter().rev() {
            match self.pop_one(requirement, stack) {
                Some(value) => popped.push(value),
                None => return Err("stack underflow for instruction inputs".to_string()),
            }
        }
        popped.reverse();
        Ok(popped)
    }

    fn lift_fixed_effect(
        &mut self,
        instruction: &RawInstruction,
        source: SourceMapping,
        stack: &mut Vec<Tracked>,
        effect: &ResolvedStackEffect,
    ) -> Step {
        // instanceof produces Integer; checkcast is an alias handled
        // before this path; everything else creates one fresh value per
        // declared output.
        let popped = match self.pop_all(effect, stack) {
            Ok(popped) => popped,
            Err(reason) => return Step::Unsupported(reason),
        };
        let mut emitted = Vec::new();
        let mut outputs = Vec::new();
        for ty in &effect.outputs {
            let id = self.new_value(
                IrOperation::Algebraic {
                    opcode: instruction.opcode,
                    mnemonic: instruction.mnemonic,
                    inputs: popped.iter().map(|v| v.id).collect(),
                    outputs: vec![],
                },
                Some(ty.clone()),
                source,
            );
            outputs.push(id);
            stack.push(Tracked { id, ty: ty.clone() });
        }
        if outputs.is_empty() {
            let id = self.new_value(
                IrOperation::Algebraic {
                    opcode: instruction.opcode,
                    mnemonic: instruction.mnemonic,
                    inputs: popped.iter().map(|v| v.id).collect(),
                    outputs: Vec::new(),
                },
                None,
                source,
            );
            emitted.push(id);
        } else {
            emitted.extend(outputs);
        }
        Step::Emit(emitted)
    }
}

fn matches_requirement(requirement: &StackInput, value: &Tracked) -> bool {
    match requirement {
        StackInput::Exact(expected) => type_accepts(expected, &value.ty),
        StackInput::Category1 => value.slots() == 1,
        StackInput::Category2 => value.slots() == 2,
        StackInput::Reference => {
            value.ty.is_reference()
                || matches!(
                    value.ty,
                    VerificationType::UninitializedThis | VerificationType::Uninitialized(_)
                )
                || value.ty == VerificationType::Top
        }
    }
}

fn type_accepts(expected: &VerificationType, actual: &VerificationType) -> bool {
    use VerificationType as T;
    match (expected, actual) {
        (T::Integer, T::Integer)
        | (T::Float, T::Float)
        | (T::Long, T::Long)
        | (T::Double, T::Double) => true,
        (T::Top, _) => true,
        (expected_ref, other)
            if expected_ref.is_reference()
                || matches!(
                    expected_ref,
                    T::Null | T::UninitializedThis | T::Uninitialized(_)
                ) =>
        {
            matches!(
                other,
                T::Object(_) | T::Null | T::UninitializedThis | T::Uninitialized(_) | T::Top
            )
        }
        _ => false,
    }
}

/// Stack algebra with producer reuse: outputs alias popped producers
/// (JVMS 6.5 dup family; legal forms mirror the M2 `OperandStack`
/// implementation verified exhaustively in the M2 suite).
fn lift_stack_algebra(opcode: u8, stack: &mut Vec<Tracked>) -> Step {
    let n = stack.len();
    let is_cat2 = |depth: usize| -> bool { n > depth && stack[n - 1 - depth].slots() == 2 };
    // (consumed values, permutation of tail indices, bottom = 0)
    let plan: Result<(usize, Vec<usize>), &str> = match opcode {
        0x57 => {
            if n < 1 {
                Err("pop underflow")
            } else {
                Ok((1, Vec::new()))
            }
        }
        0x58 => {
            if is_cat2(0) {
                if n < 1 {
                    Err("pop2 underflow")
                } else {
                    Ok((1, Vec::new()))
                }
            } else if n >= 2 && !is_cat2(1) {
                Ok((2, Vec::new()))
            } else if n >= 1 {
                Ok((1, Vec::new()))
            } else {
                Err("pop2 underflow")
            }
        }
        0x59 => {
            if n < 1 || is_cat2(0) {
                Err("dup requires a category 1 value")
            } else {
                // JVMS 6.5: `..., value` becomes `..., value, value`, so the
                // one consumed value is rebuilt twice. Spelling it once made
                // `dup` a no-op, and every `new T[]{…}` / `dup; *astore` chain
                // then underflowed at its second `dup` and lost the whole
                // block to "not lifted into IR".
                Ok((1, vec![0, 0]))
            }
        }
        0x5a => {
            if n >= 2 && !is_cat2(0) && !is_cat2(1) {
                Ok((2, vec![1, 0, 1]))
            } else {
                Err("dup_x1 requires two category 1 values")
            }
        }
        0x5b => {
            if n >= 3 && !is_cat2(0) && !is_cat2(1) && !is_cat2(2) {
                Ok((3, vec![2, 0, 1, 2]))
            } else if n >= 2 && !is_cat2(0) && is_cat2(1) {
                Ok((2, vec![1, 0, 1]))
            } else {
                Err("dup_x2 form unsupported")
            }
        }
        0x5c => {
            if is_cat2(0) {
                Ok((1, vec![0, 0]))
            } else if n >= 2 && !is_cat2(1) {
                Ok((2, vec![0, 1, 0, 1]))
            } else {
                Err("dup2 form unsupported")
            }
        }
        0x5d => {
            if is_cat2(0) && n >= 2 && !is_cat2(1) {
                Ok((2, vec![1, 0, 1]))
            } else if n >= 3 && !is_cat2(0) && !is_cat2(1) && !is_cat2(2) {
                Ok((3, vec![1, 2, 0, 1, 2]))
            } else {
                Err("dup2_x1 form unsupported")
            }
        }
        0x5e => {
            if n >= 4 && !is_cat2(0) && !is_cat2(1) && !is_cat2(2) && !is_cat2(3) {
                Ok((4, vec![2, 3, 0, 1, 2, 3]))
            } else if n >= 3 && !is_cat2(0) && !is_cat2(1) && is_cat2(2) {
                Ok((3, vec![1, 2, 0, 1, 2]))
            } else if n >= 2 && is_cat2(1) {
                // form 2 (cat1 over cat2) and form 4 (cat2 over cat2)
                // share the permutation.
                Ok((2, vec![1, 0, 1]))
            } else {
                Err("dup2_x2 form unsupported")
            }
        }
        0x5f => {
            if n >= 2 && !is_cat2(0) && !is_cat2(1) {
                Ok((2, vec![1, 0]))
            } else {
                Err("swap requires two category 1 values")
            }
        }
        _ => return Step::Emit(Vec::new()),
    };
    let (consumed, permutation) = match plan {
        Ok(plan) => plan,
        Err(reason) => return Step::Unsupported(reason.to_string()),
    };
    if consumed > n {
        return Step::Unsupported("stack underflow".to_string());
    }
    let tail = stack[n - consumed..].to_vec();
    let rebuilt: Vec<Tracked> = permutation.iter().map(|i| tail[*i].clone()).collect();
    stack.truncate(n - consumed);
    stack.extend(rebuilt);
    Step::Emit(Vec::new())
}

fn stored_type_by_form(family: u16) -> VerificationType {
    match family {
        0 => VerificationType::Integer,
        1 => VerificationType::Long,
        2 => VerificationType::Float,
        3 => VerificationType::Double,
        _ => VerificationType::object("java/lang/Object"),
    }
}

fn operand_local(operands: &InstructionOperands) -> Option<u16> {
    match operands {
        InstructionOperands::Local(index) => Some(u16::from(*index)),
        _ => None,
    }
}

fn is_structural(opcode: u8) -> bool {
    matches!(
        opcode,
        0xb2 | 0xb3
            | 0xb4
            | 0xb5
            | 0xb6
            | 0xb7
            | 0xb8
            | 0xb9
            | 0xba
            | 0xbb
            | 0xbc
            | 0xbd
            | 0xc5
            | 0x2e..=0x35
            | 0x4f..=0x56
            | 0xbe
    )
}

fn verification_slot_width(ty: &VerificationType) -> u16 {
    ty.slot_width() as u16
}

fn class_name_at(pool: &ConstantPool, index: ConstantPoolIndex) -> Option<String> {
    pool.class_name(index).map(String::from)
}

fn handler_catch_type(
    pool: &ConstantPool,
    cfg: &ControlFlowGraph,
    handler: BasicBlockId,
) -> VerificationType {
    for edge_id in cfg.pred_of(handler) {
        if let Some(edge) = cfg.edge(*edge_id)
            && let EdgeKind::Exceptional(info) = edge.kind
        {
            let caught = info
                .catch_type
                .and_then(|index| class_name_at(pool, index))
                .unwrap_or_else(|| "java/lang/Throwable".to_string());
            return VerificationType::object(caught);
        }
    }
    VerificationType::object("java/lang/Throwable")
}

fn primitive_array_element(atype: u8) -> VerificationType {
    // JVMS 4.7.3 atype: 4 boolean, 5 char, 6 float, 7 double, 8 byte,
    // 9 short, 10 int; boolean..short model as Integer.
    match atype {
        6 => VerificationType::Float,
        7 => VerificationType::Double,
        _ => VerificationType::Integer,
    }
}

fn element_type_of(array: &VerificationType) -> VerificationType {
    if let VerificationType::Object(object) = array
        && let ReferenceClassType::Array(a) = &object.class_type
    {
        return (*a.component).clone();
    }
    VerificationType::Top
}

/// Element type for `*aload` given the array value's type.
///
/// The spelling follows JVMS 6.5 and the opcode table in
/// `classfile::bytecode::opcode`: 0x2E iaload, 0x2F laload, 0x30 faload,
/// 0x31 daload, 0x32 aaload, 0x33 baload, 0x34 caload, 0x35 saload. Getting
/// this off by one is not a cosmetic slip: `laload` typed as `int` leaves the
/// stack wanting a long at `lreturn`, the block then fails to lift, and every
/// method that reads from a `long`/`float`/`double`/reference array loses its
/// whole body (§15).
fn loaded_element_type(opcode: u8, array_type: &VerificationType) -> VerificationType {
    match opcode {
        // iaload produces int, and baload/caload/saload produce int as well
        // (JVMS 6.5: the component is sign- or zero-extended to int).
        0x2e | 0x33 | 0x34 | 0x35 => VerificationType::Integer,
        0x2f => VerificationType::Long,
        0x30 => VerificationType::Float,
        0x31 => VerificationType::Double,
        // aaload is the only one whose type comes from the array.
        0x32 => {
            let component = element_type_of(array_type);
            if component == VerificationType::Top {
                VerificationType::object("java/lang/Object")
            } else {
                component
            }
        }
        _ => VerificationType::Top,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::cfg_builder::build_cfg;
    use crate::analysis::limits::AnalysisLimits;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, CpEntry, code_payload};
    use crate::semantic::input::adapt_method;

    struct Fixture {
        code: Vec<u8>,
        handlers: Vec<(u16, u16, u16, u16)>,
        descriptor: String,
        flags: u16,
        max_stack: u16,
        max_locals: u16,
    }

    impl Default for Fixture {
        fn default() -> Self {
            Self {
                code: Vec::new(),
                handlers: Vec::new(),
                descriptor: "()V".to_string(),
                flags: 0x0009,
                max_stack: 8,
                max_locals: 8,
            }
        }
    }

    /// `setup` adds constant pool entries; returned patches write a u2
    /// index (big-endian) at the given code position.
    fn lift(
        fixture: &Fixture,
        setup: impl FnOnce(&mut ClassBuilder) -> Vec<(usize, u16, u8)>,
    ) -> AnalysisOutcome<MethodIR> {
        let mut builder = ClassBuilder::minimal();
        let patches = setup(&mut builder);
        let mut code = fixture.code.clone();
        for (position, value, width) in patches {
            if width == 2 {
                code[position] = (value >> 8) as u8;
                code[position + 1] = (value & 0xFF) as u8;
            } else {
                code[position] = (value & 0xFF) as u8;
            }
        }
        builder.method(
            fixture.flags,
            "m",
            &fixture.descriptor,
            vec![(
                "Code".to_string(),
                code_payload(
                    fixture.max_stack,
                    fixture.max_locals,
                    &code,
                    &fixture.handlers,
                    &[],
                ),
            )],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .expect("fixture must parse")
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).expect("adapt");
        let limits = AnalysisLimits::default();
        let cfg_outcome = build_cfg(&input, &limits);
        assert_eq!(
            cfg_outcome.status,
            AnalysisStatus::Complete,
            "cfg failed: {:?}",
            cfg_outcome.diagnostics
        );
        let cfg = cfg_outcome.result.expect("cfg must build");
        lift_method(&input, &cfg, &limits)
    }

    fn ops_of(outcome: &AnalysisOutcome<MethodIR>) -> Vec<IrOperation> {
        let ir = outcome.result.as_ref().expect("ir");
        ir.blocks
            .iter()
            .flat_map(|b| b.operations.iter())
            .map(|id| ir.value(*id).expect("value").operation.clone())
            .collect()
    }

    #[test]
    fn arithmetic_and_locals_lift_with_source_maps() {
        // iload_0 iload_1 iadd istore_0 iload_0 ireturn
        let fixture = Fixture {
            code: vec![0x1A, 0x1B, 0x60, 0x3B, 0x1A, 0xAC],
            descriptor: "(II)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(outcome.status, AnalysisStatus::Complete);
        let ops = ops_of(&outcome);
        assert_eq!(ops.len(), 5);
        assert!(matches!(&ops[0], IrOperation::LocalLoad { index: 0 }));
        assert!(matches!(
            &ops[2],
            IrOperation::Algebraic { opcode: 0x60, .. }
        ));
        assert!(matches!(&ops[3], IrOperation::LocalStore { index: 0, .. }));
        let ir = outcome.result.as_ref().unwrap();
        let block = &ir.blocks[0];
        let sources: Vec<u32> = block
            .operations
            .iter()
            .map(|id| ir.value(*id).unwrap().source.instruction_index)
            .collect();
        assert_eq!(sources, vec![0, 1, 2, 3, 4]);
        let IrTerminator::Return { value: Some(ret) } = &block.terminator else {
            panic!("expected typed return");
        };
        // The returned value mirrors the iadd producer through istore/iload.
        assert_eq!(*ret, block.operations[2]);
    }

    #[test]
    fn ldc_integer_constant_materialized() {
        // ldc #idx (Integer 42); ireturn
        let fixture = Fixture {
            code: vec![0x12, 0x00, 0xAC],
            descriptor: "()I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |b| {
            let index = b.push(CpEntry::Integer(42));
            vec![(1, index, 1)]
        });
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        assert!(matches!(
            &ops[0],
            IrOperation::Constant(IrConstant::Int(42))
        ));
    }

    #[test]
    fn ldc_w_loads_a_reference_and_ldc2_w_still_needs_category_2() {
        // javac reaches for `ldc_w` (0x13) as soon as a string literal's pool
        // index passes 255, which is routine for any large class: 16 of the 22
        // blocks M3 abandoned in a real jar were exactly this, refused with
        // "ldc2_w requires a Long/Double constant, found java/lang/String".
        // ldc_w #str; astore_1; aload_1; areturn
        let fixture = Fixture {
            code: vec![0x13, 0x00, 0x00, 0x4C, 0x1B, 0xB0],
            descriptor: "()Ljava/lang/Object;".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |b| {
            let text = b.utf8("tenant");
            let index = b.push(CpEntry::String(text));
            vec![(1, index, 2)]
        });
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        let IrOperation::Constant(IrConstant::Reference(_index)) = &ops[0] else {
            panic!("a string must lift as a reference constant: {ops:?}");
        };
        assert!(matches!(ops[1], IrOperation::LocalStore { index: 1, .. }));
        // The restriction itself stays: 0x14 has no reading other than a
        // Long/Double, so the same pool entry must still stop the block.
        // ldc2_w #str; lstore_1; return
        let wide = Fixture {
            code: vec![0x14, 0x00, 0x00, 0x3C, 0xB1],
            ..Fixture::default()
        };
        let outcome = lift(&wide, |b| {
            let text = b.utf8("tenant");
            let index = b.push(CpEntry::String(text));
            vec![(1, index, 2)]
        });
        let ir = outcome.result.as_ref().expect("ir");
        assert!(
            matches!(&ir.blocks[0].lifted, Lifted::Unsupported { reason }
                if reason.contains("ldc2_w")),
            "ldc2_w must stay confined to category 2: {:?}",
            ir.blocks[0].lifted
        );
    }

    #[test]
    fn object_lifecycle_new_dup_init_store() {
        // new #cls; dup; invokespecial #mref; astore_1; return
        let fixture = Fixture {
            code: vec![0xBB, 0x00, 0x00, 0x59, 0xB7, 0x00, 0x00, 0x4C, 0xB1],
            descriptor: "()V".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |b| {
            let cls = b.class("Foo");
            let nat = b.name_and_type("<init>", "()V");
            let mref = b.methodref(cls, nat);
            vec![(1, cls, 2), (5, mref, 2)]
        });
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        assert!(matches!(&ops[0], IrOperation::ObjectCreation { .. }));
        let IrOperation::Call { kind, site, inputs } = &ops[1] else {
            panic!("init call expected: {ops:?}");
        };
        assert_eq!(*kind, InvokeKind::Special);
        assert_eq!(site.name, "<init>");
        assert_eq!(inputs.len(), 1);
        assert!(matches!(ops[2], IrOperation::LocalStore { index: 1, .. }));
    }

    #[test]
    fn control_terminators_built() {
        // 0 iload_0; 1 ifeq +8 -> 9; 4 iconst_1; 5 istore_1; 6 goto +3 -> 9;
        // 9 iconst_2; 10 istore_1; 11 return
        let fixture = Fixture {
            code: vec![
                0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x03, 0x05, 0x3C, 0xB1,
            ],
            descriptor: "(I)V".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ir = outcome.result.unwrap();
        let branch = ir
            .blocks
            .iter()
            .find(|b| matches!(b.terminator, IrTerminator::Branch { .. }))
            .expect("branch block");
        let IrTerminator::Branch {
            condition,
            target,
            fall_through,
        } = &branch.terminator
        else {
            unreachable!()
        };
        assert_eq!(condition.len(), 1);
        assert_ne!(target, fall_through);
        assert!(
            ir.blocks
                .iter()
                .any(|b| matches!(b.terminator, IrTerminator::Jump { .. }))
        );
    }

    #[test]
    fn null_tests_lift_to_conditional_branches() {
        // `ifnull`/`ifnonnull` pop one reference and keep the same two
        // edges as the `if*` family; they belong to the control form the
        // IR models, not to the unliftable remainder.
        // 0 aload_0; 1 ifnull +5 -> 6; 4 iconst_1; 5 ireturn;
        // 6 iconst_2; 7 ireturn
        let fixture = Fixture {
            code: vec![0x2A, 0xC6, 0x00, 0x05, 0x04, 0xAC, 0x05, 0xAC],
            descriptor: "(Ljava/lang/Object;)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ir = outcome.result.unwrap();
        let branches = ir
            .blocks
            .iter()
            .filter(|b| matches!(b.terminator, IrTerminator::Branch { .. }))
            .collect::<Vec<_>>();
        assert_eq!(branches.len(), 1, "{branches:?}");
        let IrTerminator::Branch {
            condition,
            target,
            fall_through,
        } = &branches[0].terminator
        else {
            unreachable!()
        };
        assert_eq!(condition.len(), 1, "the tested reference only");
        assert_ne!(target, fall_through, "two distinct edges");
    }

    #[test]
    fn join_creates_block_params() {
        // merge block @11 reads slot 1 written differently on both arms.
        // 0 iload_0; 1 ifeq +8 -> 9 (else arm); 4 iconst_1; 5 istore_1;
        // 6 goto +5 -> 11; 9 iconst_2; 10 istore_1; 11 iload_1; 12 istore_2;
        // 13 return
        let fixture = Fixture {
            code: vec![
                0x1A, 0x99, 0x00, 0x08, 0x04, 0x3C, 0xA7, 0x00, 0x05, 0x05, 0x3C, 0x1B, 0x3D, 0xB1,
            ],
            descriptor: "(I)V".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ir = outcome.result.unwrap();
        let has_join_param = ir.values.iter().any(|value| {
            matches!(
                &value.operation,
                IrOperation::BlockParam {
                    which: BlockParamSource::Local(1),
                    ..
                }
            )
        });
        assert!(has_join_param, "join slot 1 must yield a BlockParam");
    }

    #[test]
    fn handler_entry_uses_exception_flow_value() {
        // guard (0,3) -> handler 3 catch 0(Throwable)
        // 0 nop; 1 nop; 2 nop; 3 astore_1; 4 return
        let fixture = Fixture {
            code: vec![0x00, 0x00, 0x00, 0x4C, 0xB1],
            handlers: vec![(0, 3, 3, 0)],
            descriptor: "()V".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ir = outcome.result.unwrap();
        let handler = ir
            .blocks
            .iter()
            .find(|b| b.id == ir.cfg.block_at_offset(3).unwrap())
            .expect("handler block");
        let first = ir.value(*handler.operations.first().unwrap()).unwrap();
        let IrOperation::LocalStore { value, .. } = &first.operation else {
            panic!("handler store expected: {first:?}");
        };
        let producer = ir.value(*value).unwrap();
        assert!(matches!(
            producer.operation,
            IrOperation::ExceptionFlow {
                handler_param: true,
                ..
            }
        ));
    }

    #[test]
    fn iinc_produces_incremented_value() {
        let fixture = Fixture {
            code: vec![0x84, 0x00, 0x01, 0x1A, 0xAC],
            descriptor: "(I)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        assert!(matches!(
            ops[0],
            IrOperation::Increment {
                index: 0,
                delta: 1,
                ..
            }
        ));
    }

    /// JVMS 6.5: `wide iinc` keeps the `wide` opcode and carries its own
    /// 16-bit index and constant, so the decoder records it as a `wide`
    /// instruction with `WideIinc` operands. Reading only `WideLocal` there
    /// reported a legal instruction as a missing operand and stopped the block.
    #[test]
    fn wide_iinc_produces_incremented_value() {
        let fixture = Fixture {
            code: vec![0xC4, 0x84, 0x00, 0x00, 0x00, 0x02, 0x1A, 0xAC],
            descriptor: "(I)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        assert!(matches!(
            ops[0],
            IrOperation::Increment {
                index: 0,
                delta: 2,
                ..
            }
        ));
    }

    #[test]
    fn reserved_opcode_marks_block_unsupported() {
        let fixture = Fixture {
            code: vec![0xFE, 0xB1],
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        let ir = outcome.result.as_ref().expect("partial keeps ir");
        assert!(
            ir.blocks
                .iter()
                .any(|b| matches!(b.lifted, Lifted::Unsupported { .. }))
        );
    }

    #[test]
    fn dup_over_double_produces_alias() {
        // dconst_1 dconst_1 dup2_x2 (form 4) dreturn; result top = val2.
        let fixture = Fixture {
            code: vec![0x0E, 0x0E, 0x5E, 0xB0],
            descriptor: "()D".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ir = outcome.result.unwrap();
        let block = &ir.blocks[0];
        let IrTerminator::Return { value: Some(ret) } = &block.terminator else {
            panic!("typed return expected");
        };
        assert_eq!(*ret, block.operations[1]);
    }

    #[test]
    fn invoke_virtual_resolves_descriptor() {
        // 0 aload_0; 1 invokevirtual #mref; 4 ireturn
        let fixture = Fixture {
            code: vec![0x2A, 0xB6, 0x00, 0x00, 0xAC],
            descriptor: "(LFoo;)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |b| {
            let cls = b.class("Foo");
            let nat = b.name_and_type("bar", "()I");
            let mref = b.methodref(cls, nat);
            vec![(2, mref, 2)]
        });
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        let IrOperation::Call { kind, site, inputs } = &ops[1] else {
            panic!("call expected: {ops:?}");
        };
        assert_eq!(*kind, InvokeKind::Virtual);
        assert_eq!(site.name, "bar");
        assert_eq!(inputs.len(), 1);
    }

    #[test]
    fn getfield_producer_and_types() {
        // 0 aload_0; 1 getfield #fref (I); 4 ireturn
        let fixture = Fixture {
            code: vec![0x2A, 0xB4, 0x00, 0x00, 0xAC],
            descriptor: "(LFoo;)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |b| {
            let cls = b.class("Foo");
            let nat = b.name_and_type("val", "I");
            let fref = b.push(CpEntry::Fieldref(cls, nat));
            vec![(2, fref, 2)]
        });
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        let IrOperation::Field { kind, access, .. } = &ops[1] else {
            panic!("field expected: {ops:?}");
        };
        assert_eq!(*kind, FieldAccessKind::Get);
        assert_eq!(access.name, "val");
    }

    #[test]
    fn array_load_store_and_length() {
        // 0 aload_0; 1 iload_1; 2 iaload; 3 istore_2; 4 aload_0;
        // 5 arraylength (0xBE); 6 ireturn
        //
        // The load byte is 0x2E: `iaload`. It previously read 0x2F, which is
        // `laload`, and the off-by-one in `loaded_element_type` typed that as an
        // int - so the two mistakes cancelled and the fixture passed while
        // claiming something false about the JVM (§15, JVMS 6.5).
        let fixture = Fixture {
            code: vec![0x2A, 0x1B, 0x2E, 0x3D, 0x2A, 0xBE, 0xAC],
            descriptor: "([II)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ops = ops_of(&outcome);
        let IrOperation::Array {
            kind:
                ArrayOpKind::Access {
                    store: false,
                    element,
                },
            ..
        } = &ops[2]
        else {
            panic!("iaload expected: {ops:?}");
        };
        assert_eq!(*element, VerificationType::Integer);
        assert!(matches!(
            &ops[5],
            IrOperation::Array {
                kind: ArrayOpKind::Length,
                ..
            }
        ));
    }

    #[test]
    fn switch_terminator_covers_table_cases() {
        // 0 iload_0; 1 tableswitch pad2 default +23 -> 24 low 0 high 1
        // case0 +23 -> 24 case1 +23 -> 24; 24 iconst_0; 25 ireturn
        let mut code = vec![0x1Au8, 0xAA, 0x00, 0x00];
        code.extend_from_slice(&23i32.to_be_bytes());
        code.extend_from_slice(&0i32.to_be_bytes());
        code.extend_from_slice(&1i32.to_be_bytes());
        code.extend_from_slice(&23i32.to_be_bytes());
        code.extend_from_slice(&23i32.to_be_bytes());
        code.extend_from_slice(&[0x03, 0xAC]);
        assert_eq!(code.len(), 26);
        let fixture = Fixture {
            code,
            descriptor: "(I)I".to_string(),
            ..Fixture::default()
        };
        let outcome = lift(&fixture, |_| Vec::new());
        assert_eq!(
            outcome.status,
            AnalysisStatus::Complete,
            "{:?}",
            outcome.diagnostics
        );
        let ir = outcome.result.unwrap();
        let switch = ir
            .blocks
            .iter()
            .find(|b| matches!(b.terminator, IrTerminator::Switch { .. }))
            .expect("switch block");
        let IrTerminator::Switch {
            selector,
            default,
            cases,
        } = &switch.terminator
        else {
            unreachable!()
        };
        assert_eq!(cases.len(), 2);
        let _ = selector;
        assert_eq!(ir.cfg.block(*default).unwrap().start_offset, 24);
        let case0 = cases[0].expect("case 0 block");
        assert_eq!(ir.cfg.block(case0).unwrap().start_offset, 24);
    }
}
