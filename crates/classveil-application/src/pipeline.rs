//! Pipeline definition, planner and status aggregation (JRX-M5-WF-104 §4, §5,
//! §8, §10, §11, §15).
//!
//! This module is the *declarative* half of the decompilation pipeline: it
//! states which stages run, in what dependency order, under which failure and
//! execution policies, and how per-stage statuses roll up into class, task and
//! pipeline statuses. It performs no engine work — the M1–M4 compute lives in
//! the engine and is adapted by Infrastructure's `EnginePipeline`
//! (`PipelineExecutionPort`). Keeping the plan model here (Application) means
//! CLI, Desktop and the executor all share one frozen description of the
//! pipeline and one set of roll-up rules (§2.2, §10.4).
//!
//! Design invariants enforced by the planner (§8.4):
//! - every declared dependency must exist;
//! - the dependency graph must be acyclic;
//! - required stages may not be skipped;
//! - execution order never violates a dependency edge;
//! - stages are grouped into maximal parallel layers for the executor.

use serde::{Deserialize, Serialize};

use crate::common::{InputId, TaskId};

/// Stable stage identifier within a pipeline definition (§4.2).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StageId(pub String);

impl StageId {
    /// Borrows the identifier text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for StageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Application-level stage classification (§4.3).
///
/// These are *labels* for the engine capabilities a stage invokes; they never
/// redefine the engine's internal algorithms (§4.3 note).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StageKind {
    /// Resolves and validates the input source.
    InputResolution,
    /// M1 class parsing.
    ClassParsing,
    /// M2 JVM semantic analysis.
    JvmSemanticAnalysis,
    /// M3 IR lifting.
    IrLifting,
    /// M3 control-flow / dominance analysis.
    ControlFlowAnalysis,
    /// M3 data-flow analysis.
    DataFlowAnalysis,
    /// M3 type analysis.
    TypeAnalysis,
    /// M4 Java semantic recovery.
    JavaSemanticRecovery,
    /// M4 expression recovery.
    ExpressionRecovery,
    /// M4 statement recovery.
    StatementRecovery,
    /// M4 structured control-flow recovery.
    StructuredControlFlowRecovery,
    /// M4 exception recovery.
    ExceptionRecovery,
    /// M4 variable & scope recovery.
    VariableScopeRecovery,
    /// M4 AST construction.
    AstConstruction,
    /// M4 source generation.
    SourceGeneration,
    /// M4 quality assessment.
    QualityAssessment,
}

/// Execution scope a stage operates at (§4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExecutionScope {
    /// The whole input source.
    Input,
    /// A single class file.
    Class,
    /// A single method.
    Method,
    /// A produced artifact.
    Artifact,
}

/// One declared stage (§4.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageDefinition {
    /// Identifier.
    pub stage_id: StageId,
    /// Classification.
    pub stage_kind: StageKind,
    /// Stages that must complete first.
    pub dependencies: Vec<StageId>,
    /// Scope the stage executes at.
    pub execution_scope: ExecutionScope,
    /// Whether the stage may be skipped.
    pub required: bool,
}

/// Concurrency and intermediate-artifact policy (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineExecutionPolicy {
    /// Maximum concurrently processed classes.
    pub max_concurrent_classes: usize,
    /// Maximum concurrently processed methods within one class.
    pub max_concurrent_methods_per_class: usize,
    /// Abort the whole run on the first severe error.
    pub fail_fast: bool,
    /// Keep other methods when one fails.
    pub continue_on_method_failure: bool,
    /// Keep intermediate artifacts after completion.
    pub retain_intermediate_artifacts: bool,
}

impl Default for PipelineExecutionPolicy {
    fn default() -> Self {
        Self {
            max_concurrent_classes: 4,
            max_concurrent_methods_per_class: 4,
            // Fail Fast must not default to the whole JAR (§11.3).
            fail_fast: false,
            continue_on_method_failure: true,
            retain_intermediate_artifacts: false,
        }
    }
}

/// What to do when a single class fails (§11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassFailurePolicy {
    /// Isolate the failing class, keep the others.
    Isolate,
    /// Abort the whole task.
    Abort,
}

