//! Semantic validation pipeline and facade (JRX-M2-009).
//!
//! V0–V9: metadata → instructions → initial frame → semantic evaluation
//! → frame transitions → type compatibility → constructor/invocation →
//! exception state → StackMapTable → aggregation. Frame propagation is a
//! private minimal worklist over instruction offsets (frozen M2 decision
//! 5): successors come from control contracts and exception edges, join
//! points use the single-pair merge. No public CFG is built; fixed-point
//! frameworks belong to M3. Modes only change check scope and diagnostic
//! handling — resource safety is identical in all modes.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Serialize;

use crate::classfile::attribute::stackmap::StackMapTableAttribute;
use crate::classfile::attribute::{AttributeKind, KnownAttribute};
use crate::classfile::diagnostics::ClassDiagnostic;
use crate::classfile::structure::{ClassFile, MethodInfo};

use super::error::SemanticError;
use super::evaluator::{Evaluator, TransitionResult};
use super::frame::context::MethodContext;
use super::frame::merge::{FrameMergeResult, merge_frames};
use super::frame::state::{FrameState, initialize_frame};
use super::input::{adapt_method, method_label};
use super::instruction::registry::semantic_definition;
use super::limits::SemanticLimits;
use super::stackmap::{
    FrameCompatibility, StackMapPolicy, compare_frame, missing_frame_offsets, policy_for_version,
    rebuild_frames,
};
use super::types::ClassHierarchy;
use super::types::hierarchy::BuiltinHierarchy;

/// Validation mode (JRX-M2-009 §4). Modes never disable resource safety.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum SemanticValidationMode {
    /// All supported checks; unknown conditions stay Incomplete.
    Strict,
    /// Complete supported checks; incomplete items are recorded.
    #[default]
    Standard,
    /// Keeps partial frame state past unsupported semantics; structural
    /// errors and resource limits are never ignored.
    BestEffort,
}

/// Outcome status of one check, method or class (JRX-M2-009 §17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ValidationStatus {
    /// All executed checks passed.
    Passed,
    /// A specification violation was proven.
    Failed,
    /// Checks ran but metadata/budget left gaps; never a full pass.
    Incomplete,
    /// The tool does not support the required semantics.
    Unsupported,
    /// Preconditions not met; the check did not run.
    Skipped,
}

impl ValidationStatus {
    /// Aggregation priority: Failed > Unsupported > Incomplete > Passed
    /// > Skipped. An empty collection never becomes Passed.
    fn rank(self) -> u8 {
        match self {
            Self::Failed => 4,
            Self::Unsupported => 3,
            Self::Incomplete => 2,
            Self::Passed => 1,
            Self::Skipped => 0,
        }
    }

    /// Aggregates statuses by priority (JRX-M2-009 §17.2).
    pub fn aggregate(statuses: impl IntoIterator<Item = Self>) -> Self {
        let mut worst = Self::Skipped;
        for status in statuses {
            if status.rank() > worst.rank() {
                worst = status;
            }
        }
        worst
    }
}

/// One named pipeline check with its diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckResult {
    /// Pipeline stage name (V0–V8).
    pub name: String,
    /// Stage outcome.
    pub status: ValidationStatus,
    /// Diagnostics produced by this stage.
    pub diagnostics: Vec<ClassDiagnostic>,
}

/// Counters for reports and performance baselines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ValidationStatistics {
    /// Instructions successfully evaluated.
    pub instructions_evaluated: u32,
    /// Distinct offsets holding a propagated frame.
    pub frames_propagated: u32,
    /// Declared stack map frames compared with derived state.
    pub stack_map_frames_compared: u32,
    /// Worklist steps executed.
    pub propagation_steps: u32,
}

/// Per-method semantic validation report (JRX-M2-009 §16).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SemanticValidationReport {
    /// Owning class internal name.
    pub class_name: String,
    /// Method label `name:descriptor`.
    pub method_name: String,
    /// Aggregated method status.
    pub status: ValidationStatus,
    /// Pipeline checks in execution order.
    pub checks: Vec<CheckResult>,
    /// All diagnostics (flattened from checks).
    pub diagnostics: Vec<ClassDiagnostic>,
    /// Execution counters.
    pub statistics: ValidationStatistics,
}

/// Class-level aggregation of method reports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClassSemanticReport {
    /// Class internal name.
    pub class_name: String,
    /// Aggregated class status.
    pub status: ValidationStatus,
    /// Per-method reports in declaration order.
    pub methods: Vec<SemanticValidationReport>,
    /// Class-level diagnostics (e.g. method budget).
    pub diagnostics: Vec<ClassDiagnostic>,
}

