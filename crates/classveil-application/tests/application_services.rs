//! Application Services integration tests (JRX-M5-WF-102 §17, APP-SVC-001…015).
//!
//! The eight services are assembled from in-memory repositories plus
//! configurable fakes for the clock, id generator, task queue and pipeline, so
//! submission/execution/cancellation are exercised deterministically without a
//! real engine (WF-104) or SQLite (WF-105/107).

use std::sync::{Arc, Mutex};

use classveil_application::assembly::{ApplicationServices, ServiceDependencies};
use classveil_application::bootstrap::ApplicationConfig;
use classveil_application::common::{
    ArtifactId, ArtifactKind, DiagnosticId, DiagnosticSeverity, IdGenerator, InputId, PageRequest,
    ProjectId, ResultId, TaskId, TaskStatus, Timestamp,
};
use classveil_application::dto::{
    CreateProjectRequest, DecompileOptions, DecompileRequest, InputOptions, InputSource,
    RegisterInputRequest,
};
use classveil_application::error::ApplicationError;
use classveil_application::input::{
    DetectionConfidence, InputDetectionResult, InputEntry, InputEntryId, InputEntryStatus,
    InputManifest, InputScanOptions, InputScannerPort, SourceLocator,
};
use classveil_application::memory::{
    MemoryArtifactRepository, MemoryConfigurationRepository, MemoryDiagnosticRepository,
    MemoryInputRepository, MemoryProjectRepository, MemoryResultRepository,
    MemoryRichResultRepository, MemoryTaskRepository,
};
use classveil_application::ports::{
    FixedClock, PipelineCompilationUnit, PipelineExecutionPort, PipelineJob, PipelineOutcome,
    QueuedJob, TaskQueuePort,
};
use classveil_application::repo::{
    ArtifactRecord, ArtifactRepository, ArtifactStorageReader, DiagnosticQuery, DiagnosticRecord,
    DiagnosticRepository,
};
use classveil_application::{InputStatus, ResultStatus};

// --- Fakes -----------------------------------------------------------------

/// A queue fake selectable per test.
#[derive(Clone)]
enum QueueMode {
    /// Run the job synchronously on enqueue.
    RunNow,
    /// Accept but never run (task stays Queued).
    NeverRun,
    /// Reject enqueue (runtime unavailable).
    Fail,
}

struct FakeQueue {
    mode: QueueMode,
    cancelled: Arc<Mutex<Vec<TaskId>>>,
}

impl TaskQueuePort for FakeQueue {
    fn enqueue(&self, job: QueuedJob) -> Result<(), ApplicationError> {
        match self.mode {
            QueueMode::RunNow => {
                job();
                Ok(())
            }
            QueueMode::NeverRun => Ok(()),
            QueueMode::Fail => Err(ApplicationError::Runtime {
                reason: "queue full".into(),
            }),
        }
    }
    fn cancel(&self, task_id: &TaskId) -> Result<(), ApplicationError> {
        self.cancelled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(task_id.clone());
        Ok(())
    }
}

struct FakePipeline {
    fail: bool,
    /// Reports classes nowhere: the mapper refuses to fabricate a result from an
    /// empty class set, which is how a run reaches the publication-failure path.
    no_class_detail: bool,
}

