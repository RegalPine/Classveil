//! The eight Application Services (JRX-M5-WF-102 §5–§12, SVC-T006…T013).
//!
//! Each service is a use-case-facing object that depends only on ports
//! (repositories, clock, id generator, queue, pipeline, storage). Services never
//! touch SQLite, the filesystem or the engine directly, and never depend on UI
//! or CLI types (§1.1). Concrete structs implement the public traits so
//! `ApplicationServices` can hold them as `Arc<dyn _>`.

use std::sync::Arc;

use crate::bootstrap::ApplicationConfig;
use crate::common::{
    ArtifactId, InputId, InputStatus, Page, PageRequest, ProjectId, ResultId, ResultStatus, TaskId,
    TaskStatus,
};
use crate::dto::{
    ArtifactDto, CreateProjectRequest, DecompileRequest, DecompileResultDto, DecompileSubmission,
    DiagnosticDto, DiagnosticSummary, InputDto, InputSource, ProjectDto, RegisterInputRequest,
    TaskDto, TaskProgress, UpdateProjectRequest,
};
use crate::error::ApplicationError;
use crate::input::{InputScanResultDto, InputScanStatus, InputScannerPort, ScanInputRequest};
use crate::ports::{ClockPort, IdGeneratorPort, PipelineJob, TaskQueuePort};
use crate::repo::{
    ArtifactRecord, ArtifactRepository, ArtifactStorageReader, ConfigurationRepository,
    DiagnosticQuery, DiagnosticRepository, InputRecord, InputRepository, ProjectRecord,
    ProjectRepository, ResultRecord, ResultRepository, TaskRecord, TaskRepository,
};

type AppResult<T> = Result<T, ApplicationError>;

fn not_found(entity: &'static str, id: &dyn ToString) -> ApplicationError {
    ApplicationError::NotFound {
        entity,
        id: id.to_string(),
    }
}

// ===========================================================================
// Project (§5)
// ===========================================================================

/// Project lifecycle use cases (§5.2).
pub trait ProjectService: Send + Sync {
    /// Creates a project.
    fn create_project(&self, request: CreateProjectRequest) -> AppResult<ProjectDto>;
    /// Reads a project.
    fn get_project(&self, id: &ProjectId) -> AppResult<ProjectDto>;
    /// Updates name/description.
    fn update_project(&self, request: UpdateProjectRequest) -> AppResult<ProjectDto>;
    /// Deletes a project (blocked while tasks are still active, §5.5).
    fn delete_project(&self, id: &ProjectId) -> AppResult<()>;
    /// Lists projects.
    fn list_projects(&self, page: PageRequest) -> AppResult<Page<ProjectDto>>;
}

/// Concrete project service.
pub struct ProjectServiceImpl {
    projects: Arc<dyn ProjectRepository>,
    tasks: Arc<dyn TaskRepository>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdGeneratorPort>,
}

impl ProjectServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(
        projects: Arc<dyn ProjectRepository>,
        tasks: Arc<dyn TaskRepository>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdGeneratorPort>,
    ) -> Self {
        Self {
            projects,
            tasks,
            clock,
            ids,
        }
    }
}

impl ProjectService for ProjectServiceImpl {
    fn create_project(&self, request: CreateProjectRequest) -> AppResult<ProjectDto> {
        if request.name.trim().is_empty() {
            return Err(ApplicationError::Validation {
                reason: "project name must not be empty".into(),
            });
        }
        let now = self.clock.now();
        let record = ProjectRecord {
            id: self.ids.project_id(),
            name: request.name,
            description: request.description,
            workspace_path: request.workspace_path,
            created_at: now,
            updated_at: now,
        };
        self.projects.create(record.clone())?;
        Ok(to_project_dto(&record))
    }

    fn get_project(&self, id: &ProjectId) -> AppResult<ProjectDto> {
        let record = self
            .projects
            .find(id)?
            .ok_or_else(|| not_found("project", id))?;
        Ok(to_project_dto(&record))
    }