/// What to do when a single method fails (§11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MethodFailurePolicy {
    /// Mark the method failed, keep sibling methods.
    Isolate,
    /// Fail the whole class.
    FailClass,
}

/// What to do when a single stage fails (§11.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StageFailurePolicy {
    /// Continue independent stages; block stages that depend on the failure.
    Isolate,
    /// Abort the enclosing unit.
    Abort,
}

/// Failure handling across the three granularities (§11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineFailurePolicy {
    /// Class-level policy.
    pub class_failure_policy: ClassFailurePolicy,
    /// Method-level policy.
    pub method_failure_policy: MethodFailurePolicy,
    /// Stage-level policy.
    pub stage_failure_policy: StageFailurePolicy,
}

impl Default for PipelineFailurePolicy {
    fn default() -> Self {
        Self {
            class_failure_policy: ClassFailurePolicy::Isolate,
            method_failure_policy: MethodFailurePolicy::Isolate,
            stage_failure_policy: StageFailurePolicy::Isolate,
        }
    }
}

/// A pipeline description (§4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineDefinition {
    /// Pipeline identifier.
    pub pipeline_id: String,
    /// Pipeline version.
    pub version: String,
    /// Declared stages.
    pub stages: Vec<StageDefinition>,
    /// Execution policy.
    pub execution_policy: PipelineExecutionPolicy,
    /// Failure policy.
    pub failure_policy: PipelineFailurePolicy,
}

/// Stage execution status (§10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StageStatus {
    /// Not yet schedulable.
    Pending,
    /// Dependencies satisfied.
    Ready,
    /// Executing.
    Running,
    /// Finished cleanly.
    Completed,
    /// Finished with non-fatal diagnostics.
    CompletedWithWarnings,
    /// Only part of the stage output was produced.
    Partial,
    /// The stage's language construct is unsupported.
    Unsupported,
    /// The stage failed.
    Failed,
    /// The stage was cancelled.
    Cancelled,
    /// The stage hit a resource limit.
    ResourceLimited,
    /// The stage was skipped (a reason must be recorded, §10.4).
    Skipped,
}

impl StageStatus {
    /// Whether the status still allows dependents to run (§10.3).
    pub fn allows_dependents(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::CompletedWithWarnings | Self::Partial | Self::Unsupported
        )
    }

    /// Whether the status is a hard stop for the enclosing unit (§10.3).
    pub fn is_terminal_failure(self) -> bool {
        matches!(self, Self::Failed | Self::Cancelled | Self::ResourceLimited)
    }
}

/// Whole-pipeline status (§10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PipelineStatus {
    /// Not started.
    Pending,
    /// Executing.
    Running,
    /// Finished cleanly.
    Completed,
    /// Finished with warnings.
    CompletedWithWarnings,
    /// Finished with partial results.
    Partial,
    /// Failed.
    Failed,
    /// Cancelled (never a failure, §10.4).
    Cancelled,
    /// Stopped by a resource limit.
    ResourceLimited,
}

/// Per-class pipeline status (§15.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassPipelineStatus {
    /// All methods recovered completely.
    Completed,
    /// Completed with warnings.
    CompletedWithWarnings,
    /// Some methods partial/unsupported.
    Partial,
    /// The class could not be processed (e.g. M1 failure).
    Failed,
    /// Cancelled.
    Cancelled,
    /// Resource limited.
    ResourceLimited,
    /// Unsupported construct dominated the class.
    Unsupported,
}

/// Per-method pipeline result (§15.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodPipelineResult {
    /// Method identifier (engine-assigned).
    pub method_id: String,
    /// Method status.
    pub status: StageStatus,
    /// Whether a body was recovered.
    pub has_body: bool,
}

/// Per-class pipeline result (§15.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassPipelineResult {
    /// Class binary name.
    pub class_id: String,
    /// Package the class sits in, `None` for a default-package class (§5.6).
    ///
    /// Reported by the pipeline because the class's own binary name states it; the
    /// result store records it so every consumer — CLI `result show`, the desktop
    /// package tree, an Agent reading a result back — groups classes without having
    /// to re-derive the answer. `#[serde(default)]` keeps payloads written before the
    /// field existed readable.
    #[serde(default)]
    pub package_name: Option<String>,
    /// Rolled-up class status.
    pub status: ClassPipelineStatus,
    /// Method results.
    pub method_results: Vec<MethodPipelineResult>,
    /// Published artifact storage keys.
    pub artifacts: Vec<String>,
    /// Diagnostic count.
    pub diagnostic_count: usize,
}