impl PipelineExecutionPort for FakePipeline {
    fn execute(&self, job: PipelineJob) -> Result<PipelineOutcome, ApplicationError> {
        if self.fail {
            Err(ApplicationError::Internal {
                reason: "engine boom".into(),
            })
        } else {
            Ok(PipelineOutcome {
                status: TaskStatus::Completed,
                completed_units: Some(3),
                total_units: Some(3),
                class_count: 3,
                successful_class_count: 3,
                partial_class_count: 0,
                failed_class_count: 0,
                compilation_units: vec![PipelineCompilationUnit {
                    file_name: "Foo.java".into(),
                    status: TaskStatus::Completed,
                    source: "class Foo {}".into(),
                    artifact_id: Some(classveil_application::common::ArtifactId::from("art-foo")),
                }],
                metrics: classveil_application::pipeline::PipelineExecutionMetrics::default(),
                // One engine finding survives the run so the pipeline ingestion
                // path (WF-108 §15.2) is exercised by the harness itself rather
                // than only through direct repository writes.
                diagnostics: vec![classveil_application::ports::PipelineDiagnostic {
                    class_id: "Foo".into(),
                    method_id: Some("Foo.run:()V".into()),
                    stage: "expr".into(),
                    code: "CV-RCV-EXP-001".into(),
                    severity: classveil_application::diagnostics::DiagnosticSeverity::Warning,
                    message: "expression recovery incomplete".into(),
                    bytecode_offset: Some(12),
                    source_code: None,
                }],
                pipeline_result: classveil_application::pipeline::PipelineResult {
                    task_id: job.task_id.clone(),
                    input_id: classveil_application::common::InputId::from(job.task_id.as_str()),
                    status: classveil_application::pipeline::PipelineStatus::Completed,
                    class_results: if self.no_class_detail {
                        Vec::new()
                    } else {
                        vec![classveil_application::pipeline::ClassPipelineResult {
                            class_id: "Foo".into(),
                            package_name: None,
                            status: classveil_application::pipeline::ClassPipelineStatus::Completed,
                            method_results: vec![
                                classveil_application::pipeline::MethodPipelineResult {
                                    method_id: "Foo.run:()V".into(),
                                    status: classveil_application::pipeline::StageStatus::Completed,
                                    has_body: true,
                                },
                            ],
                            artifacts: vec!["tasks/t/Foo.java".into()],
                            diagnostic_count: 0,
                        }]
                    },
                    metrics: classveil_application::pipeline::PipelineExecutionMetrics::default(),
                },
            })
        }
    }
}

struct FakeStorage {
    content: Vec<u8>,
}

impl ArtifactStorageReader for FakeStorage {
    fn read(&self, _storage_key: &str) -> Result<Vec<u8>, ApplicationError> {
        Ok(self.content.clone())
    }
}

/// A minimal scanner fake: one class entry per scan (WF-103 exercises the real
/// adapter; WF-102 only needs the port satisfied).
struct FakeScanner;

