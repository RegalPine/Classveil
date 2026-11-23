//! CFG construction from decoded bytecode (JRX-M3-003).
//!
//! Leader discovery, block partitioning, normal edges derived from the
//! M2 `ControlContract` and exceptional edges derived from the Code
//! exception table with first-match semantics. Structure only: the
//! builder never consults frames, so CFG facts exist even for class
//! versions without StackMapTable (frozen plan decision 7).
//!
//! Deterministic: leaders are a sorted set, ids follow offset order,
//! edges are ordered by (source offset, kind, target offset). Resource
//! budgets cap blocks and edges; structural defects that M1 decoding
//! already should have precluded (targets off an instruction boundary)
//! fail the outcome instead of panicking.

use std::collections::{BTreeMap, BTreeSet};

use super::cfg::{
    BasicBlock, BasicBlockId, BlockKind, BlockTerminator, ControlFlowGraph, EdgeKind,
    ExceptionalEdgeInfo, NormalEdgeKind, TerminatorKind,
};
use super::diagnostics::{AnalysisDiagnosticContext, AnalysisStage, codes};
use super::error::AnalysisError;
use super::limits::AnalysisLimits;
use super::{AnalysisOutcome, AnalysisStatistics, AnalysisStatus};
use crate::classfile::bytecode::instruction::RawInstruction;
use crate::classfile::code::ExceptionHandler;
use crate::classfile::diagnostics::{ClassDiagnostic, DiagnosticSeverity};
use crate::semantic::input::SemanticMethodInput;
use crate::semantic::instruction::registry::{ControlContract, semantic_definition};