/// Execution metrics (§17.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineExecutionMetrics {
    /// Classes processed.
    pub class_count: u64,
    /// Methods processed.
    pub method_count: u64,
    /// Stages that failed.
    pub stage_failure_count: u64,
    /// Partial recoveries observed.
    pub partial_recovery_count: u64,
    /// Unsupported units observed.
    pub unsupported_count: u64,
    /// Cancellations observed.
    pub cancellation_count: u64,
    /// Resource-limit stops observed.
    pub resource_limit_count: u64,
}

/// Aggregated pipeline result (§15.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineResult {
    /// Task the run belongs to.
    pub task_id: TaskId,
    /// Input the run consumed.
    pub input_id: InputId,
    /// Rolled-up status.
    pub status: PipelineStatus,
    /// Per-class results.
    pub class_results: Vec<ClassPipelineResult>,
    /// Metrics.
    pub metrics: PipelineExecutionMetrics,
}

// ---------------------------------------------------------------------------
// Planner (§8.2, §8.3)
// ---------------------------------------------------------------------------

/// A stage placed into an execution group (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedStage {
    /// Identifier.
    pub stage_id: StageId,
    /// Classification.
    pub stage_kind: StageKind,
    /// Scope.
    pub execution_scope: ExecutionScope,
    /// Required flag.
    pub required: bool,
    /// Zero-based topological depth (group index).
    pub depth: usize,
}

/// A set of stages with no inter-dependencies, runnable together (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionGroup {
    /// Group index (topological layer).
    pub index: usize,
    /// Stage ids in this layer, deterministically ordered.
    pub stage_ids: Vec<StageId>,
}

/// A validated, topologically ordered execution plan (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineExecutionPlan {
    /// Pipeline identifier.
    pub pipeline_id: String,
    /// Pipeline version.
    pub pipeline_version: String,
    /// Planned stages in topological order.
    pub stages: Vec<PlannedStage>,
    /// Maximal parallel layers.
    pub execution_groups: Vec<ExecutionGroup>,
}

/// Planner failures (§8.4).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// A declared dependency does not exist.
    #[error("stage `{stage}` depends on unknown stage `{dependency}`")]
    MissingDependency {
        /// Dependent stage.
        stage: String,
        /// Missing dependency.
        dependency: String,
    },
    /// Two stages share the same identifier.
    #[error("duplicate stage id `{0}`")]
    DuplicateStage(String),
    /// The dependency graph contains a cycle.
    #[error("stage dependency cycle detected")]
    Cycle,
    /// The definition declares no stages.
    #[error("pipeline definition has no stages")]
    Empty,
}

impl PlanError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingDependency { .. } => "CV-APP-PIPE-001",
            Self::DuplicateStage(_) => "CV-APP-PIPE-002",
            Self::Cycle => "CV-APP-PIPE-003",
            Self::Empty => "CV-APP-PIPE-004",
        }
    }
}

/// Validates a [`PipelineDefinition`] and produces a [`PipelineExecutionPlan`].
///
/// The planner is pure and deterministic: identical definitions always yield an
/// identically ordered plan (stages sorted by id within each layer).
#[derive(Debug, Default, Clone, Copy)]
pub struct PipelinePlanner;