    fn update_project(&self, request: UpdateProjectRequest) -> AppResult<ProjectDto> {
        let mut record = self
            .projects
            .find(&request.project_id)?
            .ok_or_else(|| not_found("project", &request.project_id))?;
        if let Some(name) = request.name {
            if name.trim().is_empty() {
                return Err(ApplicationError::Validation {
                    reason: "project name must not be empty".into(),
                });
            }
            record.name = name;
        }
        if let Some(description) = request.description {
            record.description = Some(description);
        }
        record.updated_at = self.clock.now();
        self.projects.update(record.clone())?;
        Ok(to_project_dto(&record))
    }

    fn delete_project(&self, id: &ProjectId) -> AppResult<()> {
        // §5.5: refuse to physically delete a project with active tasks.
        let active = self.tasks.list_by_project(id, PageRequest::first(500))?;
        if active.items.iter().any(|task| !task.status.is_terminal()) {
            return Err(ApplicationError::Conflict {
                reason: "project has tasks that are not terminal".into(),
            });
        }
        self.projects.delete(id)
    }

    fn list_projects(&self, page: PageRequest) -> AppResult<Page<ProjectDto>> {
        let records = self.projects.list(page)?;
        Ok(Page::new(
            records.items.iter().map(to_project_dto).collect(),
            records.total,
            PageRequest {
                offset: records.offset,
                limit: records.limit,
            },
        ))
    }
}

fn to_project_dto(record: &ProjectRecord) -> ProjectDto {
    ProjectDto {
        id: record.id.clone(),
        name: record.name.clone(),
        description: record.description.clone(),
        created_at: record.created_at,
        updated_at: record.updated_at,
    }
}

// ===========================================================================
// Input (§6)
// ===========================================================================

/// Input registration and validation use cases (§6.2).
pub trait InputService: Send + Sync {
    /// Registers an input under a project.
    fn register_input(&self, request: RegisterInputRequest) -> AppResult<InputDto>;
    /// Reads an input.
    fn get_input(&self, id: &InputId) -> AppResult<InputDto>;
    /// Lists inputs of a project.
    fn list_inputs(&self, project_id: &ProjectId, page: PageRequest) -> AppResult<Page<InputDto>>;
    /// Validates the input source exists, moving it to Ready/Invalid (§6.5).
    fn validate_input(&self, id: &InputId) -> AppResult<InputDto>;
    /// Scans the input into a manifest, updating status and class count
    /// (JRX-M5-WF-103 §12.1).
    fn scan(&self, request: ScanInputRequest) -> AppResult<InputScanResultDto>;
    /// Removes an input registration.
    fn remove_input(&self, id: &InputId) -> AppResult<()>;
}

/// Concrete input service.
pub struct InputServiceImpl {
    inputs: Arc<dyn InputRepository>,
    projects: Arc<dyn ProjectRepository>,
    ids: Arc<dyn IdGeneratorPort>,
    scanner: Arc<dyn InputScannerPort>,
}

impl InputServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(
        inputs: Arc<dyn InputRepository>,
        projects: Arc<dyn ProjectRepository>,
        ids: Arc<dyn IdGeneratorPort>,
        scanner: Arc<dyn InputScannerPort>,
    ) -> Self {
        Self {
            inputs,
            projects,
            ids,
            scanner,
        }
    }
}

