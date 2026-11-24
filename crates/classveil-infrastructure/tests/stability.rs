//! Adapter-level stability scenarios (JRX-TECH-017 §18, JRX-TECH-020 §11.3,
//! M7-WF-02 ST-001 / ST-007 / ST-008 / ST-012).
//!
//! `classveil-application/tests/stability.rs` carries the ST sequence that the
//! application boundary can prove on its own. The four cases here need the real
//! infrastructure adapters — a ZIP/JAR reader, a SQLite handle and a filesystem
//! artifact store — and JRX-TECH-003 keeps `classveil-application` free of
//! `classveil-infrastructure` (Infrastructure depends on Application), so those
//! scenarios can only live on this side of the boundary.
//!
//! ST-003 (oversized method) and ST-004 (deep nesting) fixtures are shared with
//! the application suite through `tests/corpus/stability/`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use classveil_application::artifact::{
    ArtifactApplicationService, ArtifactLifecycleRepository, ArtifactPublicationRepository,
    ArtifactReferenceCheck, ArtifactStorage, DefaultArtifactApplicationService,
    MemoryArtifactLifecycleRepository, MemoryArtifactPublicationRepository,
    MemoryArtifactReferenceCheck,
};
use classveil_application::bootstrap::DatabasePort;
use classveil_application::cancellation::CancellationRegistry;
use classveil_application::common::{
    IdGenerator, InputId, PageRequest, ProjectId, TaskId, TaskStatus, Timestamp,
};
use classveil_application::dto::DecompileOptions;
use classveil_application::error::ApplicationError;
use classveil_application::input::{InputContentProviderPort, InputScannerPort};
use classveil_application::pipeline_engine::EnginePipeline;
use classveil_application::ports::{ClockPort, FixedClock, PipelineExecutionPort, PipelineJob};
use classveil_application::repo::{TaskRecord, TaskRepository};
use classveil_application::task::TaskType;
use classveil_infrastructure::artifact::FileArtifactStorage;
use classveil_infrastructure::database::SqliteDatabase;
use classveil_infrastructure::input::LocalInputAdapter;
use classveil_infrastructure::task::SqliteTaskRepository;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_class(relative: &str) -> PathBuf {
    repo_root().join("tests/corpus").join(relative)
}

/// A real pipeline over the local filesystem adapters.
fn pipeline(artifact_root: PathBuf) -> EnginePipeline {
    let adapter = Arc::new(LocalInputAdapter::new());
    let scanner: Arc<dyn InputScannerPort> = adapter.clone();
    let content: Arc<dyn InputContentProviderPort> = adapter;
    let storage: Arc<dyn ArtifactStorage> = Arc::new(FileArtifactStorage::new(artifact_root));
    let service: Arc<dyn ArtifactApplicationService> =
        Arc::new(DefaultArtifactApplicationService::new(
            Arc::new(MemoryArtifactLifecycleRepository::default())
                as Arc<dyn ArtifactLifecycleRepository>,
            Arc::new(MemoryArtifactPublicationRepository::default())
                as Arc<dyn ArtifactPublicationRepository>,
            storage,
            Arc::new(MemoryArtifactReferenceCheck::default()) as Arc<dyn ArtifactReferenceCheck>,
            Arc::new(IdGenerator::new()),
            Arc::new(FixedClock::new(Timestamp::from_unix_millis(0))) as Arc<dyn ClockPort>,
        ));
    EnginePipeline::new(scanner, content, service, CancellationRegistry::new())
}

fn job(task: &str, input_path: PathBuf) -> PipelineJob {
    PipelineJob {
        task_id: TaskId::from(task),
        input_path,
        options: DecompileOptions::default(),
    }
}

/// The stress archive: `$CLASSVEIL_STRESS_JAR` when it points at a readable file
/// (rt.jar on this machine), otherwise a synthetic archive the test packs itself.
/// The environment jar is never committed and never shipped (M7 plan Assumptions).
fn stress_jar(dir: &Path) -> (PathBuf, usize, &'static str) {
    if let Some(path) = std::env::var_os("CLASSVEIL_STRESS_JAR").map(PathBuf::from)
        && path.is_file()
    {
        return (path, 0, "environment jar");
    }
    let entries = 2_000;
    (synthetic_jar(dir, entries), entries, "synthetic jar")
}

