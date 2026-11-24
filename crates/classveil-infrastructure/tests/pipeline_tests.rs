//! Pipeline integration tests (JRX-M5-WF-104 §19.3, §19.5 PIPE-001…016).
//!
//! These drive the real `EnginePipeline` (M1–M4 engine adapter) over genuine
//! corpus `.class` files, asserting the key M5 acceptance condition (§21): a
//! real class flows through the whole pipeline and produces a traceable Java
//! source artifact plus diagnostics. Cancellation, failure isolation and
//! artifact-publication failure are exercised without mocks so a false pass
//! cannot slip through (JRX-M4-012 §3.7).

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use classveil_application::artifact::ArtifactStorage;
use classveil_application::artifact::{
    ArtifactApplicationService, ArtifactLifecycleRepository, ArtifactPublicationRepository,
    ArtifactReferenceCheck, ArtifactStatus, DefaultArtifactApplicationService,
    MemoryArtifactLifecycleRepository, MemoryArtifactPublicationRepository,
    MemoryArtifactReferenceCheck,
};
use classveil_application::cancellation::CancellationRegistry;
use classveil_application::common::{IdGenerator, TaskId, TaskStatus, Timestamp};
use classveil_application::dto::DecompileOptions;
use classveil_application::input::{InputContentProviderPort, InputScannerPort};
use classveil_application::pipeline_engine::{CancellationToken, EnginePipeline};
use classveil_application::ports::{ClockPort, FixedClock, PipelineExecutionPort, PipelineJob};
use classveil_infrastructure::artifact::FileArtifactStorage;
use classveil_infrastructure::input::LocalInputAdapter;

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/m3/java8")
}

fn corpus_class(name: &str) -> PathBuf {
    corpus_root().join(format!("{name}.class"))
}

/// Builds a real pipeline over a temp artifact root; returns it with the
/// artifact service so tests can read back what the engine published.
fn pipeline(artifact_root: PathBuf) -> (EnginePipeline, Arc<dyn ArtifactApplicationService>) {
    let adapter = Arc::new(LocalInputAdapter::new());
    let scanner: Arc<dyn InputScannerPort> = adapter.clone();
    let content: Arc<dyn InputContentProviderPort> = adapter;
    // A real filesystem store so an unwritable root fails publication (PIPE-012);
    // the lifecycle/publication/reference rows stay in memory for the adapter.
    let storage: Arc<dyn ArtifactStorage> =
        Arc::new(FileArtifactStorage::new(artifact_root)) as Arc<dyn ArtifactStorage>;
    let lifecycle: Arc<dyn ArtifactLifecycleRepository> =
        Arc::new(MemoryArtifactLifecycleRepository::default());
    let publications: Arc<dyn ArtifactPublicationRepository> =
        Arc::new(MemoryArtifactPublicationRepository::default());
    let references: Arc<dyn ArtifactReferenceCheck> =
        Arc::new(MemoryArtifactReferenceCheck::default());
    let ids = Arc::new(IdGenerator::new());
    let clock: Arc<dyn ClockPort> = Arc::new(FixedClock::new(Timestamp::from_unix_millis(0)));
    let service: Arc<dyn ArtifactApplicationService> =
        Arc::new(DefaultArtifactApplicationService::new(
            lifecycle,
            publications,
            storage,
            references,
            ids,
            clock,
        ));
    (
        EnginePipeline::new(
            scanner,
            content,
            Arc::clone(&service),
            CancellationRegistry::new(),
        ),
        service,
    )
}

fn job(task: &str, input_path: PathBuf) -> PipelineJob {
    PipelineJob {
        task_id: TaskId::from(task),
        input_path,
        options: DecompileOptions::default(),
    }
}

// PIPE-001: a single real class flows through M1–M4 and yields Java source
// published as an artifact, with a non-failed status (§21 acceptance).
#[test]
fn pipe_001_single_class_end_to_end_produces_source_artifact() {
    let tmp = tempfile::tempdir().expect("temp");
    let (pipeline, service) = pipeline(tmp.path().join("artifacts"));

    let outcome = pipeline
        .execute(job("task-1", corpus_class("LoopFor")))
        .expect("pipeline runs");

    assert!(
        matches!(
            outcome.status,
            TaskStatus::Completed | TaskStatus::CompletedWithWarnings | TaskStatus::Partial
        ),
        "a real class must not hard-fail the pipeline (got {:?})",
        outcome.status
    );
    assert_eq!(outcome.class_count, 1, "exactly one class processed");
    assert!(
        !outcome.compilation_units.is_empty(),
        "source was generated"
    );

    let unit = &outcome.compilation_units[0];
    assert!(
        unit.source.contains("class LoopFor"),
        "generated source names the class: {:?}",
        unit.source
    );
    // A loop class must recover its `while` structure (M4-D region materialization).
    assert!(unit.source.contains("while"), "control flow recovered");

    // The source was published as a real, task-scoped artifact through the
    // Artifact Application Service (traceable, §16.1, WF-107 §11).
    let artifact_id = unit.artifact_id.clone().expect("artifact published");
    let published = service
        .get(&artifact_id)
        .expect("get")
        .expect("artifact row exists");
    assert_eq!(
        published.status,
        ArtifactStatus::Available,
        "artifact is available"
    );
    let mut reader = service.open(&artifact_id).expect("artifact readable");
    let mut written = Vec::new();
    reader.read_to_end(&mut written).expect("read artifact");
    assert_eq!(
        written,
        unit.source.as_bytes(),
        "published bytes match source"
    );
}