impl InputService for InputServiceImpl {
    fn register_input(&self, request: RegisterInputRequest) -> AppResult<InputDto> {
        // The owning project must exist (§6.5: no successful DTO on bad input).
        self.projects
            .find(&request.project_id)?
            .ok_or_else(|| not_found("project", &request.project_id))?;
        let source_name = request
            .source
            .path()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| request.source.path().to_string_lossy().into_owned());
        let record = InputRecord {
            id: self.ids.input_id(),
            project_id: request.project_id,
            source_kind: request.source.kind(),
            source_name,
            source_path: request.source.path().clone(),
            class_count: None,
            source_hash: None,
            status: InputStatus::Registered,
        };
        self.inputs.create(record.clone())?;
        Ok(to_input_dto(&record))
    }

    fn get_input(&self, id: &InputId) -> AppResult<InputDto> {
        let record = self
            .inputs
            .find(id)?
            .ok_or_else(|| not_found("input", id))?;
        Ok(to_input_dto(&record))
    }

    fn list_inputs(&self, project_id: &ProjectId, page: PageRequest) -> AppResult<Page<InputDto>> {
        let records = self.inputs.list_by_project(project_id, page)?;
        Ok(Page::new(
            records.items.iter().map(to_input_dto).collect(),
            records.total,
            PageRequest {
                offset: records.offset,
                limit: records.limit,
            },
        ))
    }

    fn validate_input(&self, id: &InputId) -> AppResult<InputDto> {
        let mut record = self
            .inputs
            .find(id)?
            .ok_or_else(|| not_found("input", id))?;
        record.status = if record.source_path.exists() {
            InputStatus::Ready
        } else {
            InputStatus::Invalid
        };
        self.inputs.update(record.clone())?;
        Ok(to_input_dto(&record))
    }

    fn remove_input(&self, id: &InputId) -> AppResult<()> {
        self.inputs.delete(id)
    }

    fn scan(&self, request: ScanInputRequest) -> AppResult<InputScanResultDto> {
        let mut record = self
            .inputs
            .find(&request.input_id)?
            .ok_or_else(|| not_found("input", &request.input_id))?;
        let source = source_of(&record);
        let manifest = self
            .scanner
            .scan(&request.input_id, &source, &request.options)?;

        // Change detection (§9.3): a differing source hash marks the input
        // Changed before it is re-validated to Ready.
        let changed = record
            .source_hash
            .as_ref()
            .is_some_and(|previous| manifest.source_hash.as_ref() != Some(previous));

        let has_errors = manifest.warnings.iter().any(|warning| !warning.warning);
        let has_warnings = manifest.warnings.iter().any(|warning| warning.warning);
        let status = if has_errors {
            InputScanStatus::Partial
        } else if has_warnings {
            InputScanStatus::CompleteWithWarnings
        } else {
            InputScanStatus::Complete
        };

        record.class_count = Some(manifest.class_entry_count);
        record.source_hash = manifest.source_hash.clone();
        record.status = if changed {
            InputStatus::Changed
        } else {
            match status {
                InputScanStatus::Complete => InputStatus::Ready,
                InputScanStatus::CompleteWithWarnings => InputStatus::ReadyWithWarnings,
                _ => InputStatus::Invalid,
            }
        };
        self.inputs.update(record.clone())?;

        Ok(InputScanResultDto {
            input_id: request.input_id,
            status,
            total_entries: manifest.total_entries,
            class_entries: manifest.class_entry_count,
            rejected_entries: manifest.rejected_entries,
            diagnostics: manifest.warnings,
        })
    }
}

/// Rebuilds the logical input source from a persisted record.
fn source_of(record: &InputRecord) -> InputSource {
    match record.source_kind {
        crate::common::InputSourceKind::ClassFile => {
            InputSource::ClassFile(record.source_path.clone())
        }
        crate::common::InputSourceKind::JarArchive | crate::common::InputSourceKind::ZipArchive => {
            InputSource::Archive(record.source_path.clone())
        }
        crate::common::InputSourceKind::Directory => {
            InputSource::Directory(record.source_path.clone())
        }
    }
}

fn to_input_dto(record: &InputRecord) -> InputDto {
    InputDto {
        id: record.id.clone(),
        project_id: record.project_id.clone(),
        source_kind: record.source_kind,
        source_name: record.source_name.clone(),
        class_count: record.class_count,
        status: record.status,
    }
}

// ===========================================================================
// Decompile (§7)
// ===========================================================================

/// Decompile submission use cases (§7.2).
pub trait DecompileService: Send + Sync {
    /// Validates a request without creating a task.
    fn validate_decompile_request(&self, request: &DecompileRequest) -> AppResult<()>;
    /// Submits a decompile task; returns before execution completes (§7.6).
    fn submit_decompile(&self, request: DecompileRequest) -> AppResult<DecompileSubmission>;
}

/// Concrete decompile service.
pub struct DecompileServiceImpl {
    inputs: Arc<dyn InputRepository>,
    tasks: Arc<dyn TaskRepository>,
    results: Arc<dyn ResultRepository>,
    queue: Arc<dyn TaskQueuePort>,
    pipeline: Arc<dyn crate::ports::PipelineExecutionPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdGeneratorPort>,
    result_rich: Arc<dyn crate::result::ResultApplicationService>,
    diagnostics: Arc<dyn crate::diagnostics::DiagnosticsApplicationService>,
}