/// Packs `entries` copies of real corpus classes into a stored (uncompressed)
/// archive. Stored entries keep the compression ratio near 1 so the synthetic
/// stress input cannot be rejected as a zip bomb — the boundary itself is the
/// subject of JRX-M7-WF-03, not of this test.
fn synthetic_jar(dir: &Path, entries: usize) -> PathBuf {
    const SEEDS: [&str; 6] = [
        "m3/java8/LoopFor.class",
        "m3/java8/LoopWhile.class",
        "m3/java8/LoopNested.class",
        "m3/java8/TryCatchBasic.class",
        "m3/java8/RecursiveFib.class",
        "m3/java8/SwitchForms.class",
    ];
    let path = dir.join("stress.jar");
    let file = std::fs::File::create(&path).expect("create stress jar");
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Stored)
        .large_file(false);
    for index in 0..entries {
        let bytes = std::fs::read(corpus_class(SEEDS[index % SEEDS.len()])).expect("read seed");
        let name = format!("com/stress/pkg/Cls{index:05}.class");
        zip.start_file(name, options).expect("start entry");
        zip.write_all(&bytes).expect("write entry");
    }
    zip.finish().expect("finish archive");
    path
}

// ST-001: large-archive stress. The whole archive flows through M1–M4; the run
// must complete with one unit per class entry, must not panic on any class and
// must keep the entry accounting coherent (§18.3 large input).
#[test]
fn st_001_large_archive_flows_through_the_pipeline() {
    let tmp = tempfile::tempdir().expect("temp");
    let (jar, expected_entries, origin) = stress_jar(tmp.path());
    let size = std::fs::metadata(&jar).expect("stat jar").len();
    let pipeline = pipeline(tmp.path().join("artifacts"));

    let started = Instant::now();
    let outcome = pipeline
        .execute(job("st-001", jar))
        .expect("stress archive runs");
    let elapsed = started.elapsed();

    let expected = if expected_entries == 0 {
        outcome.class_count
    } else {
        expected_entries as u64
    };
    assert_eq!(
        outcome.class_count, expected,
        "{origin}: every class entry must be processed"
    );
    assert_eq!(
        outcome.compilation_units.len() as u64,
        expected,
        "{origin}: one unit per class, none dropped"
    );
    assert_eq!(
        outcome.failed_class_count, 0,
        "{origin}: no class hard-failed"
    );
    assert!(
        elapsed < Duration::from_secs(1_200),
        "{origin} of {size} B took {elapsed:?}"
    );
    println!(
        "ST-001 {origin}: {expected} classes, {size} B archive, {elapsed:?} \
         ({:.2} ms/class)",
        elapsed.as_secs_f64() * 1000.0 / expected as f64
    );
}

