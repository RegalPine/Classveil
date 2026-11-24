//! Application repository ports and records (JRX-M5-WF-102 §13).
//!
//! Services depend only on these traits; Infrastructure supplies the adapters
//! (in-memory for WF-102 tests, SQLite-backed for tasks/results/artifacts in
//! WF-105/WF-107). Records are the persistence-facing shapes; DTOs are the
//! presentation-facing shapes and are derived from records by the services.

use crate::common::{
    ArtifactId, ArtifactKind, DiagnosticId, DiagnosticSeverity, InputId, InputSourceKind,
    InputStatus, Page, PageRequest, ProjectId, ResultId, ResultStatus, TaskId, TaskStatus,
    Timestamp,
};
use crate::dto::{DecompileOptions, DiagnosticDto, TaskProgress};
use crate::error::ApplicationError;
use serde::{Deserialize, Serialize};

/// A persisted project row.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRecord {
    /// Identifier.
    pub id: ProjectId,
    /// Name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Workspace path, when set.
    pub workspace_path: Option<std::path::PathBuf>,
    /// Creation time.
    pub created_at: Timestamp,
    /// Last update time.
    pub updated_at: Timestamp,
}

/// A persisted input row.
#[derive(Debug, Clone, PartialEq)]
pub struct InputRecord {
    /// Identifier.
    pub id: InputId,
    /// Owning project.
    pub project_id: ProjectId,
    /// Source classification.
    pub source_kind: InputSourceKind,
    /// Source name.
    pub source_name: String,
    /// Source path (never exposed as an artifact path).
    pub source_path: std::path::PathBuf,
    /// Discovered class count, once scanned.
    pub class_count: Option<u64>,
    /// Content hash of the source at the last scan (change detection, §9.3).
    pub source_hash: Option<crate::input::ContentHash>,
    /// Status.
    pub status: InputStatus,
}

/// A persisted task row.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskRecord {
    /// Identifier.
    pub id: TaskId,
    /// Owning project.
    pub project_id: ProjectId,
    /// Input being decompiled.
    pub input_id: InputId,
    /// Status.
    pub status: TaskStatus,
    /// Progress.
    pub progress: TaskProgress,
    /// Options snapshot fixed at submission (§12.3).
    pub options: DecompileOptions,
    /// Business classification (JRX-M5-WF-105 §3.2).
    pub task_type: crate::task::TaskType,
    /// Pipeline version snapshot (JRX-M5-WF-105 §4.5).
    pub pipeline_version: String,
    /// Terminal failure detail, when failed (JRX-M5-WF-105 §3.3).
    pub failure: Option<crate::task::TaskFailure>,
    /// Optimistic-lock version (JRX-M5-WF-105 §7.2); bumped on each update.
    pub version: u64,
    /// Creation time.
    pub created_at: Timestamp,
    /// Start time.
    pub started_at: Option<Timestamp>,
    /// Completion time.
    pub completed_at: Option<Timestamp>,
}

/// A persisted result row.
#[derive(Debug, Clone, PartialEq)]
pub struct ResultRecord {
    /// Identifier.
    pub id: ResultId,
    /// Producing task.
    pub task_id: TaskId,
    /// Status.
    pub status: ResultStatus,
    /// Total classes.
    pub class_count: u64,
    /// Completely recovered classes.
    pub successful_class_count: u64,
    /// Partially recovered classes.
    pub partial_class_count: u64,
    /// Failed classes.
    pub failed_class_count: u64,
    /// Published artifact ids.
    pub artifact_ids: Vec<ArtifactId>,
}

/// A persisted artifact metadata row.
#[derive(Debug, Clone, PartialEq)]
pub struct ArtifactRecord {
    /// Identifier.
    pub id: ArtifactId,
    /// Owning result.
    pub result_id: ResultId,
    /// Kind.
    pub kind: ArtifactKind,
    /// Media type.
    pub media_type: String,
    /// Size in bytes.
    pub size: u64,
    /// Content hash.
    pub content_hash: String,
    /// Creation time.
    pub created_at: Timestamp,
    /// Storage-relative key (resolved by the storage port, never a raw path).
    pub storage_key: String,
}

/// A persisted diagnostic row.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosticRecord {
    /// Identifier.
    pub id: DiagnosticId,
    /// Owning task.
    pub task_id: Option<TaskId>,
    /// Related class.
    pub class_id: Option<String>,
    /// Related method.
    pub method_id: Option<String>,
    /// Stage.
    pub stage: String,
    /// Code.
    pub code: String,
    /// Severity.
    pub severity: DiagnosticSeverity,
    /// Message.
    pub message: String,
}