impl DecompileServiceImpl {
    /// Assembles the service from its ports.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        inputs: Arc<dyn InputRepository>,
        tasks: Arc<dyn TaskRepository>,
        results: Arc<dyn ResultRepository>,
        queue: Arc<dyn TaskQueuePort>,
        pipeline: Arc<dyn crate::ports::PipelineExecutionPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdGeneratorPort>,
        result_rich: Arc<dyn crate::result::ResultApplicationService>,
        diagnostics: Arc<dyn crate::diagnostics::DiagnosticsApplicationService>,
    ) -> Self {
        Self {
            inputs,
            tasks,
            results,
            queue,
            pipeline,
            clock,
            ids,
            result_rich,
            diagnostics,
        }
    }
}

impl DecompileService for DecompileServiceImpl {
    fn validate_decompile_request(&self, request: &DecompileRequest) -> AppResult<()> {
        let input = self
            .inputs
            .find(&request.input_id)?
            .ok_or_else(|| not_found("input", &request.input_id))?;
        if input.project_id != request.project_id {
            return Err(ApplicationError::Validation {
                reason: "input does not belong to the given project".into(),
            });
        }
        if input.status != InputStatus::Ready {
            return Err(ApplicationError::Conflict {
                reason: "input is not validated/ready for decompilation".into(),
            });
        }
        Ok(())
    }

    fn submit_decompile(&self, request: DecompileRequest) -> AppResult<DecompileSubmission> {
        self.validate_decompile_request(&request)?;
        let input = self
            .inputs
            .find(&request.input_id)?
            .ok_or_else(|| not_found("input", &request.input_id))?;
        let now = self.clock.now();
        let task_id = self.ids.task_id();
        let record = TaskRecord {
            id: task_id.clone(),
            project_id: request.project_id,
            input_id: request.input_id,
            status: TaskStatus::Queued,
            progress: TaskProgress::default(),
            options: request.options,
            task_type: crate::task::TaskType::DecompileClass,
            pipeline_version: crate::pipeline::DECOMPILE_PIPELINE_VERSION.into(),
            failure: None,
            version: 0,
            created_at: now,
            started_at: None,
            completed_at: None,
        };
        self.tasks.create(record)?;

        // Build the worker job (§7.5): mark running, execute, publish result.
        let pipeline = Arc::clone(&self.pipeline);
        let tasks = Arc::clone(&self.tasks);
        let results = Arc::clone(&self.results);
        let clock = Arc::clone(&self.clock);
        let ids = Arc::clone(&self.ids);
        let result_rich = Arc::clone(&self.result_rich);
        let diagnostics = Arc::clone(&self.diagnostics);
        let job_task = task_id.clone();
        let input_path = input.source_path.clone();
        let options = request.options;
        let job = Box::new(move || {
            run_pipeline_job(
                &pipeline,
                &tasks,
                &results,
                &clock,
                &ids,
                &result_rich,
                &diagnostics,
                &job_task,
                input_path,
                options,
            );
        });

        // §7.6: an enqueue failure must not leave an unexplained Queued task.
        if let Err(error) = self.queue.enqueue(job) {
            if let Ok(Some(mut record)) = self.tasks.find(&task_id) {
                record.status = TaskStatus::Failed;
                record.completed_at = Some(self.clock.now());
                let _ = self.tasks.update(record);
            }
            return Err(error);
        }

        Ok(DecompileSubmission {
            task_id,
            accepted_at: now,
            status: TaskStatus::Queued,
        })
    }
}