impl PipelinePlanner {
    /// Plans a definition (§8.2 steps 1–6).
    pub fn plan(
        &self,
        definition: &PipelineDefinition,
    ) -> Result<PipelineExecutionPlan, PlanError> {
        if definition.stages.is_empty() {
            return Err(PlanError::Empty);
        }

        // 1–2. Validate identity uniqueness and dependency existence.
        let mut seen = std::collections::BTreeSet::new();
        for stage in &definition.stages {
            if !seen.insert(stage.stage_id.clone()) {
                return Err(PlanError::DuplicateStage(stage.stage_id.to_string()));
            }
        }
        for stage in &definition.stages {
            for dependency in &stage.dependencies {
                if !seen.contains(dependency) {
                    return Err(PlanError::MissingDependency {
                        stage: stage.stage_id.to_string(),
                        dependency: dependency.to_string(),
                    });
                }
            }
        }

        // 3–5. Kahn topological sort producing per-stage depth (layer index).
        //    A BTreeMap keeps iteration deterministic regardless of input order.
        let mut indegree: std::collections::BTreeMap<&StageId, usize> =
            definition.stages.iter().map(|s| (&s.stage_id, 0)).collect();
        for stage in &definition.stages {
            for _ in &stage.dependencies {
                if let Some(slot) = indegree.get_mut(&stage.stage_id) {
                    *slot += 1;
                }
            }
        }
        let by_id: std::collections::BTreeMap<&StageId, &StageDefinition> =
            definition.stages.iter().map(|s| (&s.stage_id, s)).collect();

        let mut depth: std::collections::BTreeMap<StageId, usize> = definition
            .stages
            .iter()
            .map(|s| (s.stage_id.clone(), 0))
            .collect();
        let mut ready: Vec<StageId> = indegree
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(id, _)| (*id).clone())
            .collect();
        ready.sort();

        let mut ordered: Vec<PlannedStage> = Vec::with_capacity(definition.stages.len());
        let mut processed = 0usize;
        while !ready.is_empty() {
            let mut next: Vec<StageId> = Vec::new();
            for id in ready {
                let stage = by_id[&id];
                let stage_depth = depth[&id];
                ordered.push(PlannedStage {
                    stage_id: id.clone(),
                    stage_kind: stage.stage_kind,
                    execution_scope: stage.execution_scope,
                    required: stage.required,
                    depth: stage_depth,
                });
                processed += 1;
                // Relax dependents: their depth is at least this stage's + 1.
                for dependent in &definition.stages {
                    if dependent.dependencies.contains(&id) {
                        let candidate = stage_depth + 1;
                        if let Some(slot) = depth.get_mut(&dependent.stage_id) {
                            *slot = (*slot).max(candidate);
                        }
                        if let Some(slot) = indegree.get_mut(&dependent.stage_id) {
                            *slot -= 1;
                            if *slot == 0 {
                                next.push(dependent.stage_id.clone());
                            }
                        }
                    }
                }
            }
            next.sort();
            next.dedup();
            ready = next;
        }

        // 3. Cycle check: every stage must have been emitted.
        if processed != definition.stages.len() {
            return Err(PlanError::Cycle);
        }

        // 6. Group into maximal parallel layers by depth.
        let mut groups: std::collections::BTreeMap<usize, Vec<StageId>> =
            std::collections::BTreeMap::new();
        for stage in &ordered {
            groups
                .entry(stage.depth)
                .or_default()
                .push(stage.stage_id.clone());
        }
        let execution_groups = groups
            .into_iter()
            .map(|(index, mut stage_ids)| {
                stage_ids.sort();
                ExecutionGroup { index, stage_ids }
            })
            .collect();

        Ok(PipelineExecutionPlan {
            pipeline_id: definition.pipeline_id.clone(),
            pipeline_version: definition.version.clone(),
            stages: ordered,
            execution_groups,
        })
    }
}

// ---------------------------------------------------------------------------
// Default decompile pipeline (§8.1)
// ---------------------------------------------------------------------------

/// The frozen decompile pipeline version, snapshotted onto each task
/// (JRX-M5-WF-105 §4.5) so history can be traced to the executing plan.
pub const DECOMPILE_PIPELINE_VERSION: &str = "1.0.0";