/// Options for one validation run (frozen M2 decision 7).
#[derive(Clone)]
pub struct SemanticOptions<'a> {
    /// Check scope / diagnostic handling mode.
    pub mode: SemanticValidationMode,
    /// Resource budgets (identical enforcement in every mode).
    pub limits: SemanticLimits,
    /// External hierarchy; `None` uses the builtin core index overlaid
    /// with the class under analysis.
    pub hierarchy: Option<&'a dyn ClassHierarchy>,
}

impl Default for SemanticOptions<'_> {
    fn default() -> Self {
        Self {
            mode: SemanticValidationMode::Standard,
            limits: SemanticLimits::default(),
            hierarchy: None,
        }
    }
}

/// Facade over the semantic subsystem (JRX-M2-001 §12).
pub struct SemanticValidator;

impl SemanticValidator {
    /// Validates every method of a parsed class and aggregates results.
    pub fn validate_class(
        class_file: &ClassFile,
        options: &SemanticOptions<'_>,
    ) -> ClassSemanticReport {
        let class_name = class_file.class_name().unwrap_or("<unknown>").to_string();
        let builtin;
        let hierarchy: &dyn ClassHierarchy = match options.hierarchy {
            Some(external) => external,
            None => {
                builtin = BuiltinHierarchy::with_class_file(class_file);
                &builtin
            }
        };
        let mut methods = Vec::new();
        let mut diagnostics = Vec::new();
        let budget = usize::try_from(options.limits.max_methods_per_class).unwrap_or(usize::MAX);
        for (index, method) in class_file.methods.iter().enumerate() {
            if index >= budget {
                diagnostics.push(
                    SemanticError::ResourceLimitExceeded {
                        resource: "methods per class".to_string(),
                    }
                    .to_diagnostic()
                    .with_context(method_label(class_file, method)),
                );
                break;
            }
            methods.push(validate_method_with(class_file, method, options, hierarchy));
        }
        let status = ValidationStatus::aggregate(methods.iter().map(|report| report.status));
        ClassSemanticReport {
            class_name,
            status,
            methods,
            diagnostics,
        }
    }

    /// Validates one method (public entry for targeted analysis).
    pub fn validate_method(
        class_file: &ClassFile,
        method: &MethodInfo,
        options: &SemanticOptions<'_>,
    ) -> SemanticValidationReport {
        let builtin;
        let hierarchy: &dyn ClassHierarchy = match options.hierarchy {
            Some(external) => external,
            None => {
                builtin = BuiltinHierarchy::with_class_file(class_file);
                &builtin
            }
        };
        validate_method_with(class_file, method, options, hierarchy)
    }
}

fn check(name: &str, status: ValidationStatus, diagnostics: Vec<ClassDiagnostic>) -> CheckResult {
    CheckResult {
        name: name.to_string(),
        status,
        diagnostics,
    }
}

fn located(error: &SemanticError, offset: u32, label: &str) -> ClassDiagnostic {
    error
        .to_diagnostic()
        .with_code_offset(offset)
        .with_context(label)
}