/// Build the method-level control flow graph (JRX-M3-003 §12).
pub fn build_cfg(
    input: &SemanticMethodInput<'_>,
    limits: &AnalysisLimits,
) -> AnalysisOutcome<ControlFlowGraph> {
    let method = crate::semantic::input::method_label(input.class_file, input.method);
    let context_base = AnalysisDiagnosticContext {
        method: Some(&method),
        block_offset: None,
        bytecode_offset: None,
        stage: Some(AnalysisStage::Cfg),
    };
    let decoded = match &input.code.bytecode {
        Some(decoded) => decoded,
        None => {
            return outcome_failed(
                &context_base,
                codes::ANL_CFG_002,
                "bytecode is not decoded; CFG construction requires the M1 decode stage",
            );
        }
    };
    let instructions = &decoded.instructions;
    if instructions.is_empty() {
        return outcome_failed(
            &context_base,
            codes::ANL_CFG_002,
            "empty instruction stream cannot form a CFG",
        );
    }
    let code_length = input.code.code.len() as u32;

    // Legacy subroutines: whole-method Unsupported, no CFG (frozen decision 7).
    if instructions.iter().any(|instruction| {
        semantic_definition(instruction.opcode)
            .is_some_and(|definition| definition.control == ControlContract::Subroutine)
    }) {
        let diagnostic = context_base.diagnostic(
            DiagnosticSeverity::Warning,
            codes::ANL_LIFT_002,
            "jsr/ret subroutines are not supported for CFG construction",
        );
        return AnalysisOutcome::with_status(
            AnalysisStatus::Unsupported,
            None,
            vec![diagnostic],
            AnalysisStatistics::default(),
        );
    }

    let mut diagnostics: Vec<ClassDiagnostic> = Vec::new();

    // Helper: record an invalid-target defect; M1 decoding/validation
    // normally precludes these, so any occurrence fails the outcome with
    // structured diagnostics instead of producing an ill-formed graph.
    macro_rules! defect {
        ($offset:expr, $code:expr, $message:expr) => {{
            let context = AnalysisDiagnosticContext {
                bytecode_offset: Some($offset),
                ..context_base
            };
            diagnostics.push(context.diagnostic(DiagnosticSeverity::Error, $code, $message));
            return AnalysisOutcome::with_status(
                AnalysisStatus::Failed,
                None,
                diagnostics,
                AnalysisStatistics {
                    blocks: 0,
                    ..AnalysisStatistics::default()
                },
            );
        }};
    }

    // --- Leader discovery (JRX-M3-003 §5). ---
    let mut leaders: BTreeSet<u32> = BTreeSet::new();
    leaders.insert(0);
    for instruction in instructions {
        let offset = instruction.offset;
        let next = offset + instruction.length;
        let control = semantic_definition(instruction.opcode)
            .map(|definition| definition.control)
            .unwrap_or(ControlContract::FallThrough);
        if !matches!(control, ControlContract::FallThrough) && next < code_length {
            leaders.insert(next);
        }
        for target in instruction.operands.branch_targets(offset) {
            match validate_target(target, code_length, &|o| decoded.boundaries.is_boundary(o)) {
                Ok(target) => {
                    leaders.insert(target);
                }
                Err(message) => defect!(offset, codes::ANL_CFG_001, message),
            }
        }
    }
    for handler in &input.code.exception_table {
        for candidate in [
            u32::from(handler.start_pc),
            u32::from(handler.end_pc),
            u32::from(handler.handler_pc),
        ] {
            if candidate > code_length {
                defect!(
                    candidate,
                    codes::ANL_CFG_003,
                    format!("exception table offset {candidate} exceeds code length {code_length}")
                );
            }
            // Guard boundaries must land on instruction boundaries; the M1
            // validation stage normally guarantees this.
            if candidate == code_length || decoded.boundaries.is_boundary(candidate) {
                leaders.insert(candidate);
            } else {
                defect!(
                    candidate,
                    codes::ANL_CFG_003,
                    format!("exception table offset {candidate} is not an instruction boundary")
                );
            }
        }
    }

    // --- Partitioning (JRX-M3-003 §6). ---
    if leaders.len() as u32 > limits.max_blocks_per_method {
        let context = AnalysisDiagnosticContext { ..context_base };
        diagnostics.push(context.diagnostic(
            DiagnosticSeverity::Warning,
            codes::ANL_RES_001,
            format!(
                "block budget exceeded: {} leaders over limit {}",
                leaders.len(),
                limits.max_blocks_per_method
            ),
        ));
        return AnalysisOutcome::with_status(
            AnalysisStatus::Partial,
            None,
            diagnostics,
            AnalysisStatistics::default(),
        );
    }
    let leaders: Vec<u32> = leaders.into_iter().collect();
    let blocks_len = leaders.len() as u32 + 1;
    let handler_set: BTreeSet<u32> = input
        .code
        .exception_table
        .iter()
        .map(|handler| u32::from(handler.handler_pc))
        .collect();

    let mut blocks: Vec<BasicBlock> = Vec::with_capacity(leaders.len() + 1);
    // Map from leader offset to block id for edge construction.
    let mut offset_to_block: BTreeMap<u32, BasicBlockId> = BTreeMap::new();
    for (index, start) in leaders.iter().enumerate() {
        let end = leaders.get(index + 1).copied().unwrap_or(code_length);
        let start_index = instruction_index(instructions, *start);
        let end_index = if index + 1 < leaders.len() {
            instruction_index(instructions, leaders[index + 1])
        } else {
            instructions.len()
        };
        // Degenerate code (zero-length or an empty leading block) has
        // no terminator to model; reject with a diagnostic instead of
        // underflowing the instruction index (fuzz FZ-001 regression).
        let Some(last_index) = end_index.checked_sub(1) else {
            let context = AnalysisDiagnosticContext { ..context_base };
            diagnostics.push(context.diagnostic(
                DiagnosticSeverity::Warning,
                codes::ANL_LIFT_002,
                format!("block at offset {start} contains no instructions"),
            ));
            return AnalysisOutcome::with_status(
                AnalysisStatus::Unsupported,
                None,
                diagnostics,
                AnalysisStatistics::default(),
            );
        };
        let last = &instructions[last_index];
        let terminator = terminator_of(last, code_length);
        let kind = if *start == 0 {
            BlockKind::Entry
        } else if handler_set.contains(start) {
            BlockKind::Handler
        } else {
            BlockKind::Normal
        };
        offset_to_block.insert(*start, BasicBlockId(index as u32));
        blocks.push(BasicBlock {
            id: BasicBlockId(index as u32),
            kind,
            start_offset: *start,
            end_offset: end,
            instruction_range: (start_index as u32, end_index as u32),
            terminator,
        });
    }
    let exit_id = BasicBlockId(blocks.len() as u32);
    blocks.push(BasicBlock {
        id: exit_id,
        kind: BlockKind::Exit,
        start_offset: code_length,
        end_offset: code_length,
        instruction_range: (instructions.len() as u32, instructions.len() as u32),
        terminator: BlockTerminator {
            kind: TerminatorKind::Exit,
            instruction_offset: code_length,
            target: None,
            cases: Vec::new(),
        },
    });

    // --- Normal edges (JRX-M3-003 §7). ---
    let mut edges: Vec<(BasicBlockId, BasicBlockId, EdgeKind)> = Vec::new();
    let mut edge_count = 0u32;
    let mut exceeded = false;
    for block_index in 0..blocks.len() - 1 {
        let block = &blocks[block_index];
        let id = BasicBlockId(block_index as u32);
        let next_block = blocks.get(block_index + 1).map(|b| b.id).unwrap_or(exit_id);
        let fall_through = if block.end_offset >= code_length {
            exit_id
        } else {
            next_block
        };
        let mut push = |edges: &mut Vec<(BasicBlockId, BasicBlockId, EdgeKind)>,
                        target: BasicBlockId,
                        kind: NormalEdgeKind| {
            if edge_count >= limits.max_edges_per_method {
                exceeded = true;
                return;
            }
            edges.push((id, target, EdgeKind::Normal(kind)));
            edge_count += 1;
        };
        match block.terminator.kind {
            TerminatorKind::ConditionalBranch => {
                push(&mut edges, fall_through, NormalEdgeKind::FallThrough);
                if let Some(target) = block
                    .terminator
                    .target
                    .and_then(|o| offset_to_block.get(&o))
                {
                    push(&mut edges, *target, NormalEdgeKind::ConditionalBranch);
                }
            }
            TerminatorKind::Goto => {
                if let Some(target) = block
                    .terminator
                    .target
                    .and_then(|o| offset_to_block.get(&o))
                {
                    push(&mut edges, *target, NormalEdgeKind::Goto);
                }
            }
            TerminatorKind::Switch => {
                let mut seen: BTreeSet<BasicBlockId> = BTreeSet::new();
                if let Some(default) = block
                    .terminator
                    .target
                    .and_then(|o| offset_to_block.get(&o))
                {
                    push(&mut edges, *default, NormalEdgeKind::SwitchDefault);
                    seen.insert(*default);
                }
                for case in block.terminator.cases.clone() {
                    let fresh = offset_to_block
                        .get(&case)
                        .copied()
                        .filter(|target| seen.insert(*target));
                    if let Some(target) = fresh {
                        push(&mut edges, target, NormalEdgeKind::SwitchCase);
                    }
                }
            }
            TerminatorKind::Return => {
                push(&mut edges, exit_id, NormalEdgeKind::FallThrough);
            }
            TerminatorKind::Throw | TerminatorKind::Subroutine => {
                // No normal successor: exceptional edges or caller propagation.
            }
            TerminatorKind::FallThrough => {
                push(&mut edges, fall_through, NormalEdgeKind::FallThrough);
            }
            // The virtual exit is never partitioned here; defensive only.
            TerminatorKind::Exit => {}
        }
        if exceeded {
            break;
        }
    }
    if exceeded {
        diagnostics.push(context_base.diagnostic(
            DiagnosticSeverity::Warning,
            codes::ANL_RES_001,
            format!(
                "edge budget exceeded: limit {}",
                limits.max_edges_per_method
            ),
        ));
        return AnalysisOutcome::with_status(
            AnalysisStatus::Partial,
            None,
            diagnostics,
            AnalysisStatistics {
                blocks: blocks.len() as u32,
                edges: edge_count,
                ..AnalysisStatistics::default()
            },
        );
    }

    // --- Exceptional edges (JRX-M3-003 §9, first-match). ---
    for (handler_index, handler) in input.code.exception_table.iter().enumerate() {
        let target = match offset_to_block.get(&u32::from(handler.handler_pc)) {
            Some(id) => *id,
            None => continue, // flagged Partial above
        };
        let (start, end) = (u32::from(handler.start_pc), u32::from(handler.end_pc));
        if start >= end {
            continue;
        }
        for block in &blocks[..blocks.len() - 1] {
            if block.start_offset >= end || block.end_offset <= start {
                continue;
            }
            // First-match: only when this entry is the first covering any
            // instruction of the block. Partitioning keeps coverage uniform.
            if first_match(&input.code.exception_table, block.start_offset) != Some(handler_index) {
                continue;
            }
            let info = ExceptionalEdgeInfo {
                guard_start: start,
                guard_end: end,
                handler_index: handler_index as u32,
                catch_type: handler.catch_type,
            };
            if edge_count >= limits.max_edges_per_method {
                diagnostics.push(context_base.diagnostic(
                    DiagnosticSeverity::Warning,
                    codes::ANL_RES_001,
                    "edge budget exceeded while adding exceptional edges",
                ));
                return AnalysisOutcome::with_status(
                    AnalysisStatus::Partial,
                    None,
                    diagnostics,
                    AnalysisStatistics {
                        blocks: blocks.len() as u32,
                        edges: edge_count,
                        ..AnalysisStatistics::default()
                    },
                );
            }
            edges.push((block.id, target, EdgeKind::Exceptional(info)));
            edge_count += 1;
        }
    }

    match ControlFlowGraph::assemble(blocks, edges, code_length) {
        Ok(graph) => AnalysisOutcome::with_status(
            AnalysisStatus::Complete,
            Some(graph),
            diagnostics,
            AnalysisStatistics {
                blocks: blocks_len,
                edges: edge_count,
                ..AnalysisStatistics::default()
            },
        ),
        Err(error) => outcome_failed_with(&context_base, &error, diagnostics),
    }
}