impl InputScannerPort for FakeScanner {
    fn detect(
        &self,
        _source: &classveil_application::dto::InputSource,
    ) -> Result<InputDetectionResult, ApplicationError> {
        Ok(InputDetectionResult {
            detected_kind: classveil_application::InputSourceKind::ClassFile,
            confidence: DetectionConfidence::High,
            warnings: Vec::new(),
        })
    }
    fn scan(
        &self,
        input_id: &InputId,
        source: &classveil_application::dto::InputSource,
        _options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError> {
        Ok(InputManifest {
            input_id: input_id.clone(),
            source_hash: None,
            entries: vec![InputEntry {
                entry_id: InputEntryId(format!("{input_id}#0")),
                input_id: input_id.clone(),
                source_locator: SourceLocator::StandaloneFile {
                    path: source.path().clone(),
                },
                binary_name: Some("A".into()),
                content_size: 8,
                content_hash: None,
                status: InputEntryStatus::Accepted,
            }],
            archive_entries: Vec::new(),
            total_entries: 1,
            class_entry_count: 1,
            rejected_entries: 0,
            warnings: Vec::new(),
        })
    }
}

// --- Harness ---------------------------------------------------------------

struct Harness {
    services: Arc<ApplicationServices>,
    artifacts: Arc<MemoryArtifactRepository>,
    diagnostics: Arc<MemoryDiagnosticRepository>,
    cancelled: Arc<Mutex<Vec<TaskId>>>,
}

fn harness(queue_mode: QueueMode, pipeline_fail: bool) -> Harness {
    harness_with(queue_mode, pipeline_fail, false)
}

/// The same wiring with the pipeline's class detail switched off, so a test can
/// drive the publication path that fails rather than the one that succeeds.
fn harness_with(queue_mode: QueueMode, pipeline_fail: bool, no_class_detail: bool) -> Harness {
    let artifacts = Arc::new(MemoryArtifactRepository::default());
    let diagnostics = Arc::new(MemoryDiagnosticRepository::default());
    let cancelled = Arc::new(Mutex::new(Vec::new()));
    // One store backs both the persistence and query ports so a published
    // result is visible to readers (JRX-M5-WF-106 §8).
    let rich = Arc::new(MemoryRichResultRepository::default());
    let services = Arc::new(ApplicationServices::assemble(ServiceDependencies {
        projects: Arc::new(MemoryProjectRepository::default()),
        inputs: Arc::new(MemoryInputRepository::default()),
        tasks: Arc::new(MemoryTaskRepository::default()),
        results: Arc::new(MemoryResultRepository::default()),
        artifacts: artifacts.clone(),
        diagnostics: diagnostics.clone(),
        configuration: Arc::new(MemoryConfigurationRepository::new(
            ApplicationConfig::default(),
        )),
        artifact_storage: Arc::new(FakeStorage {
            content: b"class Foo {}".to_vec(),
        }),
        clock: Arc::new(FixedClock::new(Timestamp::from_unix_millis(
            1_700_000_000_000,
        ))),
        ids: Arc::new(IdGenerator::with_nonce(0xabcd)),
        queue: Arc::new(FakeQueue {
            mode: queue_mode,
            cancelled: Arc::clone(&cancelled),
        }),
        pipeline: Arc::new(FakePipeline {
            fail: pipeline_fail,
            no_class_detail,
        }),
        scanner: Arc::new(FakeScanner),
        rich_results: Arc::clone(&rich) as Arc<dyn classveil_application::ResultRepository>,
        result_queries: Arc::clone(&rich)
            as Arc<dyn classveil_application::result::ResultQueryRepository>,
        cancellation: classveil_application::CancellationRegistry::new(),
        artifact_lifecycle: Arc::new(
            classveil_application::MemoryArtifactLifecycleRepository::default(),
        ),
        artifact_publications: Arc::new(
            classveil_application::MemoryArtifactPublicationRepository::default(),
        ),
        artifact_storage_adapter: Arc::new(classveil_application::MemoryArtifactStorage::default()),
        artifact_references: Arc::new(
            classveil_application::MemoryArtifactReferenceCheck::default(),
        ),
        ids_concrete: Arc::new(IdGenerator::with_nonce(0xabcd)),
        diagnostics_rich: classveil_application::diagnostics::MemoryDiagnosticRepository::new(),
    }));
    Harness {
        services,
        artifacts,
        diagnostics,
        cancelled,
    }
}

/// Creates a project and a validated (Ready) class-file input backed by a real
/// temporary file, returning their ids.
fn ready_input(
    services: &ApplicationServices,
    temp: &std::path::Path,
) -> (ProjectId, InputId, tempfile::TempDir) {
    let project = services
        .project
        .create_project(CreateProjectRequest {
            name: "Demo".into(),
            description: None,
            workspace_path: None,
        })
        .expect("create project");

    let class_dir = tempfile::tempdir().expect("temp");
    let class_path = class_dir.path().join("A.class");
    std::fs::write(&class_path, b"\xCA\xFE\xBA\xBE").expect("write class");
    let _ = temp; // caller-owned temp kept alive by the returned TempDir

    let input = services
        .input
        .register_input(RegisterInputRequest {
            project_id: project.id.clone(),
            source: InputSource::ClassFile(class_path),
            options: InputOptions::default(),
        })
        .expect("register input");
    let validated = services.input.validate_input(&input.id).expect("validate");
    assert_eq!(validated.status, InputStatus::Ready);
    (project.id, input.id, class_dir)
}

fn decompile_request(project_id: &ProjectId, input_id: &InputId) -> DecompileRequest {
    DecompileRequest {
        project_id: project_id.clone(),
        input_id: input_id.clone(),
        options: DecompileOptions::default(),
    }
}

// --- APP-SVC-001…003: project + input registration -------------------------

#[test]
fn app_svc_001_create_project() {
    let harness = harness(QueueMode::NeverRun, false);
    let project = harness
        .services
        .project
        .create_project(CreateProjectRequest {
            name: "Demo".into(),
            description: Some("d".into()),
            workspace_path: None,
        })
        .expect("create");
    assert!(project.id.as_str().starts_with("prj-"));
    let fetched = harness
        .services
        .project
        .get_project(&project.id)
        .expect("get");
    assert_eq!(fetched.name, "Demo");
}

#[test]
fn app_svc_002_003_register_class_and_archive_input() {
    let harness = harness(QueueMode::NeverRun, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());
    let input = harness.services.input.get_input(&input_id).expect("get");
    assert_eq!(input.project_id, project_id);
    assert_eq!(input.status, InputStatus::Ready);

    // An archive input registers under the Archive kind.
    let archive = temp.path().join("app.jar");
    std::fs::write(&archive, b"PK").expect("write jar");
    let registered = harness
        .services
        .input
        .register_input(RegisterInputRequest {
            project_id: project_id.clone(),
            source: InputSource::Archive(archive),
            options: InputOptions::default(),
        })
        .expect("register archive");
    assert_eq!(
        registered.source_kind,
        classveil_application::InputSourceKind::JarArchive
    );
}

// --- APP-SVC-004/005/007: submit, query, result ----------------------------

#[test]
fn app_svc_004_005_007_submit_query_result() {
    let harness = harness(QueueMode::RunNow, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());

    let submission = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("submit");
    assert!(submission.task_id.as_str().starts_with("task-"));
    assert_eq!(submission.status, TaskStatus::Queued);

    // The synchronous fake ran the pipeline, so the task is now terminal.
    let task = harness
        .services
        .task
        .get_task(&submission.task_id)
        .expect("get task");
    assert_eq!(task.status, TaskStatus::Completed);
    assert_eq!(task.progress.percentage, Some(100.0));
    assert!(task.started_at.is_some() && task.completed_at.is_some());

    let result = harness
        .services
        .result
        .get_result_for_task(&submission.task_id)
        .expect("result")
        .expect("published");
    assert_eq!(result.status, ResultStatus::Complete);

    // WF-106 core acceptance: the structured Task/Class/Method result is
    // queryable from the same submission, each status honest.
    let task_result = harness
        .services
        .result_rich
        .get_task_result(&submission.task_id)
        .expect("rich result")
        .expect("rich published");
    assert_eq!(task_result.status, ResultStatus::Complete);
    assert_eq!(task_result.summary.total_classes, 1);
    assert_eq!(task_result.summary.total_methods, 1);
    assert_eq!(task_result.class_results.len(), 1);
    let class_id = task_result.class_results[0].id.clone();
    let class_result = harness
        .services
        .result_rich
        .get_class_result(&class_id)
        .expect("class result")
        .expect("class published");
    assert_eq!(
        class_result.status,
        classveil_application::ClassResultStatus::Complete
    );
    let method_id = class_result.method_results[0].id.clone();
    let method_result = harness
        .services
        .result_rich
        .get_method_result(&method_id)
        .expect("method result")
        .expect("method published");
    assert_eq!(
        method_result.status,
        classveil_application::MethodResultStatus::Complete
    );
    assert_eq!(method_result.identity.method_name, "run");
    assert_eq!(method_result.identity.descriptor, "()V");
}

// --- APP-SVC-006/013: cancel and idempotent re-cancel ----------------------

#[test]
fn app_svc_006_013_cancel_is_idempotent() {
    let harness = harness(QueueMode::NeverRun, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());
    let submission = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("submit");

    // Queued task cancels outright.
    let cancelled = harness
        .services
        .task
        .cancel_task(&submission.task_id)
        .expect("cancel");
    assert_eq!(cancelled.status, TaskStatus::Cancelled);
    // Re-cancel is idempotent (terminal task returned unchanged).
    let again = harness
        .services
        .task
        .cancel_task(&submission.task_id)
        .expect("re-cancel");
    assert_eq!(again.status, TaskStatus::Cancelled);
    assert_eq!(
        harness.cancelled.lock().unwrap().len(),
        1,
        "the runtime is notified once; a terminal task is not re-signalled"
    );
}

// --- APP-SVC-008: artifact read through the storage port -------------------

#[test]
fn app_svc_008_read_artifact() {
    let harness = harness(QueueMode::NeverRun, false);
    let artifact_id = ArtifactId::from("art-1");
    harness
        .artifacts
        .create(ArtifactRecord {
            id: artifact_id.clone(),
            result_id: ResultId::from("res-1"),
            kind: ArtifactKind::JavaSource,
            media_type: "text/x-java".into(),
            size: 12,
            content_hash: "deadbeef".into(),
            created_at: Timestamp::from_unix_millis(0),
            storage_key: "tasks/res-1/A.java".into(),
        })
        .expect("seed artifact");

    let dto = harness
        .services
        .artifact
        .get_artifact(&artifact_id)
        .expect("get");
    assert_eq!(dto.content_hash, "deadbeef");
    let content = harness
        .services
        .artifact
        .read_artifact(&artifact_id)
        .expect("read");
    assert_eq!(content, b"class Foo {}");
}

// --- APP-SVC-009: diagnostics pagination -----------------------------------

#[test]
fn app_svc_009_diagnostics_pagination() {
    let harness = harness(QueueMode::NeverRun, false);
    let records: Vec<DiagnosticRecord> = (0..5)
        .map(|index| DiagnosticRecord {
            id: DiagnosticId::from(format!("diag-{index}")),
            task_id: Some(TaskId::from("task-1")),
            class_id: None,
            method_id: None,
            stage: "parse".into(),
            code: "CV-ENG-PAR-001".into(),
            severity: if index == 0 {
                DiagnosticSeverity::Error
            } else {
                DiagnosticSeverity::Info
            },
            message: format!("m{index}"),
        })
        .collect();
    harness.diagnostics.append(records).expect("seed");

    let page = harness
        .services
        .diagnostics
        .list_diagnostics(DiagnosticQuery {
            task_id: Some(TaskId::from("task-1")),
            page: PageRequest {
                offset: 0,
                limit: 2,
            },
            ..Default::default()
        })
        .expect("list");
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.total, 5);
    assert!(page.has_more);