fn validate_method_with(
    class_file: &ClassFile,
    method: &MethodInfo,
    options: &SemanticOptions<'_>,
    hierarchy: &dyn ClassHierarchy,
) -> SemanticValidationReport {
    let class_name = class_file.class_name().unwrap_or("<unknown>").to_string();
    let label = method_label(class_file, method);
    let mut checks = Vec::new();
    let mut statistics = ValidationStatistics::default();

    // V0: input adaptation.
    let input = match adapt_method(class_file, method) {
        Ok(input) => input,
        Err(rejection) => {
            let diagnostic = ClassDiagnostic::new(
                crate::classfile::diagnostics::DiagnosticSeverity::Info,
                super::diagnostics::codes::SEM_ENG_001,
                format!("semantic analysis skipped: {}", rejection.reason()),
            )
            .with_context(label.clone());
            checks.push(check(
                "metadata",
                ValidationStatus::Skipped,
                vec![diagnostic],
            ));
            return finish(class_name, label, checks, statistics);
        }
    };
    let context = match MethodContext::build(&input) {
        Ok(context) => context,
        Err(error) => {
            checks.push(check(
                "metadata",
                ValidationStatus::Skipped,
                vec![error.to_diagnostic().with_context(label.clone())],
            ));
            return finish(class_name, label, checks, statistics);
        }
    };
    checks.push(check("metadata", ValidationStatus::Passed, Vec::new()));
    let decoded = input
        .code
        .bytecode
        .as_ref()
        .expect("adapter verified decoding");
    let pool = &class_file.constant_pool;
    let exception_table = &input.code.exception_table;

    // V1: instruction definitions, version gates, branch target bounds.
    let mut instruction_diags = Vec::new();
    let mut instruction_status = ValidationStatus::Passed;
    let mut note = |status: ValidationStatus, diagnostic: ClassDiagnostic| {
        if status.rank() > instruction_status.rank() {
            instruction_status = status;
        }
        instruction_diags.push(diagnostic);
    };
    if decoded.instructions.len()
        > usize::try_from(options.limits.max_instructions_per_method).unwrap_or(usize::MAX)
    {
        note(
            ValidationStatus::Incomplete,
            SemanticError::ResourceLimitExceeded {
                resource: "instructions per method".to_string(),
            }
            .to_diagnostic()
            .with_context(label.clone()),
        );
    }
    for instruction in &decoded.instructions {
        let Some(definition) = semantic_definition(instruction.opcode) else {
            note(
                ValidationStatus::Failed,
                located(
                    &SemanticError::UndefinedOpcode {
                        opcode: instruction.opcode,
                    },
                    instruction.offset,
                    &label,
                ),
            );
            continue;
        };
        let major = context.class_context.version.major;
        if major < definition.version.minimum_major
            || definition
                .version
                .maximum_major
                .is_some_and(|max| major > max)
        {
            note(
                ValidationStatus::Failed,
                located(
                    &SemanticError::VersionConstraint {
                        detail: format!("{} not applicable at major {major}", definition.mnemonic),
                    },
                    instruction.offset,
                    &label,
                ),
            );
        }
        if definition.legacy_unsupported {
            note(
                ValidationStatus::Unsupported,
                located(
                    &SemanticError::Unsupported {
                        feature: format!("legacy subroutine ({})", definition.mnemonic),
                    },
                    instruction.offset,
                    &label,
                ),
            );
        }
        for target in instruction.operands.branch_targets(instruction.offset) {
            if target < 0
                || target >= i64::from(context.code.code_length)
                || !decoded
                    .boundaries
                    .is_boundary(u32::try_from(target).unwrap_or(u32::MAX))
            {
                note(
                    ValidationStatus::Failed,
                    located(
                        &SemanticError::InvalidOperand {
                            detail: format!(
                                "branch target {target} outside instruction boundaries"
                            ),
                        },
                        instruction.offset,
                        &label,
                    ),
                );
            }
        }
    }
    checks.push(check("instructions", instruction_status, instruction_diags));

    // V2: initial frame. A failure here skips the frame-level stages.
    let initial = match initialize_frame(&context) {
        Ok(frame) => frame,
        Err(error) => {
            checks.push(check(
                "initial_frame",
                ValidationStatus::Failed,
                vec![error.to_diagnostic().with_context(label.clone())],
            ));
            for name in ["evaluation", "transitions", "exception_state", "stackmap"] {
                checks.push(check(name, ValidationStatus::Skipped, Vec::new()));
            }
            return finish(class_name, label, checks, statistics);
        }
    };
    checks.push(check("initial_frame", ValidationStatus::Passed, Vec::new()));

    // V3–V7: worklist propagation (evaluation, transitions, type
    // compatibility, constructor/invocation and exception state share
    // the evaluator; their findings land in the evaluation check).
    let propagation = propagate(
        &context,
        hierarchy,
        pool,
        exception_table,
        decoded,
        initial,
        &options.limits,
        options.mode,
        &label,
    );
    statistics.instructions_evaluated = propagation.evaluated;
    statistics.frames_propagated = u32::try_from(propagation.frames.len()).unwrap_or(u32::MAX);
    statistics.propagation_steps = propagation.steps;
    checks.push(check(
        "evaluation",
        propagation.status,
        propagation.diagnostics,
    ));
    checks.push(check(
        "transitions",
        propagation.transition_status,
        propagation.transition_diagnostics,
    ));
    checks.push(check(
        "exception_state",
        if propagation.exception_failed {
            ValidationStatus::Failed
        } else {
            ValidationStatus::Passed
        },
        Vec::new(),
    ));

    // V8: StackMapTable reconstruction and comparison. The table is a
    // nested attribute of Code (JVMS 4.7.3).
    let table = input.code.attributes.iter().find_map(|attribute| {
        if let AttributeKind::Known(KnownAttribute::StackMapTable(table)) = &attribute.kind {
            Some(table)
        } else {
            None
        }
    });
    let stackmap_check = check_stackmap(
        &context,
        pool,
        decoded,
        exception_table,
        table,
        &propagation.frames,
        &options.limits,
        options.mode,
        hierarchy,
        &label,
        &mut statistics,
    );
    checks.push(stackmap_check);

    // V9: aggregation happens in finish().
    finish(class_name, label, checks, statistics)
}