/// The frozen single-class decompilation pipeline (§8.1 dependency graph).
///
/// The M1–M4 engine executes this chain internally; the definition exists so the
/// planner, the executor and the observability layer all reference one shared,
/// versioned description of the stage order and scope.
pub fn decompile_pipeline_definition() -> PipelineDefinition {
    // A linear helper: each stage depends on the previous one.
    let chain: Vec<(StageId, StageKind, ExecutionScope, bool)> = vec![
        (
            id("input"),
            StageKind::InputResolution,
            ExecutionScope::Input,
            true,
        ),
        (
            id("m1"),
            StageKind::ClassParsing,
            ExecutionScope::Class,
            true,
        ),
        (
            id("m2"),
            StageKind::JvmSemanticAnalysis,
            ExecutionScope::Class,
            true,
        ),
        (
            id("m3-ir"),
            StageKind::IrLifting,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m3-cfg"),
            StageKind::ControlFlowAnalysis,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m3-df"),
            StageKind::DataFlowAnalysis,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m3-type"),
            StageKind::TypeAnalysis,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-sem"),
            StageKind::JavaSemanticRecovery,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-expr"),
            StageKind::ExpressionRecovery,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-stmt"),
            StageKind::StatementRecovery,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-cfg"),
            StageKind::StructuredControlFlowRecovery,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-exc"),
            StageKind::ExceptionRecovery,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-var"),
            StageKind::VariableScopeRecovery,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-ast"),
            StageKind::AstConstruction,
            ExecutionScope::Method,
            true,
        ),
        (
            id("m4-src"),
            StageKind::SourceGeneration,
            ExecutionScope::Class,
            true,
        ),
        // Quality is informative: a failure here keeps the source (§11.2).
        (
            id("m4-qual"),
            StageKind::QualityAssessment,
            ExecutionScope::Class,
            false,
        ),
    ];

    let mut stages = Vec::with_capacity(chain.len());
    for (index, (stage_id, stage_kind, execution_scope, required)) in chain.into_iter().enumerate()
    {
        let dependencies = if index == 0 {
            Vec::new()
        } else {
            vec![id(DECOMPILE_ORDER[index - 1])]
        };
        stages.push(StageDefinition {
            stage_id,
            stage_kind,
            dependencies,
            execution_scope,
            required,
        });
    }

    PipelineDefinition {
        pipeline_id: "classveil.decompile".into(),
        version: DECOMPILE_PIPELINE_VERSION.into(),
        stages,
        execution_policy: PipelineExecutionPolicy::default(),
        failure_policy: PipelineFailurePolicy::default(),
    }
}

/// Stage-id text in dependency order (used to wire `dependencies`).
const DECOMPILE_ORDER: &[&str] = &[
    "input", "m1", "m2", "m3-ir", "m3-cfg", "m3-df", "m3-type", "m4-sem", "m4-expr", "m4-stmt",
    "m4-cfg", "m4-exc", "m4-var", "m4-ast", "m4-src", "m4-qual",
];

fn id(name: &str) -> StageId {
    StageId(name.to_string())
}

// ---------------------------------------------------------------------------
// Status roll-up (§15.4, §10.4)
// ---------------------------------------------------------------------------

/// Rolls method statuses into a class status without hiding failures (§15.4).
pub fn roll_up_class_status(methods: &[MethodPipelineResult]) -> ClassPipelineStatus {
    if methods.is_empty() {
        return ClassPipelineStatus::Failed;
    }
    let mut any_cancelled = false;
    let mut any_resource_limited = false;
    let mut any_failed = false;
    let mut any_partial = false;
    let mut any_unsupported = false;
    let mut any_warnings = false;
    let mut all_completed = true;

    for method in methods {
        match method.status {
            StageStatus::Cancelled => {
                any_cancelled = true;
                all_completed = false;
            }
            StageStatus::ResourceLimited => {
                any_resource_limited = true;
                all_completed = false;
            }
            StageStatus::Failed => {
                any_failed = true;
                all_completed = false;
            }
            StageStatus::Partial => {
                any_partial = true;
                all_completed = false;
            }
            StageStatus::Unsupported => {
                any_unsupported = true;
                all_completed = false;
            }
            StageStatus::CompletedWithWarnings => {
                any_warnings = true;
            }
            StageStatus::Completed => {}
            StageStatus::Pending
            | StageStatus::Ready
            | StageStatus::Running
            | StageStatus::Skipped => {
                all_completed = false;
            }
        }
    }

    // Cancellation and resource limits dominate (never disguised as failure).
    if any_cancelled {
        return ClassPipelineStatus::Cancelled;
    }
    if any_resource_limited {
        return ClassPipelineStatus::ResourceLimited;
    }
    // A class whose methods all failed is Failed; a mix keeps the partials.
    if any_failed && !any_partial && !any_unsupported && !any_warnings && !has_completed(methods) {
        return ClassPipelineStatus::Failed;
    }
    if any_failed || any_partial {
        return ClassPipelineStatus::Partial;
    }
    if any_unsupported {
        return ClassPipelineStatus::Unsupported;
    }
    if !all_completed {
        return ClassPipelineStatus::Partial;
    }
    if any_warnings {
        return ClassPipelineStatus::CompletedWithWarnings;
    }
    ClassPipelineStatus::Completed
}