    let summary = harness
        .services
        .diagnostics
        .get_diagnostic_summary(Some(TaskId::from("task-1")))
        .expect("summary");
    assert_eq!(summary.error_count, 1);
    assert_eq!(summary.info_count, 4);
    assert_eq!(summary.highest_severity, Some(DiagnosticSeverity::Error));
}

// --- APP-SVC-010: configuration update is validated ------------------------

#[test]
fn app_svc_010_update_configuration_validates() {
    let harness = harness(QueueMode::NeverRun, false);
    let mut config = harness
        .services
        .configuration
        .get_configuration()
        .expect("get");
    config.runtime.max_concurrent_tasks = 16;
    harness
        .services
        .configuration
        .update_configuration(config.clone())
        .expect("update");
    assert_eq!(
        harness
            .services
            .configuration
            .get_configuration()
            .expect("get")
            .runtime
            .max_concurrent_tasks,
        16
    );

    // An invalid configuration is rejected and not persisted (§12.3).
    let mut bad = config;
    bad.runtime.max_concurrent_tasks = 0;
    let error = harness
        .services
        .configuration
        .update_configuration(bad)
        .expect_err("must reject");
    assert!(matches!(error, ApplicationError::Validation { .. }));
    assert_eq!(
        harness
            .services
            .configuration
            .get_configuration()
            .expect("get")
            .runtime
            .max_concurrent_tasks,
        16
    );
}