/// Validate one computed branch target against the code bounds and the
/// instruction boundary map.
fn validate_target(
    target: i64,
    code_length: u32,
    is_boundary: &impl Fn(u32) -> bool,
) -> Result<u32, String> {
    if target < 0 || target >= i64::from(code_length) {
        return Err(format!(
            "branch target {target} outside code bounds [0, {code_length})"
        ));
    }
    let target = target as u32;
    if !is_boundary(target) {
        return Err(format!(
            "branch target {target} is not an instruction boundary"
        ));
    }
    Ok(target)
}

fn instruction_index(instructions: &[RawInstruction], offset: u32) -> usize {
    instructions
        .iter()
        .position(|instruction| instruction.offset == offset)
        .unwrap_or(0)
}

fn terminator_of(last: &RawInstruction, code_length: u32) -> BlockTerminator {
    let control = semantic_definition(last.opcode)
        .map(|definition| definition.control)
        .unwrap_or(ControlContract::FallThrough);
    let kind = match control {
        ControlContract::ConditionalBranch => TerminatorKind::ConditionalBranch,
        ControlContract::UnconditionalBranch => TerminatorKind::Goto,
        ControlContract::Switch => TerminatorKind::Switch,
        ControlContract::Return => TerminatorKind::Return,
        ControlContract::Throw => TerminatorKind::Throw,
        ControlContract::Subroutine => TerminatorKind::Subroutine,
        ControlContract::FallThrough => TerminatorKind::FallThrough,
    };
    let resolve = |target: i64| -> Option<u32> {
        if target >= 0 && target < i64::from(code_length) {
            Some(target as u32)
        } else {
            None
        }
    };
    let (target, cases) = match &last.operands {
        crate::classfile::bytecode::instruction::InstructionOperands::Branch(delta) => (
            resolve(i64::from(last.offset) + i64::from(*delta)),
            Vec::new(),
        ),
        crate::classfile::bytecode::instruction::InstructionOperands::TableSwitch {
            default,
            offsets,
            ..
        } => {
            let base = i64::from(last.offset);
            (
                resolve(base + i64::from(*default)),
                offsets
                    .iter()
                    .filter_map(|d| resolve(base + i64::from(*d)))
                    .collect(),
            )
        }
        crate::classfile::bytecode::instruction::InstructionOperands::LookupSwitch {
            default,
            pairs,
        } => {
            let base = i64::from(last.offset);
            (
                resolve(base + i64::from(*default)),
                pairs
                    .iter()
                    .filter_map(|(_, d)| resolve(base + i64::from(*d)))
                    .collect(),
            )
        }
        _ => (None, Vec::new()),
    };
    BlockTerminator {
        kind,
        instruction_offset: last.offset,
        target,
        cases,
    }
}