fn finish(
    class_name: String,
    method_name: String,
    checks: Vec<CheckResult>,
    statistics: ValidationStatistics,
) -> SemanticValidationReport {
    let status = ValidationStatus::aggregate(checks.iter().map(|check| check.status));
    let diagnostics = checks
        .iter()
        .flat_map(|check| check.diagnostics.iter().cloned())
        .collect();
    SemanticValidationReport {
        class_name,
        method_name,
        status,
        checks,
        diagnostics,
        statistics,
    }
}

/// Private minimal worklist propagation (frozen M2 decision 5).
struct Propagation {
    frames: BTreeMap<u32, FrameState>,
    status: ValidationStatus,
    diagnostics: Vec<ClassDiagnostic>,
    transition_status: ValidationStatus,
    transition_diagnostics: Vec<ClassDiagnostic>,
    exception_failed: bool,
    steps: u32,
    evaluated: u32,
}

#[allow(clippy::too_many_arguments)] // pipeline inputs are all borrowed facts
fn propagate(
    context: &MethodContext,
    hierarchy: &dyn ClassHierarchy,
    pool: &crate::classfile::constant_pool::ConstantPool,
    exception_table: &[crate::classfile::code::ExceptionHandler],
    decoded: &crate::classfile::bytecode::instruction::DecodedCode,
    initial: FrameState,
    limits: &SemanticLimits,
    mode: SemanticValidationMode,
    label: &str,
) -> Propagation {
    let evaluator = Evaluator::new(context, hierarchy, pool, exception_table);
    let mut frames: BTreeMap<u32, FrameState> = BTreeMap::new();
    let mut worklist: VecDeque<u32> = VecDeque::new();
    let entry = decoded.instructions.first().map(|i| i.offset).unwrap_or(0);
    frames.insert(entry, initial);
    worklist.push_back(entry);
    let mut outcome = Propagation {
        frames,
        status: ValidationStatus::Passed,
        diagnostics: Vec::new(),
        transition_status: ValidationStatus::Passed,
        transition_diagnostics: Vec::new(),
        exception_failed: false,
        steps: 0,
        evaluated: 0,
    };
    // Each instruction may be revisited up to max_propagation_iterations
    // times; beyond that the method is Incomplete, never Failed.
    let step_budget = u64::from(limits.max_propagation_iterations)
        * u64::try_from(decoded.instructions.len().max(1)).unwrap_or(u64::MAX);
    let max_frames = usize::try_from(limits.max_frames_per_method).unwrap_or(usize::MAX);
    let max_worklist = usize::try_from(limits.max_merge_worklist).unwrap_or(usize::MAX);
    while let Some(offset) = worklist.pop_front() {
        if u64::from(outcome.steps) >= step_budget {
            outcome.status = ValidationStatus::Incomplete;
            outcome.diagnostics.push(
                SemanticError::ResourceLimitExceeded {
                    resource: "propagation iterations".to_string(),
                }
                .to_diagnostic()
                .with_context(label),
            );
            break;
        }
        outcome.steps += 1;
        let Some(index) = decoded.boundaries.instruction_index_at(offset) else {
            continue;
        };
        let instruction = &decoded.instructions[index];
        let frame = outcome.frames[&offset].clone();
        let mut successors: Vec<(u32, FrameState)> = Vec::new();
        match evaluator.evaluate(instruction, &frame) {
            Ok(TransitionResult {
                fall_through,
                branch_successors,
                exceptional,
            }) => {
                outcome.evaluated += 1;
                if let Some(next) = fall_through {
                    let next_offset = offset + instruction.length;
                    if next_offset >= context.code.code_length {
                        outcome.status = ValidationStatus::Failed;
                        outcome.diagnostics.push(located(
                            &SemanticError::InvalidFrame {
                                detail: "control falls through the end of code".to_string(),
                            },
                            offset,
                            label,
                        ));
                    } else {
                        successors.push((next_offset, next));
                    }
                }
                for successor in branch_successors {
                    successors.push((successor.target, successor.frame));
                }
                for edge in exceptional {
                    successors.push((edge.handler_offset, edge.frame));
                }
            }
            Err(error) => {
                let status = if matches!(error, SemanticError::Unsupported { .. }) {
                    ValidationStatus::Unsupported
                } else if error.is_uncertainty() {
                    ValidationStatus::Incomplete
                } else {
                    ValidationStatus::Failed
                };
                if status.rank() > outcome.status.rank() {
                    outcome.status = status;
                }
                outcome.diagnostics.push(located(&error, offset, label));
                if mode == SemanticValidationMode::BestEffort && error.is_uncertainty() {
                    // Keep partial state: fall through with the input frame.
                    let next_offset = offset + instruction.length;
                    if next_offset < context.code.code_length {
                        successors.push((next_offset, frame));
                    }
                }
            }
        }
        for (target, incoming) in successors {
            if !decoded.boundaries.is_boundary(target) {
                outcome.transition_status = ValidationStatus::Failed;
                outcome.transition_diagnostics.push(located(
                    &SemanticError::InvalidFrame {
                        detail: format!("successor offset {target} is not an instruction boundary"),
                    },
                    offset,
                    label,
                ));
                continue;
            }
            match outcome.frames.get(&target) {
                None => {
                    if outcome.frames.len() >= max_frames {
                        outcome.status = ValidationStatus::Incomplete;
                        outcome.diagnostics.push(
                            SemanticError::ResourceLimitExceeded {
                                resource: "frames per method".to_string(),
                            }
                            .to_diagnostic()
                            .with_context(label),
                        );
                        break;
                    }
                    outcome.frames.insert(target, incoming);
                    worklist.push_back(target);
                }
                Some(existing) => match merge_frames(existing, &incoming, hierarchy) {
                    FrameMergeResult::Merged(merged) => {
                        if merged != *existing {
                            outcome.frames.insert(target, merged);
                            worklist.push_back(target);
                        }
                    }
                    FrameMergeResult::Incompatible => {
                        outcome.transition_status = ValidationStatus::Failed;
                        outcome.transition_diagnostics.push(located(
                            &SemanticError::InvalidFrame {
                                detail: format!("incompatible frames merged at offset {target}"),
                            },
                            target,
                            label,
                        ));
                    }
                    FrameMergeResult::Unknown => {
                        if outcome.transition_status.rank() < ValidationStatus::Incomplete.rank() {
                            outcome.transition_status = ValidationStatus::Incomplete;
                        }
                        outcome.transition_diagnostics.push(located(
                            &SemanticError::MetadataMissing {
                                detail: format!("frame merge at offset {target} is unknown"),
                            },
                            target,
                            label,
                        ));
                    }
                },
            }
            if worklist.len() > max_worklist {
                outcome.status = ValidationStatus::Incomplete;
                outcome.diagnostics.push(
                    SemanticError::ResourceLimitExceeded {
                        resource: "merge worklist".to_string(),
                    }
                    .to_diagnostic()
                    .with_context(label),
                );
                break;
            }
        }
    }
    outcome
}