fn has_completed(methods: &[MethodPipelineResult]) -> bool {
    methods.iter().any(|m| {
        matches!(
            m.status,
            StageStatus::Completed | StageStatus::CompletedWithWarnings
        )
    })
}

/// Rolls class statuses into a pipeline status without hiding failures (§15.4).
pub fn roll_up_pipeline_status(classes: &[ClassPipelineResult]) -> PipelineStatus {
    if classes.is_empty() {
        return PipelineStatus::Failed;
    }
    let mut any_cancelled = false;
    let mut any_resource_limited = false;
    let mut any_failed = false;
    let mut any_partial = false;
    let mut any_warnings = false;

    for class in classes {
        match class.status {
            ClassPipelineStatus::Cancelled => any_cancelled = true,
            ClassPipelineStatus::ResourceLimited => any_resource_limited = true,
            ClassPipelineStatus::Failed => any_failed = true,
            ClassPipelineStatus::Partial | ClassPipelineStatus::Unsupported => any_partial = true,
            ClassPipelineStatus::CompletedWithWarnings => any_warnings = true,
            ClassPipelineStatus::Completed => {}
        }
    }

    if any_cancelled {
        return PipelineStatus::Cancelled;
    }
    if any_resource_limited {
        return PipelineStatus::ResourceLimited;
    }
    if any_failed && any_partial {
        return PipelineStatus::Partial;
    }
    if any_failed {
        return PipelineStatus::Failed;
    }
    if any_partial {
        return PipelineStatus::Partial;
    }
    if any_warnings {
        return PipelineStatus::CompletedWithWarnings;
    }
    PipelineStatus::Completed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stage(name: &str, deps: &[&str], required: bool) -> StageDefinition {
        StageDefinition {
            stage_id: id(name),
            stage_kind: StageKind::ClassParsing,
            dependencies: deps.iter().map(|d| id(d)).collect(),
            execution_scope: ExecutionScope::Class,
            required,
        }
    }

    #[test]
    fn default_pipeline_plans_into_a_linear_chain() {
        let definition = decompile_pipeline_definition();
        let plan = PipelinePlanner.plan(&definition).expect("plan");
        assert_eq!(plan.stages.len(), DECOMPILE_ORDER.len());
        // A linear chain yields exactly one stage per layer.
        assert_eq!(plan.execution_groups.len(), DECOMPILE_ORDER.len());
        // Topological order must match the declared dependency order.
        let ordered: Vec<String> = plan.stages.iter().map(|s| s.stage_id.to_string()).collect();
        assert_eq!(
            ordered,
            DECOMPILE_ORDER
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        // Source generation must precede quality assessment.
        let src = ordered.iter().position(|s| s == "m4-src").unwrap();
        let qual = ordered.iter().position(|s| s == "m4-qual").unwrap();
        assert!(src < qual);
    }

    #[test]
    fn planner_detects_missing_dependency() {
        let definition = PipelineDefinition {
            pipeline_id: "p".into(),
            version: "1".into(),
            stages: vec![stage("a", &["ghost"], true)],
            execution_policy: PipelineExecutionPolicy::default(),
            failure_policy: PipelineFailurePolicy::default(),
        };
        let error = PipelinePlanner.plan(&definition).expect_err("must fail");
        assert!(matches!(error, PlanError::MissingDependency { .. }));
        assert_eq!(error.code(), "CV-APP-PIPE-001");
    }

    #[test]
    fn planner_detects_cycle() {
        let definition = PipelineDefinition {
            pipeline_id: "p".into(),
            version: "1".into(),
            stages: vec![stage("a", &["b"], true), stage("b", &["a"], true)],
            execution_policy: PipelineExecutionPolicy::default(),
            failure_policy: PipelineFailurePolicy::default(),
        };
        let error = PipelinePlanner.plan(&definition).expect_err("must fail");
        assert_eq!(error, PlanError::Cycle);
    }

    #[test]
    fn planner_detects_duplicate_stage() {
        let definition = PipelineDefinition {
            pipeline_id: "p".into(),
            version: "1".into(),
            stages: vec![stage("a", &[], true), stage("a", &[], true)],
            execution_policy: PipelineExecutionPolicy::default(),
            failure_policy: PipelineFailurePolicy::default(),
        };
        let error = PipelinePlanner.plan(&definition).expect_err("must fail");
        assert!(matches!(error, PlanError::DuplicateStage(_)));
    }

    #[test]
    fn planner_groups_independent_stages_into_one_layer() {
        // a -> {b, c} -> d : three layers, middle layer holds b and c.
        let definition = PipelineDefinition {
            pipeline_id: "p".into(),
            version: "1".into(),
            stages: vec![
                stage("a", &[], true),
                stage("b", &["a"], true),
                stage("c", &["a"], true),
                stage("d", &["b", "c"], true),
            ],
            execution_policy: PipelineExecutionPolicy::default(),
            failure_policy: PipelineFailurePolicy::default(),
        };
        let plan = PipelinePlanner.plan(&definition).expect("plan");
        assert_eq!(plan.execution_groups.len(), 3);
        let middle = &plan.execution_groups[1];
        assert_eq!(
            middle.stage_ids,
            vec![id("b"), id("c")],
            "independent stages share a layer, sorted"
        );
    }

    #[test]
    fn class_roll_up_never_hides_a_failure() {
        let mixed = vec![
            MethodPipelineResult {
                method_id: "a".into(),
                status: StageStatus::Completed,
                has_body: true,
            },
            MethodPipelineResult {
                method_id: "b".into(),
                status: StageStatus::Failed,
                has_body: false,
            },
        ];
        // One good + one failed method is Partial, not Completed (§15.4).
        assert_eq!(roll_up_class_status(&mixed), ClassPipelineStatus::Partial);

        let all_failed = vec![MethodPipelineResult {
            method_id: "a".into(),
            status: StageStatus::Failed,
            has_body: false,
        }];
        assert_eq!(
            roll_up_class_status(&all_failed),
            ClassPipelineStatus::Failed
        );
    }

    #[test]
    fn cancellation_dominates_and_is_not_failure() {
        let methods = vec![
            MethodPipelineResult {
                method_id: "a".into(),
                status: StageStatus::Completed,
                has_body: true,
            },
            MethodPipelineResult {
                method_id: "b".into(),
                status: StageStatus::Cancelled,
                has_body: false,
            },
        ];
        assert_eq!(
            roll_up_class_status(&methods),
            ClassPipelineStatus::Cancelled
        );
        let classes = vec![ClassPipelineResult {
            class_id: "C".into(),
            package_name: None,
            status: ClassPipelineStatus::Cancelled,
            method_results: methods,
            artifacts: Vec::new(),
            diagnostic_count: 0,
        }];
        assert_eq!(roll_up_pipeline_status(&classes), PipelineStatus::Cancelled);
    }

    #[test]
    fn unsupported_is_not_promoted_to_completed() {
        let methods = vec![MethodPipelineResult {
            method_id: "a".into(),
            status: StageStatus::Unsupported,
            has_body: false,
        }];
        assert_eq!(
            roll_up_class_status(&methods),
            ClassPipelineStatus::Unsupported
        );
    }

    #[test]
    fn all_completed_with_warnings_rolls_up() {
        let methods = vec![MethodPipelineResult {
            method_id: "a".into(),
            status: StageStatus::CompletedWithWarnings,
            has_body: true,
        }];
        assert_eq!(
            roll_up_class_status(&methods),
            ClassPipelineStatus::CompletedWithWarnings
        );
        let classes = vec![ClassPipelineResult {
            class_id: "C".into(),
            package_name: None,
            status: ClassPipelineStatus::CompletedWithWarnings,
            method_results: methods,
            artifacts: Vec::new(),
            diagnostic_count: 1,
        }];
        assert_eq!(
            roll_up_pipeline_status(&classes),
            PipelineStatus::CompletedWithWarnings
        );
    }
}
