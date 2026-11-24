//! Application runtime ports (JRX-M5-WF-102 §13.1): clock, id generation and
//! pipeline execution. Repository ports live in [`crate::repo`]; the bootstrap
//! lifecycle ports live in [`crate::bootstrap::ports`].

use crate::common::{IdGenerator, InputId, ProjectId, ResultId, TaskId, Timestamp};
use crate::dto::DecompileOptions;
use crate::error::ApplicationError;

/// Time source (§13.1 ClockPort); injectable for deterministic tests.
pub trait ClockPort: Send + Sync {
    /// The current UTC instant.
    fn now(&self) -> Timestamp;
}

/// Identifier source (§13.1 IdGeneratorPort); one mechanism for all entries.
pub trait IdGeneratorPort: Send + Sync {
    /// Next project id.
    fn project_id(&self) -> ProjectId;
    /// Next input id.
    fn input_id(&self) -> InputId;
    /// Next task id.
    fn task_id(&self) -> TaskId;
    /// Next result id.
    fn result_id(&self) -> ResultId;
}

/// A pipeline execution request handed to the engine host (WF-104 fills the
/// real M1–M4 orchestration; WF-102 fixes the contract only).
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineJob {
    /// Task being executed.
    pub task_id: TaskId,
    /// Input path resolved by the Input service.
    pub input_path: std::path::PathBuf,
    /// Options snapshot fixed at submission.
    pub options: DecompileOptions,
}

/// One generated compilation unit produced by the pipeline (JRX-M5-WF-104 §15,
/// §16.1). Carries the recovered Java source and, once published by the
/// adapter through the Artifact Application Service, the artifact id.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineCompilationUnit {
    /// Suggested file name (e.g. `Foo.java`).
    pub file_name: String,
    /// Per-unit status.
    pub status: crate::common::TaskStatus,
    /// Generated Java source text.
    pub source: String,
    /// First-class artifact id, set once the source has been published
    /// (JRX-M5-WF-107 §11.1: a lifecycle row, not an opaque storage key).
    pub artifact_id: Option<crate::common::ArtifactId>,
}

/// One engine finding observed during a run, carried in transport form so the
/// decompile job can hand it to the Diagnostics Application Service
/// (JRX-M5-WF-108 §15.2 "Pipeline Diagnostic Ingestion": after a decompile the
/// M1–M4 findings must be queryable by task/class/method). The adapter inside
/// the pipeline only translates — severity, code, message and offsets are
/// preserved exactly, nothing is summarized away (§5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineDiagnostic {
    /// Class the finding was reported against.
    pub class_id: String,
    /// Method label, when the finding is method-scoped.
    pub method_id: Option<String>,
    /// Recovery stage that produced it (the engine's stable stage name).
    pub stage: String,
    /// Stable diagnostic code (`CV-RCV-*`, or a preserved upstream code).
    pub code: String,
    /// Severity on the unified scale.
    pub severity: crate::diagnostics::DiagnosticSeverity,
    /// Human-readable description.
    pub message: String,
    /// Bytecode offset of the originating instruction, when the engine gave one.
    pub bytecode_offset: Option<u32>,
    /// Upstream code preserved verbatim when this finding is a translation.
    pub source_code: Option<String>,
}

/// The outcome of one pipeline execution.
#[derive(Debug, Clone, PartialEq)]
pub struct PipelineOutcome {
    /// Task status produced by the pipeline.
    pub status: crate::common::TaskStatus,
    /// Completed units, when known.
    pub completed_units: Option<u64>,
    /// Total units, when known.
    pub total_units: Option<u64>,
    /// Total classes processed (§15.4 independent counting).
    pub class_count: u64,
    /// Completely recovered classes.
    pub successful_class_count: u64,
    /// Partially recovered classes.
    pub partial_class_count: u64,
    /// Failed classes.
    pub failed_class_count: u64,
    /// Generated compilation units, in deterministic order.
    pub compilation_units: Vec<PipelineCompilationUnit>,
    /// Execution metrics (§17.2).
    pub metrics: crate::pipeline::PipelineExecutionMetrics,
    /// Engine findings observed during the run, in report order (class-level
    /// first, then the methods of that class).
    pub diagnostics: Vec<PipelineDiagnostic>,
    /// The structured per-class/per-method pipeline result that the Result
    /// subsystem maps into the Task/Class/Method hierarchy
    /// (JRX-M5-WF-106 §6.3). Carries the roll-up the adapter computed so no
    /// re-analysis is needed downstream.
    pub pipeline_result: crate::pipeline::PipelineResult,
}

impl PipelineOutcome {
    /// A failed outcome carrying no units (used on hard pipeline errors).
    pub fn failed(task_id: &TaskId, input_id: &InputId) -> Self {
        Self {
            status: crate::common::TaskStatus::Failed,
            completed_units: None,
            total_units: None,
            class_count: 0,
            successful_class_count: 0,
            partial_class_count: 0,
            failed_class_count: 0,
            compilation_units: Vec::new(),
            metrics: crate::pipeline::PipelineExecutionMetrics::default(),
            diagnostics: Vec::new(),
            pipeline_result: crate::pipeline::PipelineResult {
                task_id: task_id.clone(),
                input_id: input_id.clone(),
                status: crate::pipeline::PipelineStatus::Failed,
                class_results: Vec::new(),
                metrics: crate::pipeline::PipelineExecutionMetrics::default(),
            },
        }
    }
}

/// Core pipeline execution (§13.1 PipelineExecutionPort).
pub trait PipelineExecutionPort: Send + Sync {
    /// Runs the M1–M4 pipeline for one job synchronously on a worker thread.
    fn execute(&self, job: PipelineJob) -> Result<PipelineOutcome, ApplicationError>;
}

/// A unit of enqueued background work.
pub type QueuedJob = Box<dyn FnOnce() + Send + 'static>;

/// Task queue submission (§13.1 TaskRuntimePort submission half).
///
/// Separated from the bootstrap lifecycle port so services can enqueue work
/// without depending on Infrastructure's runtime type.
pub trait TaskQueuePort: Send + Sync {
    /// Enqueues a job; rejected when the runtime is not accepting work.
    fn enqueue(&self, job: QueuedJob) -> Result<(), ApplicationError>;
    /// Requests cancellation of a running/queued task (idempotent, §8.4).
    fn cancel(&self, task_id: &TaskId) -> Result<(), ApplicationError>;
}

/// The default wall-clock time source.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl ClockPort for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }
}

/// A fixed clock for deterministic tests.
#[derive(Debug, Clone, Copy)]
pub struct FixedClock(Timestamp);

impl FixedClock {
    /// A clock always returning `timestamp`.
    pub const fn new(timestamp: Timestamp) -> Self {
        Self(timestamp)
    }
}

impl ClockPort for FixedClock {
    fn now(&self) -> Timestamp {
        self.0
    }
}

impl IdGeneratorPort for IdGenerator {
    fn project_id(&self) -> ProjectId {
        IdGenerator::project_id(self)
    }
    fn input_id(&self) -> InputId {
        IdGenerator::input_id(self)
    }
    fn task_id(&self) -> TaskId {
        IdGenerator::task_id(self)
    }
    fn result_id(&self) -> ResultId {
        IdGenerator::result_id(self)
    }
}