// ST-007: concurrent task writers against one SQLite file. Eight workers each
// hold their OWN connection (a shared handle would serialise them behind a
// mutex and prove nothing), so real write contention and SQLITE_BUSY pressure
// arise; `busy_timeout` must absorb them so no worker sees an unhandled error.
#[test]
fn st_007_concurrent_task_writers_survive_lock_contention() {
    const WORKERS: usize = 8;
    const PER_WORKER: usize = 40;

    let tmp = tempfile::tempdir().expect("temp");
    let db_path = tmp.path().join("tasks.sqlite");
    let busy_timeout_ms = 5_000;

    // Migrate once, then every worker opens its own handle on the same file.
    let setup = SqliteDatabase::open(&db_path, busy_timeout_ms).expect("open database");
    setup.migrate().expect("migrate to v6");
    drop(setup);

    let mut workers = Vec::new();
    for worker in 0..WORKERS {
        let path = db_path.clone();
        let handle = std::thread::spawn(move || {
            let database = Arc::new(SqliteDatabase::open(&path, busy_timeout_ms).expect("open"));
            let repository = SqliteTaskRepository::new(database);
            let mut failures = Vec::new();
            for index in 0..PER_WORKER {
                let id = format!("task-w{worker}-s{index}");
                let record = task_record(&id);
                if let Err(error) = repository.create(record.clone()) {
                    failures.push(format!("create {id}: {error}"));
                    continue;
                }
                // Optimistic locking means the caller must update against the
                // persisted version, so read the row back first (§WF-105 §7.2).
                let mut stored = match repository.find(&TaskId::from(id.as_str())) {
                    Ok(Some(record)) => record,
                    Ok(None) => {
                        failures.push(format!("find {id}: row missing"));
                        continue;
                    }
                    Err(error) => {
                        failures.push(format!("find {id}: {error}"));
                        continue;
                    }
                };
                stored.status = TaskStatus::Running;
                stored.started_at = Some(Timestamp::from_unix_millis(2_000));
                if let Err(error) = repository.update(stored) {
                    failures.push(format!("update {id}: {error}"));
                }
            }
            failures
        });
        workers.push(handle);
    }

    let mut all_failures = Vec::new();
    for worker in workers {
        all_failures.extend(worker.join().expect("worker converges"));
    }

    assert!(
        all_failures.is_empty(),
        "busy_timeout must absorb contention, first failures: {:?} ({} total)",
        all_failures.iter().take(5).collect::<Vec<_>>(),
        all_failures.len()
    );

    let verification = SqliteDatabase::open(&db_path, busy_timeout_ms).expect("reopen");
    let repository = SqliteTaskRepository::new(Arc::new(verification));
    let page = repository
        .list_by_project(&ProjectId::from("prj-st-007"), PageRequest::first(500))
        .expect("list");
    assert_eq!(
        page.total,
        (WORKERS * PER_WORKER) as u64,
        "every concurrent write landed"
    );
    assert_eq!(
        page.items.len(),
        page.total as usize,
        "one page holds them all"
    );
    assert!(!page.has_more, "the page is complete");
    // A concurrent update must have persisted, not just the insert.
    let running = page
        .items
        .iter()
        .filter(|record| record.status == TaskStatus::Running)
        .count();
    assert_eq!(
        running,
        WORKERS * PER_WORKER,
        "no concurrent update was lost"
    );
}

fn task_record(id: &str) -> TaskRecord {
    TaskRecord {
        id: TaskId::from(id),
        project_id: ProjectId::from("prj-st-007"),
        input_id: InputId::from("in-st-007"),
        status: TaskStatus::Queued,
        progress: Default::default(),
        options: Default::default(),
        task_type: TaskType::DecompileClass,
        pipeline_version: "1.0.0".into(),
        failure: None,
        version: 0,
        created_at: Timestamp::from_unix_millis(1_000),
        started_at: None,
        completed_at: None,
    }
}

// ST-008: an unwritable artifact root. Publication touches the disk for real, so
// a read-only store must surface as a structured storage error and never as a
// panic or as a success that quietly loses the source (§3.7 No False Pass).
#[test]
fn st_008_unwritable_artifact_store_surfaces_an_error() {
    let tmp = tempfile::tempdir().expect("temp");
    let store = tmp.path().join("artifacts");
    std::fs::create_dir_all(&store).expect("mkdir store");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o500))
            .expect("chmod store to r-x");
        // Running as root (CI containers) defeats the mode bit; confirm the
        // store really is unwritable before claiming the scenario ran.
        let probe = store.join("probe");
        if std::fs::write(&probe, b"x").is_ok() {
            let _ = std::fs::remove_file(&probe);
            std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700))
                .expect("restore store permissions");
            eprintln!("ST-008 skipped: the process can still write into a 0500 directory");
            return;
        }
    }
    #[cfg(not(unix))]
    {
        // A regular file where a directory is required fails every write, which
        // is the same code path in the store adapter.
        std::fs::remove_dir(&store).expect("remove dir");
        std::fs::write(&store, b"not a directory").expect("write blocker file");
    }

    let pipeline = pipeline(store.clone());
    let result = pipeline.execute(job("st-008", corpus_class("m3/java8/LoopFor.class")));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&store, std::fs::Permissions::from_mode(0o700));
    }

    let error = match result {
        Ok(outcome) => panic!(
            "an unwritable store reported success: {} units published nowhere",
            outcome.compilation_units.len()
        ),
        Err(error) => error,
    };
    // The adapter wraps the OS failure in the port variant it exposes for
    // staging preparation; what matters is that it is a structured error naming
    // the failing operation rather than a panic or a silent success.
    let description = format!("{error:?}");
    assert!(
        matches!(
            error,
            ApplicationError::PortFailed { .. } | ApplicationError::Storage { .. }
        ),
        "a disk write failure must map to a structured adapter error, got {description}"
    );
    assert!(
        description.contains("artifact.create_staging"),
        "the error must name the operation that could not be written: {description}"
    );
    assert!(
        description.contains("PermissionDenied") || description.contains("Permission denied"),
        "the underlying OS condition must be preserved, not flattened: {description}"
    );
}