/// Executes one pipeline job on a worker thread and publishes the outcome.
#[allow(clippy::too_many_arguments)]
fn run_pipeline_job(
    pipeline: &Arc<dyn crate::ports::PipelineExecutionPort>,
    tasks: &Arc<dyn TaskRepository>,
    results: &Arc<dyn ResultRepository>,
    clock: &Arc<dyn ClockPort>,
    ids: &Arc<dyn IdGeneratorPort>,
    result_rich: &Arc<dyn crate::result::ResultApplicationService>,
    diagnostics: &Arc<dyn crate::diagnostics::DiagnosticsApplicationService>,
    task_id: &TaskId,
    input_path: std::path::PathBuf,
    options: crate::dto::DecompileOptions,
) {
    if let Ok(Some(mut record)) = tasks.find(task_id) {
        // A task cancelled before it started must not be resurrected (§8.4).
        if record.status == TaskStatus::Cancelled {
            return;
        }
        record.status = TaskStatus::Running;
        record.started_at = Some(clock.now());
        let _ = tasks.update(record);
    }

    let job = PipelineJob {
        task_id: task_id.clone(),
        input_path,
        options,
    };
    let outcome = pipeline.execute(job);

    let (status, progress, counts, artifact_ids) = match &outcome {
        Ok(outcome) => {
            let progress = match (outcome.completed_units, outcome.total_units) {
                (Some(completed), Some(total)) => TaskProgress::with_units(completed, total),
                _ => TaskProgress::default(),
            };
            // Published source artifacts carry first-class ids from the
            // Artifact Application Service; those become the result artifact
            // ids so query/export/verify resolve the same rows (§15.1, WF-107).
            let artifact_ids = outcome
                .compilation_units
                .iter()
                .filter_map(|unit| unit.artifact_id.clone())
                .collect();
            let counts = (
                outcome.class_count,
                outcome.successful_class_count,
                outcome.partial_class_count,
                outcome.failed_class_count,
            );
            (outcome.status, progress, counts, artifact_ids)
        }
        Err(_) => (
            TaskStatus::Failed,
            TaskProgress::default(),
            (0, 0, 0, 0),
            Vec::new(),
        ),
    };

    // WF-108 §15.2: the engine findings this run produced become queryable
    // diagnostics. This happens *before* the task reaches its terminal state,
    // so any caller that observes `Partial`/`Failed`/`Completed` also sees the
    // complete finding set — a query can never race a half-written report
    // (§15.1). A persistence failure never turns a finished run into a failed
    // one; the task and its result stay authoritative (§16.3).
    if let Ok(outcome) = &outcome {
        let findings: Vec<_> = outcome
            .diagnostics
            .iter()
            .map(|finding| crate::diagnostics::from_pipeline_diagnostic(finding, task_id))
            .collect();
        if !findings.is_empty() {
            let _ = diagnostics.ingest(crate::diagnostics::DiagnosticIngestRequest::new(findings));
        }
    }

    if let Ok(Some(mut record)) = tasks.find(task_id) {
        record.status = status;
        record.progress = progress;
        record.completed_at = Some(clock.now());
        let _ = tasks.update(record);
    }

    let result_record = ResultRecord {
        id: ids.result_id(),
        task_id: task_id.clone(),
        status: result_status_from_task(status),
        class_count: counts.0,
        successful_class_count: counts.1,
        partial_class_count: counts.2,
        failed_class_count: counts.3,
        artifact_ids,
    };
    let _ = results.create(result_record);

    // WF-106 §15: also publish the structured Task/Class/Method result so it
    // is queryable. A publication failure must never fail the task or delete
    // already-published artifacts (§16.3); the best-effort persist is guarded
    // by the mapper, which refuses to fabricate a result with no class detail.
    if let Ok(outcome) = &outcome {
        let request = crate::result::PersistPipelineResultRequest {
            task_id: task_id.clone(),
            pipeline_result: outcome.pipeline_result.clone(),
            // Derived from the task id so a retried job re-publishes idempotently
            // rather than duplicating history (§15.3).
            publication_id: crate::common::PublicationId::from(format!("pub-{task_id}").as_str()),
        };
        if let Err(error) = result_rich.persist_pipeline_result(request) {
            // §16.3: a publication that never reached storage is *recorded*. The
            // run keeps the status it finished with — a persistence failure must
            // not rewrite it — but the structured result is what the class list,
            // the package grouping and an export all read, so its absence has to
            // be queryable instead of showing up as a file list nobody can explain.
            let finding = publication_failure_diagnostic(task_id, &error);
            let _ = diagnostics.ingest(crate::diagnostics::DiagnosticIngestRequest::new(vec![
                finding,
            ]));
        }
    }
}