impl From<&DiagnosticRecord> for DiagnosticDto {
    fn from(record: &DiagnosticRecord) -> Self {
        Self {
            id: record.id.clone(),
            task_id: record.task_id.clone(),
            class_id: record.class_id.clone(),
            method_id: record.method_id.clone(),
            stage: record.stage.clone(),
            code: record.code.clone(),
            severity: record.severity,
            message: record.message.clone(),
        }
    }
}

/// A diagnostic query filter (§11.3).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiagnosticQuery {
    /// Filter by task.
    pub task_id: Option<TaskId>,
    /// Filter by class.
    pub class_id: Option<String>,
    /// Filter by method.
    pub method_id: Option<String>,
    /// Filter by severity.
    pub severity: Option<DiagnosticSeverity>,
    /// Filter by stage.
    pub stage: Option<String>,
    /// Pagination.
    pub page: PageRequest,
}

/// Project persistence (§13.1).
pub trait ProjectRepository: Send + Sync {
    /// Inserts a new project.
    fn create(&self, record: ProjectRecord) -> Result<(), ApplicationError>;
    /// Finds a project by id.
    fn find(&self, id: &ProjectId) -> Result<Option<ProjectRecord>, ApplicationError>;
    /// Finds a project by name (conflict detection, §5.5).
    fn find_by_name(&self, name: &str) -> Result<Option<ProjectRecord>, ApplicationError>;
    /// Updates name/description.
    fn update(&self, record: ProjectRecord) -> Result<(), ApplicationError>;
    /// Deletes a project.
    fn delete(&self, id: &ProjectId) -> Result<(), ApplicationError>;
    /// Lists projects, deterministically ordered by id.
    fn list(&self, page: PageRequest) -> Result<Page<ProjectRecord>, ApplicationError>;
}

/// Input metadata persistence (§13.1).
pub trait InputRepository: Send + Sync {
    /// Inserts a new input.
    fn create(&self, record: InputRecord) -> Result<(), ApplicationError>;
    /// Finds an input by id.
    fn find(&self, id: &InputId) -> Result<Option<InputRecord>, ApplicationError>;
    /// Lists inputs of a project ordered by id.
    fn list_by_project(
        &self,
        project_id: &ProjectId,
        page: PageRequest,
    ) -> Result<Page<InputRecord>, ApplicationError>;
    /// Replaces an input record (status/class-count updates).
    fn update(&self, record: InputRecord) -> Result<(), ApplicationError>;
    /// Removes an input.
    fn delete(&self, id: &InputId) -> Result<(), ApplicationError>;
}

/// Task metadata persistence (§13.1).
pub trait TaskRepository: Send + Sync {
    /// Inserts a new task.
    fn create(&self, record: TaskRecord) -> Result<(), ApplicationError>;
    /// Finds a task by id.
    fn find(&self, id: &TaskId) -> Result<Option<TaskRecord>, ApplicationError>;
    /// Lists tasks of a project ordered by id.
    fn list_by_project(
        &self,
        project_id: &ProjectId,
        page: PageRequest,
    ) -> Result<Page<TaskRecord>, ApplicationError>;
    /// Replaces a task record (status/progress transitions). Implementations
    /// apply optimistic locking on `record.version` and report a conflict
    /// rather than silently overwriting (JRX-M5-WF-105 §7.2).
    fn update(&self, record: TaskRecord) -> Result<(), ApplicationError>;
    /// Lists every task not yet in a terminal state, for the startup recovery
    /// scan (JRX-M5-WF-105 §15.2).
    fn find_non_terminal(&self) -> Result<Vec<TaskRecord>, ApplicationError>;
}

/// A persisted task history event (JRX-M5-WF-105 §17.2).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskEventRecord {
    /// Owning task.
    pub task_id: TaskId,
    /// Monotonic per-task sequence (§17.4).
    pub sequence: u64,
    /// Event kind.
    pub event_type: crate::task::TaskEventType,
    /// When it occurred.
    pub occurred_at: Timestamp,
}

/// Append-only task history (§17.4); events are never modified in place.
pub trait TaskEventRepository: Send + Sync {
    /// Appends an event, assigning it the next per-task sequence.
    fn append(
        &self,
        task_id: &TaskId,
        event_type: crate::task::TaskEventType,
        at: Timestamp,
    ) -> Result<u64, ApplicationError>;
    /// Lists a task's events in sequence order.
    fn list(&self, task_id: &TaskId) -> Result<Vec<TaskEventRecord>, ApplicationError>;
}