// ST-012: the fallback path must be real. When no environment jar is configured
// the suite has to manufacture its own 2 000-class archive, and a configured but
// unreadable jar must produce a structured error instead of a panic or a silently
// empty run (GAP-3 closure condition).
#[test]
fn st_012_synthetic_archive_fallback_is_a_real_input() {
    let tmp = tempfile::tempdir().expect("temp");
    let jar = synthetic_jar(tmp.path(), 2_000);
    let size = std::fs::metadata(&jar).expect("stat jar").len();
    assert!(
        size > 100_000,
        "a 2 000-entry archive must not be trivially small"
    );

    let adapter = LocalInputAdapter::new();
    let started = Instant::now();
    let manifest = adapter
        .scan(
            &InputId::from("st-012"),
            &classveil_application::dto::InputSource::Archive(jar.clone()),
            &classveil_application::input::InputScanOptions::default(),
        )
        .expect("the fallback archive scans");
    let scanned = started.elapsed();

    assert_eq!(manifest.class_entry_count, 2_000, "every entry was seen");
    assert_eq!(manifest.entries.len(), 2_000, "every entry was accepted");
    assert_eq!(manifest.rejected_entries, 0);
    assert!(
        scanned < Duration::from_secs(30),
        "scanning a 2 000-entry archive took {scanned:?}"
    );

    // Entries are readable through the content provider, which is what makes the
    // fallback a usable stress input rather than a listing.
    let first = &manifest.entries[0];
    let bytes = adapter
        .read_entry(&first.source_locator, &Default::default())
        .expect("entry readable");
    assert_eq!(&bytes[..4], &[0xCA, 0xFE, 0xBA, 0xBE], "real class magic");

    // A missing archive is a structured error, never a panic.
    let missing = jar.with_file_name("does-not-exist.jar");
    let error = adapter
        .scan(
            &InputId::from("st-012-missing"),
            &classveil_application::dto::InputSource::Archive(missing),
            &classveil_application::input::InputScanOptions::default(),
        )
        .expect_err("a missing archive must not scan");
    assert!(
        matches!(
            error,
            ApplicationError::Storage { .. }
                | ApplicationError::NotFound { .. }
                | ApplicationError::Validation { .. }
        ),
        "the missing-archive path must map to a structured error, got {error:?}"
    );
}

/// Guards the fixture property the stress run depends on: 2 000 packed entries
/// must yield 2 000 distinct binary names, otherwise the batch would collapse
/// into duplicate class ids and ST-001 would prove nothing.
#[test]
fn st_012b_synthetic_archive_entries_stay_distinct() {
    let tmp = tempfile::tempdir().expect("temp");
    let jar = synthetic_jar(tmp.path(), 300);
    let adapter = LocalInputAdapter::new();
    let manifest = adapter
        .scan(
            &InputId::from("st-012b"),
            &classveil_application::dto::InputSource::Archive(jar),
            &classveil_application::input::InputScanOptions::default(),
        )
        .expect("scan");

    let names: std::collections::BTreeSet<String> = manifest
        .entries
        .iter()
        .map(|entry| entry.binary_name.clone().unwrap_or_default())
        .collect();
    assert_eq!(names.len(), 300, "every entry keeps its own class identity");
    assert!(
        manifest.entries.iter().all(|entry| entry.content_size > 0),
        "entries report a real size"
    );
}