/// V8: StackMapTable policy, reconstruction and comparison.
#[allow(clippy::too_many_arguments)] // pipeline inputs are all borrowed facts
fn check_stackmap(
    context: &MethodContext,
    pool: &crate::classfile::constant_pool::ConstantPool,
    decoded: &crate::classfile::bytecode::instruction::DecodedCode,
    exception_table: &[crate::classfile::code::ExceptionHandler],
    table: Option<&StackMapTableAttribute>,
    frames: &BTreeMap<u32, FrameState>,
    limits: &SemanticLimits,
    mode: SemanticValidationMode,
    hierarchy: &dyn ClassHierarchy,
    label: &str,
    statistics: &mut ValidationStatistics,
) -> CheckResult {
    let policy = policy_for_version(context.class_context.version.major);
    let empty = StackMapTableAttribute { frames: Vec::new() };
    let table =
        match (policy, table) {
            (StackMapPolicy::Legacy, _) => {
                return check(
                    "stackmap",
                    ValidationStatus::Unsupported,
                    vec![ClassDiagnostic::new(
                    crate::classfile::diagnostics::DiagnosticSeverity::Info,
                    super::diagnostics::codes::SEM_UNS_001,
                    "frame verification unsupported for major <= 49 (legacy type inference)",
                )
                .with_context(label)],
                );
            }
            (StackMapPolicy::Optional, None) => {
                return check(
                    "stackmap",
                    ValidationStatus::Incomplete,
                    vec![ClassDiagnostic::new(
                    crate::classfile::diagnostics::DiagnosticSeverity::Info,
                    super::diagnostics::codes::SEM_UNS_001,
                    "major 50 without StackMapTable: legacy inference unsupported, derivation only",
                )
                .with_context(label)],
                );
            }
            (_, Some(table)) => table,
            (StackMapPolicy::Required, None) => &empty,
        };
    let resolved = match rebuild_frames(table, context, pool, decoded, limits) {
        Ok(resolved) => resolved,
        Err(error) => {
            return check(
                "stackmap",
                if error.is_uncertainty() {
                    ValidationStatus::Incomplete
                } else {
                    ValidationStatus::Failed
                },
                vec![error.to_diagnostic().with_context(label)],
            );
        }
    };
    let mut diagnostics = Vec::new();
    let mut status = ValidationStatus::Passed;
    let mut raise = |next: ValidationStatus, diagnostic: ClassDiagnostic| {
        if next.rank() > status.rank() {
            status = next;
        }
        diagnostics.push(diagnostic);
    };
    if policy == StackMapPolicy::Required {
        let mut required: BTreeSet<u32> = BTreeSet::new();
        for instruction in &decoded.instructions {
            for target in instruction.operands.branch_targets(instruction.offset) {
                if let Ok(target) = u32::try_from(target) {
                    required.insert(target);
                }
            }
        }
        for handler in exception_table {
            required.insert(u32::from(handler.handler_pc));
        }
        let required: Vec<u32> = required.into_iter().collect();
        for offset in missing_frame_offsets(policy, &resolved, &required) {
            raise(
                ValidationStatus::Failed,
                located(
                    &SemanticError::StackMapMissing {
                        detail: format!("no declared frame at required offset {offset}"),
                    },
                    offset,
                    label,
                ),
            );
        }
    }
    for frame in &resolved {
        let Some(derived) = frames.get(&frame.offset) else {
            // Declared frame at an offset propagation never reached.
            if mode == SemanticValidationMode::Strict {
                raise(
                    ValidationStatus::Incomplete,
                    located(
                        &SemanticError::MetadataMissing {
                            detail: format!("no derived state at declared offset {}", frame.offset),
                        },
                        frame.offset,
                        label,
                    ),
                );
            }
            continue;
        };
        statistics.stack_map_frames_compared += 1;
        match compare_frame(frame, derived, hierarchy) {
            FrameCompatibility::Compatible => {}
            FrameCompatibility::Incompatible => raise(
                ValidationStatus::Failed,
                located(
                    &SemanticError::StackMapMismatch {
                        detail: format!("declared frame at {} rejects derived state", frame.offset),
                    },
                    frame.offset,
                    label,
                ),
            ),
            FrameCompatibility::Unknown => raise(
                ValidationStatus::Incomplete,
                located(
                    &SemanticError::MetadataMissing {
                        detail: format!("frame comparison at {} is unknown", frame.offset),
                    },
                    frame.offset,
                    label,
                ),
            ),
        }
    }
    check("stackmap", status, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use ValidationStatus::{Failed, Incomplete, Passed, Skipped, Unsupported};

    #[allow(clippy::too_many_arguments)] // flat test fixture builder
    fn class_with(
        major: u16,
        flags: u16,
        name: &str,
        descriptor: &str,
        max_stack: u16,
        max_locals: u16,
        code: &[u8],
        stackmap: Option<Vec<u8>>,
    ) -> ClassFile {
        let mut builder = ClassBuilder::minimal();
        builder.major = major;
        let attributes = match stackmap {
            Some(payload) => {
                let name_index = builder.utf8("StackMapTable");
                vec![(name_index, payload)]
            }
            None => Vec::new(),
        };
        builder.method(
            flags,
            name,
            descriptor,
            vec![(
                "Code".to_string(),
                code_payload(max_stack, max_locals, code, &[], &attributes),
            )],
        );
        ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file
    }

    fn report(class: &ClassFile, mode: SemanticValidationMode) -> SemanticValidationReport {
        SemanticValidator::validate_method(
            class,
            &class.methods[0],
            &SemanticOptions {
                mode,
                ..SemanticOptions::default()
            },
        )
    }

    #[test]
    fn status_aggregation_follows_priority() {
        assert_eq!(ValidationStatus::aggregate([]), Skipped);
        assert_eq!(ValidationStatus::aggregate([Skipped, Skipped]), Skipped);
        assert_eq!(ValidationStatus::aggregate([Passed, Skipped]), Passed);
        assert_eq!(
            ValidationStatus::aggregate([Passed, Incomplete]),
            Incomplete
        );
        assert_eq!(
            ValidationStatus::aggregate([Incomplete, Unsupported]),
            Unsupported
        );
        assert_eq!(
            ValidationStatus::aggregate([Unsupported, Failed, Passed]),
            Failed
        );
        // Order independence.
        assert_eq!(
            ValidationStatus::aggregate([Failed, Incomplete]),
            ValidationStatus::aggregate([Incomplete, Failed])
        );
    }

    #[test]
    fn valid_method_passes_in_all_modes() {
        // iconst_1; ireturn  (()I)
        let class = class_with(52, 0x0009, "m", "()I", 1, 0, &[0x04, 0xAC], None);
        for mode in [
            SemanticValidationMode::Strict,
            SemanticValidationMode::Standard,
            SemanticValidationMode::BestEffort,
        ] {
            let result = report(&class, mode);
            assert_eq!(result.status, Passed, "{mode:?}");
            assert!(result.diagnostics.is_empty(), "{mode:?}");
            assert_eq!(result.statistics.instructions_evaluated, 2);
        }
    }

    #[test]
    fn stack_underflow_fails_with_located_diagnostic() {
        // iadd on an empty stack.
        let class = class_with(52, 0x0009, "m", "()I", 2, 0, &[0x60, 0xAC], None);
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Failed);
        let diagnostic = &result.diagnostics[0];
        assert_eq!(diagnostic.code, "CV-SEM-STACK-001");
        assert_eq!(diagnostic.code_offset, Some(0));
        assert!(diagnostic.is_error());
    }

    #[test]
    fn wrong_return_type_fails() {
        // fconst_1; ireturn  (()I)
        let class = class_with(52, 0x0009, "m", "()I", 1, 0, &[0x0C, 0xAC], None);
        assert_eq!(
            report(&class, SemanticValidationMode::Standard).status,
            Failed
        );
    }

    #[test]
    fn unknown_metadata_is_incomplete_not_failed() {
        // invokevirtual com/example/Mystery.run()V with a String receiver:
        // the relation is Unknown, never a proven violation.
        let mut builder = ClassBuilder::minimal();
        let mystery = builder.class("com/example/Mystery");
        let nat = builder.name_and_type("run", "()V");
        let methodref = builder.methodref(mystery, nat);
        // Push a String via ldc then invokevirtual.
        let utf8 = builder.utf8("text");
        let string_const = builder.push(crate::classfile::testutil::CpEntry::String(utf8));
        let code = [
            0x12,
            string_const as u8,
            0xB6,
            (methodref >> 8) as u8,
            methodref as u8,
            0xB1,
        ];
        builder.method(
            0x0009,
            "m",
            "()V",
            vec![("Code".to_string(), code_payload(2, 0, &code, &[], &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Incomplete);
        assert!(result.diagnostics.iter().all(|d| !d.is_error()));
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-SEM-META-001")
        );
    }

    #[test]
    fn legacy_subroutine_is_unsupported() {
        // major 50, jsr +3 (to offset 4), return at 1, ret-less body.
        let class = class_with(
            50,
            0x0009,
            "m",
            "()V",
            1,
            1,
            &[0xA8, 0x00, 0x03, 0xB1, 0xB1],
            None,
        );
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Unsupported);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-SEM-UNS-001")
        );
    }

    #[test]
    fn major_51_branch_target_requires_frame() {
        // iconst_0; ifeq +3 -> offset 4; return. No StackMapTable.
        let class = class_with(
            51,
            0x0009,
            "m",
            "()V",
            1,
            0,
            &[0x03, 0x99, 0x00, 0x03, 0xB1],
            None,
        );
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Failed);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-SEM-STACKMAP-005")
        );
    }

    #[test]
    fn declared_frame_mismatch_fails() {
        // Same branch as above, but a full_frame at offset 4 declares a
        // Float on the stack while the derived stack is empty.
        // full_frame: tag 255, delta 4, 0 locals, 1 stack (Float tag 2).
        let table = vec![0, 1, 255, 0, 4, 0, 0, 0, 1, 2];
        let class = class_with(
            52,
            0x0009,
            "m",
            "()V",
            1,
            0,
            &[0x03, 0x99, 0x00, 0x03, 0xB1],
            Some(table),
        );
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Failed);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|d| d.code == "CV-SEM-STACKMAP-004")
        );
    }

    #[test]
    fn matching_declared_frame_passes() {
        // full_frame at offset 4: empty locals, empty stack.
        let table = vec![0, 1, 255, 0, 4, 0, 0, 0, 0];
        let class = class_with(
            52,
            0x0009,
            "m",
            "()V",
            1,
            0,
            &[0x03, 0x99, 0x00, 0x03, 0xB1],
            Some(table),
        );
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Passed);
        assert_eq!(result.statistics.stack_map_frames_compared, 1);
    }

    #[test]
    fn major_50_without_table_is_incomplete() {
        let class = class_with(50, 0x0009, "m", "()V", 1, 0, &[0xB1], None);
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Incomplete);
    }

    #[test]
    fn major_49_frame_checks_unsupported() {
        let class = class_with(49, 0x0009, "m", "()V", 1, 0, &[0xB1], None);
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Unsupported);
    }

    #[test]
    fn abstract_method_is_skipped() {
        let mut builder = ClassBuilder::minimal();
        builder.method(0x0401, "m", "()V", Vec::new());
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Skipped);
    }

    #[test]
    fn resource_limits_apply_in_every_mode() {
        // Zero iteration budget: propagation must stop as Incomplete,
        // never Failed, in every mode (safety is mode-independent).
        let class = class_with(52, 0x0009, "m", "()V", 1, 0, &[0x03, 0xB1], None);
        for mode in [
            SemanticValidationMode::Strict,
            SemanticValidationMode::Standard,
            SemanticValidationMode::BestEffort,
        ] {
            let options = SemanticOptions {
                mode,
                limits: SemanticLimits {
                    max_propagation_iterations: 0,
                    ..SemanticLimits::default()
                },
                ..SemanticOptions::default()
            };
            let result = SemanticValidator::validate_method(&class, &class.methods[0], &options);
            assert_eq!(result.status, Incomplete, "{mode:?}");
        }
        // Frame budget: two reachable offsets with room for one frame.
        let options = SemanticOptions {
            limits: SemanticLimits {
                max_frames_per_method: 1,
                ..SemanticLimits::default()
            },
            ..SemanticOptions::default()
        };
        let result = SemanticValidator::validate_method(&class, &class.methods[0], &options);
        assert_eq!(result.status, Incomplete);
    }

    #[test]
    fn invalid_classes_fail_consistently_across_modes() {
        let class = class_with(52, 0x0009, "m", "()I", 2, 0, &[0x60, 0xAC], None);
        for mode in [
            SemanticValidationMode::Strict,
            SemanticValidationMode::Standard,
            SemanticValidationMode::BestEffort,
        ] {
            assert_eq!(report(&class, mode).status, Failed, "{mode:?}");
        }
    }

    #[test]
    fn class_report_aggregates_methods() {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            0x0009,
            "good",
            "()V",
            vec![("Code".to_string(), code_payload(0, 0, &[0xB1], &[], &[]))],
        );
        builder.method(
            0x0009,
            "bad",
            "()I",
            vec![(
                "Code".to_string(),
                code_payload(2, 0, &[0x60, 0xAC], &[], &[]),
            )],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let report = SemanticValidator::validate_class(&class, &SemanticOptions::default());
        assert_eq!(report.status, Failed);
        assert_eq!(report.methods.len(), 2);
        assert_eq!(report.methods[0].status, Passed);
        assert_eq!(report.methods[1].status, Failed);
        assert_eq!(report.class_name, "Test");
    }

    #[test]
    fn best_effort_keeps_partial_state_past_unsupported() {
        // major 50: jsr (unsupported) then return; BestEffort continues
        // past the jsr with partial state, Strict/Standard stop the path.
        let class = class_with(
            50,
            0x0009,
            "m",
            "()V",
            1,
            1,
            &[0xA8, 0x00, 0x03, 0xB1, 0xB1],
            None,
        );
        let best = report(&class, SemanticValidationMode::BestEffort);
        assert_eq!(best.status, Unsupported);
        assert!(best.statistics.instructions_evaluated >= 1);
    }

    #[test]
    fn join_point_merge_is_exercised() {
        // iconst_0; ifeq +4 -> 6; iconst_1; goto +3 -> 9; (6) iconst_2;
        // (9) ireturn. Both paths reach 9 with Integer on the stack.
        // offsets: 0 iconst_0, 1 ifeq(+4->5? compute) — layout below.
        // 0: iconst_0 (1B)
        // 1: ifeq +5 -> 6 (3B)
        // 4: iconst_1 (1B)
        // 5: goto +4 -> 9 (3B)
        // 8: iconst_2 (1B)  [target 6 lands here? adjust]
        // Use explicit targets: ifeq -> 8, goto -> 9.
        // 0: iconst_0; 1: ifeq +7 -> 8; 4: iconst_1; 5: goto +4 -> 9;
        // 8: iconst_2; 9: ireturn; 10: return (unreachable padding).
        let code = [
            0x04, 0x99, 0x00, 0x07, 0x04, 0xA7, 0x00, 0x04, 0x05, 0xAC, 0xB1,
        ];
        // Frames required at 8 and 9 (major 52): same_frame at 8 (delta 8),
        // same_locals_1_stack_item Integer at 9 (delta 0 -> tag 64+0=64, item 1).
        let table = vec![0, 2, 8, 64, 1];
        let class = class_with(52, 0x0009, "m", "()I", 1, 0, &code, Some(table));
        let result = report(&class, SemanticValidationMode::Standard);
        assert_eq!(result.status, Passed, "{:?}", result.diagnostics);
        assert!(result.statistics.frames_propagated >= 4);
    }
}