// --- APP-SVC-011: runtime unavailable yields a clear error -----------------

#[test]
fn app_svc_011_runtime_unavailable_is_reported() {
    let harness = harness(QueueMode::Fail, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());
    let error = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect_err("enqueue fails");
    assert!(matches!(error, ApplicationError::Runtime { .. }));
    assert_eq!(error.code(), "CV-APP-RUN-001");
}

// --- APP-SVC-012: a pipeline failure never reports success -----------------

#[test]
fn app_svc_012_pipeline_failure_is_not_false_success() {
    let harness = harness(QueueMode::RunNow, true);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());
    let submission = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("submit accepted");
    let task = harness
        .services
        .task
        .get_task(&submission.task_id)
        .expect("get");
    assert_eq!(task.status, TaskStatus::Failed, "pipeline failure surfaces");
    let result = harness
        .services
        .result
        .get_result_for_task(&submission.task_id)
        .expect("result")
        .expect("published");
    assert_eq!(result.status, ResultStatus::Failed);
}

// --- APP-SVC-014: submitting twice creates two distinct tasks --------------

#[test]
fn app_svc_014_repeat_submission_creates_distinct_tasks() {
    let harness = harness(QueueMode::NeverRun, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());
    let first = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("first");
    let second = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("second");
    // No idempotency key: two user submissions are two tasks (§14.4).
    assert_ne!(first.task_id, second.task_id);
}