// PIPE-002 / PIPE-016: a directory (batch) of classes is processed with results
// isolated per class; every class yields its own compilation unit.
#[test]
fn pipe_002_multi_class_batch_isolates_results() {
    let tmp = tempfile::tempdir().expect("temp");
    let dir = tmp.path().join("classes");
    std::fs::create_dir_all(&dir).expect("mkdir");
    for name in ["LoopFor", "LoopWhile", "SwitchForms"] {
        std::fs::copy(corpus_class(name), dir.join(format!("{name}.class"))).expect("copy");
    }

    let (pipeline, _storage) = pipeline(tmp.path().join("artifacts"));
    let outcome = pipeline
        .execute(job("task-batch", dir))
        .expect("batch runs");

    assert_eq!(outcome.class_count, 3, "all three classes processed");
    assert_eq!(
        outcome.compilation_units.len(),
        3,
        "one compilation unit per class"
    );
    let names: Vec<&str> = outcome
        .compilation_units
        .iter()
        .map(|u| u.file_name.as_str())
        .collect();
    for expected in ["LoopFor.java", "LoopWhile.java", "SwitchForms.java"] {
        assert!(names.contains(&expected), "missing {expected} in {names:?}");
    }
}

// PIPE-010: a pre-cancelled token stops the run and is reported as Cancelled,
// never Failed (§10.4, §12.2).
#[test]
fn pipe_010_cancellation_is_not_failure() {
    let tmp = tempfile::tempdir().expect("temp");
    let (pipeline, _storage) = pipeline(tmp.path().join("artifacts"));

    let token = CancellationToken::new();
    token.cancel();
    let outcome = pipeline
        .execute_with_token(job("task-cancel", corpus_class("LoopFor")), token)
        .expect("cancellation is a structured outcome, not an error");

    assert_eq!(outcome.status, TaskStatus::Cancelled);
    assert!(
        outcome.compilation_units.is_empty(),
        "a cancelled run publishes nothing"
    );
}

// PIPE-012: when artifact publication fails, the pipeline surfaces an error
// rather than reporting a false success (§3.7 No False Pass).
#[test]
fn pipe_012_artifact_publication_failure_is_surfaced() {
    let tmp = tempfile::tempdir().expect("temp");
    // A regular file where the artifact root must go: any write under it fails.
    let blocker = tmp.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").expect("write blocker");

    let (pipeline, _storage) = pipeline(blocker.join("artifacts"));
    let result = pipeline.execute(job("task-pub", corpus_class("LoopFor")));
    assert!(
        result.is_err(),
        "an unwritable artifact store must fail the run, not fake success"
    );
}

// PIPE-004/§11.2: a non-class file mixed into a directory does not fail the
// whole batch; the valid class still recovers (failure isolation).
#[test]
fn pipe_004_invalid_entry_does_not_fail_the_batch() {
    let tmp = tempfile::tempdir().expect("temp");
    let dir = tmp.path().join("classes");
    std::fs::create_dir_all(&dir).expect("mkdir");
    std::fs::copy(corpus_class("LoopFor"), dir.join("LoopFor.class")).expect("copy");
    // A garbage `.class` that is not CAFEBABE; the scanner rejects it (§WF-103).
    std::fs::write(dir.join("Garbage.class"), b"not a class file").expect("write garbage");

    let (pipeline, _storage) = pipeline(tmp.path().join("artifacts"));
    let outcome = pipeline
        .execute(job("task-mixed", dir))
        .expect("mixed batch runs");

    assert_ne!(
        outcome.status,
        TaskStatus::Failed,
        "batch survives a bad entry"
    );
    assert!(
        outcome
            .compilation_units
            .iter()
            .any(|u| u.source.contains("class LoopFor")),
        "the valid class still produced source"
    );
}

// PIPE-013/§14: diagnostics and metrics are carried through the aggregation so
// the result stays traceable to what the engine observed.
#[test]
fn pipe_013_metrics_are_collected() {
    let tmp = tempfile::tempdir().expect("temp");
    let (pipeline, _storage) = pipeline(tmp.path().join("artifacts"));
    let outcome = pipeline
        .execute(job("task-metrics", corpus_class("LoopFor")))
        .expect("runs");

    assert_eq!(outcome.metrics.class_count, 1, "one class metric");
    assert!(outcome.metrics.method_count >= 1, "methods were processed");
    assert_eq!(
        outcome.total_units,
        Some(outcome.class_count),
        "progress units track class count"
    );
}

// The scanner must reject a path that does not exist as a structured error.
#[test]
fn missing_input_is_a_structured_error() {
    let tmp = tempfile::tempdir().expect("temp");
    let (pipeline, _storage) = pipeline(tmp.path().join("artifacts"));
    let missing = Path::new("/definitely/not/here.class").to_path_buf();
    let result = pipeline.execute(job("task-missing", missing));
    assert!(result.is_err(), "a missing input must not silently succeed");
}