/// One task-scoped finding for a structured result that failed to publish (§16.3).
///
/// Code, title and message come through `to_user_facing`, the crate's sanitizing
/// boundary: a finding stored next to engine findings must not carry a raw
/// database error string into a diagnostics panel.
fn publication_failure_diagnostic(
    task_id: &TaskId,
    error: &ApplicationError,
) -> crate::diagnostics::Diagnostic {
    let user = error.to_user_facing();
    let component = crate::diagnostics::DiagnosticSource::Application;
    crate::diagnostics::Diagnostic {
        id: crate::common::DiagnosticId::from(String::new()),
        code: crate::diagnostics::DiagnosticCode(user.code),
        // The run itself produced its artifacts, so this is an incomplete result
        // rather than a failed one.
        severity: crate::diagnostics::DiagnosticSeverity::Warning,
        category: crate::diagnostics::category_for_source(component),
        title: user.title,
        message: format!(
            "{} The structured result was not published, so class queries and the \
             package grouping have no rows for this task.",
            user.message
        ),
        origin: crate::diagnostics::DiagnosticOrigin::of(component),
        context: crate::diagnostics::DiagnosticContext {
            task_id: Some(task_id.clone()),
            ..crate::diagnostics::DiagnosticContext::default()
        },
        location: None,
        evidence: Vec::new(),
        status: crate::diagnostics::DiagnosticStatus::Active,
        // `ingest` assigns the fingerprint, which is what makes a retried run
        // record one finding instead of one per attempt (§10.2).
        fingerprint: String::new(),
        created_at: crate::common::Timestamp::from_unix_millis(0),
        version: 0,
    }
}

fn result_status_from_task(status: TaskStatus) -> ResultStatus {
    // Honest mapping (JRX-M5-WF-106 §3.5): cancellation and resource limits are
    // never disguised as a failure.
    ResultStatus::from_task_status(status)
}

// ===========================================================================
// Task (§8)
// ===========================================================================

/// Task lifecycle query and cancellation use cases (§8.2).
pub trait TaskService: Send + Sync {
    /// Reads a task.
    fn get_task(&self, id: &TaskId) -> AppResult<TaskDto>;
    /// Lists tasks of a project.
    fn list_tasks(&self, project_id: &ProjectId, page: PageRequest) -> AppResult<Page<TaskDto>>;
    /// Requests cancellation (idempotent, §8.4).
    fn cancel_task(&self, id: &TaskId) -> AppResult<TaskDto>;
    /// Reads task progress.
    fn get_task_progress(&self, id: &TaskId) -> AppResult<TaskProgress>;
}

/// Concrete task service.
pub struct TaskServiceImpl {
    tasks: Arc<dyn TaskRepository>,
    queue: Arc<dyn TaskQueuePort>,
    clock: Arc<dyn ClockPort>,
    cancellation: crate::cancellation::CancellationRegistry,
}

impl TaskServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(
        tasks: Arc<dyn TaskRepository>,
        queue: Arc<dyn TaskQueuePort>,
        clock: Arc<dyn ClockPort>,
        cancellation: crate::cancellation::CancellationRegistry,
    ) -> Self {
        Self {
            tasks,
            queue,
            clock,
            cancellation,
        }
    }
}

impl TaskService for TaskServiceImpl {
    fn get_task(&self, id: &TaskId) -> AppResult<TaskDto> {
        let record = self.tasks.find(id)?.ok_or_else(|| not_found("task", id))?;
        Ok(to_task_dto(&record))
    }

    fn list_tasks(&self, project_id: &ProjectId, page: PageRequest) -> AppResult<Page<TaskDto>> {
        let records = self.tasks.list_by_project(project_id, page)?;
        Ok(Page::new(
            records.items.iter().map(to_task_dto).collect(),
            records.total,
            PageRequest {
                offset: records.offset,
                limit: records.limit,
            },
        ))
    }

    fn cancel_task(&self, id: &TaskId) -> AppResult<TaskDto> {
        let mut record = self.tasks.find(id)?.ok_or_else(|| not_found("task", id))?;
        // Idempotent: an already terminal task is returned unchanged (§8.4).
        if record.status.is_terminal() {
            return Ok(to_task_dto(&record));
        }
        // Notify the runtime (best-effort) and signal any in-flight pipeline
        // run cooperatively (§14.2), then transition the record.
        let _ = self.queue.cancel(id);
        self.cancellation.cancel(id);
        record.status = match record.status {
            // Not yet running: cancel outright (§4.3 Queued/Dispatching → Cancelled).
            TaskStatus::Created | TaskStatus::Queued | TaskStatus::Dispatching => {
                TaskStatus::Cancelled
            }
            // Running: request cancellation; the pipeline finalizes the state.
            _ => TaskStatus::Cancelling,
        };
        if record.status == TaskStatus::Cancelled {
            record.completed_at = Some(self.clock.now());
        }
        self.tasks.update(record.clone())?;
        Ok(to_task_dto(&record))
    }