/// Dispatch outbox status (JRX-M5-WF-105 §9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DispatchStatus {
    /// Waiting to be claimed.
    Pending,
    /// Claimed by a dispatcher, not yet accepted by the runtime.
    Claimed,
    /// Accepted and handed to the runtime.
    Accepted,
    /// Dispatch failed; may be retried.
    Failed,
    /// Cancelled before dispatch.
    Cancelled,
}

/// A persisted dispatch record (§7.3 `task_dispatches`).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskDispatchRecord {
    /// Dispatch identifier.
    pub id: String,
    /// Task to dispatch.
    pub task_id: TaskId,
    /// Dispatch status.
    pub status: DispatchStatus,
    /// Attempt counter (§16.4).
    pub attempt: u32,
    /// Earliest time the record may be claimed.
    pub available_at: Timestamp,
    /// When it was dispatched, once known.
    pub dispatched_at: Option<Timestamp>,
    /// Last dispatch error, if any.
    pub last_error: Option<String>,
}

/// Dispatch outbox (§7.4, §9.3): claims are atomic so a record is never
/// dispatched twice, and pending records survive a restart.
pub trait TaskDispatchRepository: Send + Sync {
    /// Inserts a pending dispatch record.
    fn insert(&self, record: TaskDispatchRecord) -> Result<(), ApplicationError>;
    /// Atomically claims the next pending record available at `now`.
    fn claim_next(&self, now: Timestamp) -> Result<Option<TaskDispatchRecord>, ApplicationError>;
    /// Updates a record's status/error.
    fn mark(
        &self,
        id: &str,
        status: DispatchStatus,
        error: Option<String>,
    ) -> Result<(), ApplicationError>;
    /// Lists records in a given status (recovery, observability).
    fn list_by_status(
        &self,
        status: DispatchStatus,
    ) -> Result<Vec<TaskDispatchRecord>, ApplicationError>;
}

/// Result metadata persistence (§13.1).
pub trait ResultRepository: Send + Sync {
    /// Inserts a new result.
    fn create(&self, record: ResultRecord) -> Result<(), ApplicationError>;
    /// Finds a result by id.
    fn find(&self, id: &ResultId) -> Result<Option<ResultRecord>, ApplicationError>;
    /// Finds the result published by a task, when any.
    fn find_by_task(&self, task_id: &TaskId) -> Result<Option<ResultRecord>, ApplicationError>;
}

/// Artifact metadata persistence (§13.1).
pub trait ArtifactRepository: Send + Sync {
    /// Inserts a new artifact row.
    fn create(&self, record: ArtifactRecord) -> Result<(), ApplicationError>;
    /// Finds an artifact by id.
    fn find(&self, id: &ArtifactId) -> Result<Option<ArtifactRecord>, ApplicationError>;
    /// Lists artifacts of a result ordered by id.
    fn list_by_result(
        &self,
        result_id: &ResultId,
        page: PageRequest,
    ) -> Result<Page<ArtifactRecord>, ApplicationError>;
}

/// Diagnostic persistence (§13.1).
pub trait DiagnosticRepository: Send + Sync {
    /// Appends diagnostics.
    fn append(&self, records: Vec<DiagnosticRecord>) -> Result<(), ApplicationError>;
    /// Queries diagnostics with a filter, ordered by id.
    fn query(&self, query: &DiagnosticQuery) -> Result<Page<DiagnosticRecord>, ApplicationError>;
}

/// Configuration persistence (§13.1).
pub trait ConfigurationRepository: Send + Sync {
    /// Reads the stored configuration.
    fn get(&self) -> Result<crate::bootstrap::ApplicationConfig, ApplicationError>;
    /// Persists a validated configuration.
    fn update(&self, config: crate::bootstrap::ApplicationConfig) -> Result<(), ApplicationError>;
}

/// Artifact content reader (§10.5: reads go through the storage port, never a
/// raw path). WF-107 supplies the filesystem adapter with hash verification.
pub trait ArtifactStorageReader: Send + Sync {
    /// Reads artifact content by its opaque storage key.
    fn read(&self, storage_key: &str) -> Result<Vec<u8>, ApplicationError>;
}

/// Artifact content writer (JRX-M5-WF-104 §16.1: generated source is published
/// as an artifact). The pipeline adapter publishes through this port; the
/// filesystem adapter lives in Infrastructure. Content addressing, hashing and
/// metadata rows arrive in WF-107.
pub trait ArtifactStorageWriter: Send + Sync {
    /// Publishes `contents` under a relative `storage_key`, atomically.
    fn write(&self, storage_key: &str, contents: &[u8]) -> Result<(), ApplicationError>;
}