/// Exception table first-match for a guarded offset (JVMS 2.6.4.1 order).
fn first_match(table: &[ExceptionHandler], offset: u32) -> Option<usize> {
    table.iter().position(|handler| {
        u32::from(handler.start_pc) <= offset && offset < u32::from(handler.end_pc)
    })
}

fn structural_diagnostic(
    context: &AnalysisDiagnosticContext<'_>,
    error: &AnalysisError,
) -> Vec<ClassDiagnostic> {
    vec![context.diagnostic(DiagnosticSeverity::Error, error.code(), error.to_string())]
}

fn outcome_failed_with(
    context: &AnalysisDiagnosticContext<'_>,
    error: &AnalysisError,
    mut diagnostics: Vec<ClassDiagnostic>,
) -> AnalysisOutcome<ControlFlowGraph> {
    diagnostics.extend(structural_diagnostic(context, error));
    AnalysisOutcome::with_status(
        AnalysisStatus::Failed,
        None,
        diagnostics,
        AnalysisStatistics::default(),
    )
}

fn outcome_failed(
    context: &AnalysisDiagnosticContext<'_>,
    code: &str,
    message: &str,
) -> AnalysisOutcome<ControlFlowGraph> {
    AnalysisOutcome::with_status(
        AnalysisStatus::Failed,
        None,
        vec![context.diagnostic(DiagnosticSeverity::Error, code, message)],
        AnalysisStatistics::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::input::adapt_method;

    fn analyze(
        code: &[u8],
        handlers: &[(u16, u16, u16, u16)],
        limits: &AnalysisLimits,
    ) -> (
        crate::classfile::structure::ClassFile,
        AnalysisOutcome<ControlFlowGraph>,
    ) {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            0x0001,
            "m",
            "()I",
            vec![("Code".to_string(), code_payload(2, 4, code, handlers, &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .expect("test class must parse")
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).expect("adapt");
        let outcome = build_cfg(&input, limits);
        (class, outcome)
    }

    fn default_limits() -> AnalysisLimits {
        AnalysisLimits::default()
    }

    #[test]
    fn conditional_diamond_splits_blocks_and_edges() {
        // 0: iconst_1; 1: ifeq +4 -> 5; 4: ireturn; 5..8: nops + ireturn tail
        let code = [0x04, 0x99, 0x00, 0x04, 0xAC, 0x00, 0x04, 0xAC];
        let (_class, outcome) = analyze(&code, &[], &default_limits());
        assert_eq!(outcome.status, AnalysisStatus::Complete);
        let graph = outcome.result.expect("cfg");
        // leaders: 0, 4 (fall-through), 5 (target) + exit
        assert_eq!(graph.block_count(), 4);
        let b0 = graph.entry();
        assert_eq!(graph.normal_successors(b0).len(), 2);
        assert_eq!(
            graph.block_at_offset(5),
            Some(BasicBlockId(2)),
            "target block starts at leader 5"
        );
        // block ranges tile [0, code_length)
        assert_eq!(graph.blocks()[0].end_offset, 4);
        assert_eq!(graph.blocks()[1].start_offset, 4);
        assert_eq!(graph.blocks()[1].terminator.kind, TerminatorKind::Return);
    }

    #[test]
    fn backward_goto_forms_loop_back_edge() {
        // 0: nop; 1: ifeq +6 -> 7; 4: goto -3 -> 1; 7: return
        let code = [0x00, 0x99, 0x00, 0x06, 0xA7, 0xFF, 0xFD, 0xB1];
        let (_class, outcome) = analyze(&code, &[], &default_limits());
        let graph = outcome.result.expect("cfg");
        let branch_block = graph.block_at_offset(1).unwrap();
        let goto_block = graph.block_at_offset(4).unwrap();
        let targets = graph.normal_successors(branch_block);
        assert!(targets.contains(&goto_block));
        // goto goes back to the ifeq block: successor offset < source offset
        assert_eq!(graph.normal_successors(goto_block), vec![branch_block]);
        assert_eq!(
            graph.block(goto_block).unwrap().terminator.kind,
            TerminatorKind::Goto
        );
    }

    #[test]
    fn tableswitch_default_and_cases() {
        // 0: iload_0; 1: tableswitch pad2 default +26 -> 27, low 0 high 1,
        // case0 +23 -> 24, case1 +26 -> 27; 24: goto +3 -> 27; 27: return
        let mut code = vec![0x1Au8, 0xAA, 0x00, 0x00];
        code.extend_from_slice(&26i32.to_be_bytes()); // default
        code.extend_from_slice(&0i32.to_be_bytes()); // low
        code.extend_from_slice(&1i32.to_be_bytes()); // high
        code.extend_from_slice(&23i32.to_be_bytes()); // case 0 -> 24
        code.extend_from_slice(&26i32.to_be_bytes()); // case 1 -> 27
        code.extend_from_slice(&[0xA7, 0x00, 0x03]); // goto 27
        code.push(0xB1); // return @27
        assert_eq!(code.len(), 28);
        let (_class, outcome) = analyze(&code, &[], &default_limits());
        let graph = outcome.result.expect("cfg");
        let switch_block = graph.block_at_offset(1).unwrap();
        let successors = graph.normal_successors(switch_block);
        // distinct targets: default 27, case0 24, case1 27 (deduplicated)
        assert_eq!(successors.len(), 2, "duplicate targets merge");
        let edge_kinds: Vec<NormalEdgeKind> = graph
            .succ_of(switch_block)
            .iter()
            .filter_map(|id| graph.edge(*id))
            .filter_map(|edge| match edge.kind {
                EdgeKind::Normal(kind) => Some(kind),
                EdgeKind::Exceptional(_) => None,
            })
            .collect();
        assert_eq!(
            edge_kinds,
            vec![NormalEdgeKind::SwitchDefault, NormalEdgeKind::SwitchCase]
        );
        assert_eq!(
            graph.block(switch_block).unwrap().terminator.cases,
            vec![24, 27]
        );
    }

    #[test]
    fn athrow_gets_exceptional_edge_to_handler() {
        // 0: iconst_1; 1: athrow; 2..4: nop; 4: return; guard (0,2)->4 catch 0
        let code = [0x04, 0xBF, 0x00, 0x00, 0xB1];
        let handlers = [(0u16, 2u16, 4u16, 0u16)];
        let (_class, outcome) = analyze(&code, &handlers, &default_limits());
        let graph = outcome.result.expect("cfg");
        let thrower = graph.block_at_offset(0).unwrap();
        let handler = graph.block_at_offset(4).unwrap();
        assert_eq!(graph.block(handler).unwrap().kind, BlockKind::Handler);
        assert!(graph.normal_successors(thrower).is_empty());
        assert_eq!(graph.exceptional_successors(thrower), vec![handler]);
        let edge = graph
            .succ_of(thrower)
            .iter()
            .filter_map(|id| graph.edge(*id))
            .find(|edge| edge.kind.is_exceptional())
            .expect("exceptional edge");
        match edge.kind {
            EdgeKind::Exceptional(info) => {
                assert_eq!((info.guard_start, info.guard_end), (0, 2));
                assert_eq!(info.handler_index, 0);
                assert_eq!(info.catch_type, None, "catch_type 0 is Throwable");
            }
            EdgeKind::Normal(_) => unreachable!(),
        }
    }

    #[test]
    fn overlapping_guards_use_first_match() {
        // eight nops; entries A=(0,3,6) B=(1,4,7)
        let code = [0x00u8; 8];
        let handlers = [(0u16, 3u16, 6u16, 1u16), (1u16, 4u16, 7u16, 0u16)];
        let (_class, outcome) = analyze(&code, &handlers, &default_limits());
        let graph = outcome.result.expect("cfg");
        let handler_a = graph.block_at_offset(6).unwrap();
        let handler_b = graph.block_at_offset(7).unwrap();
        // block [0,1): first match A; block [1,3): A still first; block [3,4): B
        assert_eq!(
            graph.exceptional_successors(graph.block_at_offset(0).unwrap()),
            vec![handler_a]
        );
        assert_eq!(
            graph.exceptional_successors(graph.block_at_offset(1).unwrap()),
            vec![handler_a]
        );
        assert_eq!(
            graph.exceptional_successors(graph.block_at_offset(3).unwrap()),
            vec![handler_b]
        );
        assert!(
            graph
                .exceptional_successors(graph.block_at_offset(4).unwrap())
                .is_empty()
        );
        assert_eq!(graph.handler_blocks(), vec![handler_a, handler_b]);
    }

    #[test]
    fn subroutine_methods_are_unsupported() {
        // 0: jsr +3 -> 3; 3: nop; 4: ret 0
        let code = [0xA8, 0x00, 0x03, 0x00, 0xA9, 0x00];
        let (_class, outcome) = analyze(&code, &[], &default_limits());
        assert_eq!(outcome.status, AnalysisStatus::Unsupported);
        assert!(outcome.result.is_none());
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-LIFT-002");
        assert_eq!(outcome.diagnostics[0].severity, DiagnosticSeverity::Warning);
    }

    #[test]
    fn out_of_range_target_fails_with_diagnostic() {
        // 0: goto +100 (outside code); 3: return
        let code = [0xA7, 0x00, 0x64, 0xB1];
        let (_class, outcome) = analyze(&code, &[], &default_limits());
        assert_eq!(outcome.status, AnalysisStatus::Failed);
        assert!(outcome.result.is_none());
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-CFG-001");
        assert_eq!(outcome.diagnostics[0].code_offset, Some(0));
    }

    #[test]
    fn handler_offset_off_boundary_fails() {
        // instructions at 0 (iconst_1), 1 (goto +3 -> 4), 4 (return).
        // guard (0,1) handler 2 is not an instruction boundary.
        let code = [0x04, 0xA7, 0x00, 0x03, 0xB1];
        let handlers = [(0u16, 1u16, 2u16, 0u16)];
        let (_class, outcome) = analyze(&code, &handlers, &default_limits());
        assert_eq!(outcome.status, AnalysisStatus::Failed);
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-CFG-003");
    }

    #[test]
    fn block_budget_exhaustion_yields_partial() {
        let code = [0x00u8; 8];
        let limits = AnalysisLimits {
            max_blocks_per_method: 0,
            ..AnalysisLimits::default()
        };
        let (_class, outcome) = analyze(&code, &[], &limits);
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        assert!(outcome.result.is_none());
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-RES-001");
    }

    #[test]
    fn edge_budget_exhaustion_yields_partial() {
        // diamond needs at least 4 normal edges; cap to 2.
        let code = [0x04, 0x99, 0x00, 0x04, 0xAC, 0x00, 0x04, 0xAC];
        let limits = AnalysisLimits {
            max_edges_per_method: 2,
            ..AnalysisLimits::default()
        };
        let (_class, outcome) = analyze(&code, &[], &limits);
        assert_eq!(outcome.status, AnalysisStatus::Partial);
        assert_eq!(outcome.diagnostics[0].code, "CV-ANL-RES-001");
    }

    #[test]
    fn dead_code_after_return_stays_unreachable() {
        // 0: return; 1: goto +0 -> 1 (self loop, unreachable)
        let code = [0xB1, 0xA7, 0x00, 0x00, 0xB1];
        let (_class, outcome) = analyze(&code, &[], &default_limits());
        let graph = outcome.result.expect("cfg");
        // leaders {0, 1 (next of return), ...}: 4 is goto target
        let dead = graph.block_at_offset(1).expect("dead block exists");
        assert!(!graph.is_reachable(dead));
        assert!(graph.is_reachable(graph.entry()));
    }
}