    fn get_task_progress(&self, id: &TaskId) -> AppResult<TaskProgress> {
        let record = self.tasks.find(id)?.ok_or_else(|| not_found("task", id))?;
        Ok(record.progress)
    }
}

fn to_task_dto(record: &TaskRecord) -> TaskDto {
    TaskDto {
        id: record.id.clone(),
        project_id: record.project_id.clone(),
        input_id: record.input_id.clone(),
        status: record.status,
        progress: record.progress.clone(),
        created_at: record.created_at,
        started_at: record.started_at,
        completed_at: record.completed_at,
    }
}

// ===========================================================================
// Result (§9)
// ===========================================================================

/// Result query use cases (§9.2).
pub trait ResultService: Send + Sync {
    /// Reads a result by id.
    fn get_result(&self, id: &ResultId) -> AppResult<DecompileResultDto>;
    /// Reads the result published by a task, when any.
    fn get_result_for_task(&self, task_id: &TaskId) -> AppResult<Option<DecompileResultDto>>;
}

/// Concrete result service.
pub struct ResultServiceImpl {
    results: Arc<dyn ResultRepository>,
}

impl ResultServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(results: Arc<dyn ResultRepository>) -> Self {
        Self { results }
    }
}

impl ResultService for ResultServiceImpl {
    fn get_result(&self, id: &ResultId) -> AppResult<DecompileResultDto> {
        let record = self
            .results
            .find(id)?
            .ok_or_else(|| not_found("result", id))?;
        Ok(to_result_dto(&record))
    }

    fn get_result_for_task(&self, task_id: &TaskId) -> AppResult<Option<DecompileResultDto>> {
        Ok(self
            .results
            .find_by_task(task_id)?
            .map(|r| to_result_dto(&r)))
    }
}

fn to_result_dto(record: &ResultRecord) -> DecompileResultDto {
    DecompileResultDto {
        id: record.id.clone(),
        task_id: record.task_id.clone(),
        status: record.status,
        class_count: record.class_count,
        successful_class_count: record.successful_class_count,
        partial_class_count: record.partial_class_count,
        failed_class_count: record.failed_class_count,
        artifact_ids: record.artifact_ids.clone(),
    }
}

// ===========================================================================
// Artifact (§10)
// ===========================================================================

/// Artifact query and read use cases (§10.2).
pub trait ArtifactService: Send + Sync {
    /// Reads artifact metadata.
    fn get_artifact(&self, id: &ArtifactId) -> AppResult<ArtifactDto>;
    /// Lists artifacts of a result.
    fn list_artifacts(
        &self,
        result_id: &ResultId,
        page: PageRequest,
    ) -> AppResult<Page<ArtifactDto>>;
    /// Reads artifact content through the storage port (§10.5).
    fn read_artifact(&self, id: &ArtifactId) -> AppResult<Vec<u8>>;
}

/// Concrete artifact service.
pub struct ArtifactServiceImpl {
    artifacts: Arc<dyn ArtifactRepository>,
    storage: Arc<dyn ArtifactStorageReader>,
}

impl ArtifactServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(
        artifacts: Arc<dyn ArtifactRepository>,
        storage: Arc<dyn ArtifactStorageReader>,
    ) -> Self {
        Self { artifacts, storage }
    }
}

impl ArtifactService for ArtifactServiceImpl {
    fn get_artifact(&self, id: &ArtifactId) -> AppResult<ArtifactDto> {
        let record = self
            .artifacts
            .find(id)?
            .ok_or_else(|| not_found("artifact", id))?;
        Ok(to_artifact_dto(&record))
    }

    fn list_artifacts(
        &self,
        result_id: &ResultId,
        page: PageRequest,
    ) -> AppResult<Page<ArtifactDto>> {
        let records = self.artifacts.list_by_result(result_id, page)?;
        Ok(Page::new(
            records.items.iter().map(to_artifact_dto).collect(),
            records.total,
            PageRequest {
                offset: records.offset,
                limit: records.limit,
            },
        ))
    }