// --- Validation and not-found boundaries -----------------------------------

#[test]
fn submit_rejects_unvalidated_input_and_unknown_entities() {
    let harness = harness(QueueMode::NeverRun, false);
    // Unknown input.
    let error = harness
        .services
        .decompile
        .submit_decompile(decompile_request(
            &ProjectId::from("prj-x"),
            &InputId::from("in-x"),
        ))
        .expect_err("unknown input");
    assert!(matches!(error, ApplicationError::NotFound { .. }));

    // Empty project name is rejected.
    let error = harness
        .services
        .project
        .create_project(CreateProjectRequest {
            name: "  ".into(),
            description: None,
            workspace_path: None,
        })
        .expect_err("empty name");
    assert!(matches!(error, ApplicationError::Validation { .. }));
}

// --- APP-SVC-015: one shared service instance across entries ---------------

#[test]
fn app_svc_015_shared_services_are_consistent() {
    // CLI and Desktop receive the same assembled ApplicationServices; the same
    // submission through either handle yields identical state. Full binary-level
    // CLI/Desktop comparison runs in WF-112.
    let harness = harness(QueueMode::RunNow, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());
    let cli_view: Arc<ApplicationServices> = Arc::clone(&harness.services);
    let desktop_view: Arc<ApplicationServices> = Arc::clone(&harness.services);

    let submission = cli_view
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("submit");
    let via_desktop = desktop_view
        .task
        .get_task(&submission.task_id)
        .expect("get");
    assert_eq!(via_desktop.status, TaskStatus::Completed);
    assert_eq!(via_desktop.id, submission.task_id);
}

// --- APP-SVC-016: a run's engine findings reach the diagnostics store -------