    fn read_artifact(&self, id: &ArtifactId) -> AppResult<Vec<u8>> {
        let record = self
            .artifacts
            .find(id)?
            .ok_or_else(|| not_found("artifact", id))?;
        self.storage.read(&record.storage_key)
    }
}

fn to_artifact_dto(record: &ArtifactRecord) -> ArtifactDto {
    ArtifactDto {
        id: record.id.clone(),
        result_id: record.result_id.clone(),
        kind: record.kind,
        media_type: record.media_type.clone(),
        size: record.size,
        content_hash: record.content_hash.clone(),
        created_at: record.created_at,
    }
}

// ===========================================================================
// Diagnostics (§11)
// ===========================================================================

/// Diagnostic query use cases (§11.2).
pub trait DiagnosticsService: Send + Sync {
    /// Queries diagnostics with a filter and pagination.
    fn list_diagnostics(&self, query: DiagnosticQuery) -> AppResult<Page<DiagnosticDto>>;
    /// Aggregates a severity summary, optionally scoped to a task.
    fn get_diagnostic_summary(&self, task_id: Option<TaskId>) -> AppResult<DiagnosticSummary>;
}

/// Concrete diagnostics service.
pub struct DiagnosticsServiceImpl {
    diagnostics: Arc<dyn DiagnosticRepository>,
}

impl DiagnosticsServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(diagnostics: Arc<dyn DiagnosticRepository>) -> Self {
        Self { diagnostics }
    }
}

impl DiagnosticsService for DiagnosticsServiceImpl {
    fn list_diagnostics(&self, query: DiagnosticQuery) -> AppResult<Page<DiagnosticDto>> {
        let records = self.diagnostics.query(&query)?;
        Ok(Page::new(
            records.items.iter().map(DiagnosticDto::from).collect(),
            records.total,
            PageRequest {
                offset: records.offset,
                limit: records.limit,
            },
        ))
    }

    fn get_diagnostic_summary(&self, task_id: Option<TaskId>) -> AppResult<DiagnosticSummary> {
        // Aggregate over every matching diagnostic; paging is unbounded here by
        // design (a summary must not drop records, §11.5).
        let mut summary = DiagnosticSummary::default();
        let mut offset = 0u64;
        loop {
            let page = self.diagnostics.query(&DiagnosticQuery {
                task_id: task_id.clone(),
                page: PageRequest { offset, limit: 500 },
                ..Default::default()
            })?;
            for record in &page.items {
                summary.observe(record.severity);
            }
            if !page.has_more {
                break;
            }
            offset = offset.saturating_add(page.items.len() as u64);
        }
        Ok(summary)
    }
}

// ===========================================================================
// Configuration (§12)
// ===========================================================================

/// Configuration query and update use cases (§12.2).
pub trait ConfigurationService: Send + Sync {
    /// Reads the current configuration.
    fn get_configuration(&self) -> AppResult<ApplicationConfig>;
    /// Validates a candidate configuration without persisting it.
    fn validate_configuration(&self, config: &ApplicationConfig) -> AppResult<()>;
    /// Validates then persists a configuration (§12.3).
    fn update_configuration(&self, config: ApplicationConfig) -> AppResult<()>;
}

/// Concrete configuration service.
pub struct ConfigurationServiceImpl {
    configuration: Arc<dyn ConfigurationRepository>,
}

impl ConfigurationServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(configuration: Arc<dyn ConfigurationRepository>) -> Self {
        Self { configuration }
    }
}

impl ConfigurationService for ConfigurationServiceImpl {
    fn get_configuration(&self) -> AppResult<ApplicationConfig> {
        self.configuration.get()
    }

    fn validate_configuration(&self, config: &ApplicationConfig) -> AppResult<()> {
        config
            .validate()
            .map_err(|error| ApplicationError::Validation {
                reason: error.to_string(),
            })
    }

    fn update_configuration(&self, config: ApplicationConfig) -> AppResult<()> {
        // Never persist an unvalidated configuration (§12.3).
        self.validate_configuration(&config)?;
        self.configuration.update(config)
    }
}