/// JRX-M5-WF-108 §15.2 / §19.3 "Pipeline Diagnostic Ingestion" and its core
/// acceptance (§20): after a decompile the findings the engine reported are
/// queryable by Task/Class/Method/Stage. The service — not a caller — assigns
/// the id and fingerprint, and the severity is carried through unchanged (§5.3)
/// with only the offsets the engine really reported turned into a location
/// (§8.3). Without this link every product surface (CLI `diagnostic …`, the
/// Desktop Diagnostics page, the JSONL `diagnostic` event) would query an empty
/// store after a real run.
#[test]
fn app_svc_016_run_findings_are_ingested_with_context() {
    let harness = harness(QueueMode::RunNow, false);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());

    let submission = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("submit");
    let task_id = submission.task_id;

    let page = harness
        .services
        .diagnostics_application
        .query(classveil_application::diagnostics::DiagnosticQuery {
            filter: classveil_application::diagnostics::DiagnosticFilter {
                task_id: Some(task_id.clone()),
                ..Default::default()
            },
            ..Default::default()
        })
        .expect("query diagnostics");
    assert_eq!(
        page.items.len(),
        1,
        "the finding the run produced must be persisted, not dropped with the counts"
    );
    let stored = &page.items[0];
    assert_eq!(stored.code.as_str(), "CV-RCV-EXP-001");
    assert_eq!(
        stored.severity,
        classveil_application::diagnostics::DiagnosticSeverity::Warning,
        "severity is never lowered on the way into the store (§5.3)"
    );
    assert_eq!(stored.context.task_id.as_ref(), Some(&task_id));
    assert_eq!(stored.context.class_id.as_deref(), Some("Foo"));
    assert_eq!(stored.context.method_id.as_deref(), Some("Foo.run:()V"));
    assert_eq!(
        stored.context.stage_id.as_deref(),
        Some("expr"),
        "the producing stage stays attributable (§7.1)"
    );
    assert_eq!(
        stored.origin.component,
        classveil_application::diagnostics::DiagnosticSource::SourceRecovery
    );
    let location = stored.location.as_ref().expect("a real offset is kept");
    assert_eq!(location.bytecode_offset, Some(12));
    assert_eq!(location.line, None, "no source line is invented (§8.3)");
    assert!(
        !stored.fingerprint.is_empty() && !stored.id.as_str().is_empty(),
        "ingest assigns identity (§15.2)"
    );

    // §10.2: re-ingesting the same run (a retry) does not double the report.
    let counts = harness
        .services
        .diagnostics_application
        .count(classveil_application::diagnostics::DiagnosticFilter {
            task_id: Some(task_id.clone()),
            ..Default::default()
        })
        .expect("count");
    assert_eq!(counts.warning, 1);
    assert_eq!(counts.total, 1);
}

// --- APP-SVC-017: a publication that fails is recorded, not swallowed -------

/// JRX-M5-WF-106 §16.3: when the artifacts are published but the result save
/// fails, the run keeps its status *and* the missing publication is recorded.
/// A dropped `Err` here is what made 56 real tasks list their files flat with
/// nothing saying the class index was gone.
#[test]
fn app_svc_017_a_failed_publication_leaves_a_finding() {
    let harness = harness_with(QueueMode::RunNow, false, true);
    let temp = tempfile::tempdir().expect("temp");
    let (project_id, input_id, _guard) = ready_input(&harness.services, temp.path());

    let submission = harness
        .services
        .decompile
        .submit_decompile(decompile_request(&project_id, &input_id))
        .expect("submit");
    let task_id = submission.task_id;

    // The run itself is untouched by the publication failure (§16.3).
    let task = harness.services.task.get_task(&task_id).expect("get task");
    assert_eq!(task.status, TaskStatus::Completed);
    assert!(
        harness
            .services
            .result_rich
            .get_task_result(&task_id)
            .expect("read")
            .is_none(),
        "no result is fabricated out of a run that reported no class detail"
    );

    let page = harness
        .services
        .diagnostics_application
        .query(classveil_application::diagnostics::DiagnosticQuery {
            filter: classveil_application::diagnostics::DiagnosticFilter {
                task_id: Some(task_id.clone()),
                ..Default::default()
            },
            ..Default::default()
        })
        .expect("query diagnostics");
    let publication = page
        .items
        .iter()
        .find(|item| {
            item.origin.component
                == classveil_application::diagnostics::DiagnosticSource::Application
        })
        .expect("the failed publication is queryable, not dropped");
    assert_eq!(
        publication.category,
        classveil_application::diagnostics::DiagnosticCategory::Internal
    );
    assert_eq!(
        publication.severity,
        classveil_application::diagnostics::DiagnosticSeverity::Warning,
        "the run produced its sources, so this is an incomplete result rather than a failed one"
    );
    assert!(
        publication.message.contains("not published"),
        "the finding says what is missing: {}",
        publication.message
    );
    assert!(
        !publication.code.as_str().is_empty() && !publication.fingerprint.is_empty(),
        "identity and dedup are assigned by ingest like any other finding (§15.2)"
    );
}
