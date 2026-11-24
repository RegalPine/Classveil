//! Diagnostics integration tests (JRX-M5-WF-108 §19, DIA-005…018).
//!
//! The suite drives the real `DefaultDiagnosticApplicationService` against a
//! migrated in-memory SQLite (v5) plus a `tempfile`-backed
//! `FileArtifactStorage`, so batch inserts, filtered queries, stable
//! pagination, optimistic-lock status updates and the report→Artifact export
//! all run for real. Nothing is mocked: a swallowed persistence failure or a
//! fabricated location would fail here rather than in the field.

use std::io::Read;
use std::sync::Arc;

use classveil_application::artifact::{
    ArtifactApplicationService, ArtifactReferenceCheck, ArtifactRole, ArtifactStorage,
    ArtifactType, DefaultArtifactApplicationService, MemoryArtifactReferenceCheck,
};
use classveil_application::bootstrap::{ArtifactStoragePort, DatabasePort};
use classveil_application::common::{
    DiagnosticId, IdGenerator, MAX_PAGE_SIZE, PageRequest, TaskId, Timestamp,
};
use classveil_application::diagnostics::DiagnosticSeverity;
use classveil_application::diagnostics::{
    DefaultDiagnosticApplicationService, Diagnostic, DiagnosticCategory, DiagnosticCode,
    DiagnosticCodeRegistry, DiagnosticContext, DiagnosticExportFormat, DiagnosticExportRequest,
    DiagnosticFilter, DiagnosticIngestRequest, DiagnosticOrigin, DiagnosticQuery, DiagnosticSource,
    DiagnosticStatus, DiagnosticsApplicationService, UpdateDiagnosticStatusRequest,
};
use classveil_application::error::ApplicationError;
use classveil_application::ports::{ClockPort, FixedClock};
use classveil_infrastructure::artifact::{
    FileArtifactStorage, SqliteArtifactLifecycleRepository, SqliteArtifactPublicationRepository,
};
use classveil_infrastructure::database::SqliteDatabase;
use classveil_infrastructure::diagnostics::SqliteDiagnosticRepository;

// --- Fixtures --------------------------------------------------------------

struct Harness {
    service: DefaultDiagnosticApplicationService,
    artifacts: Arc<DefaultArtifactApplicationService>,
    database: Arc<SqliteDatabase>,
    _dir: tempfile::TempDir,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = Arc::new(SqliteDatabase::open_in_memory().expect("open db"));
        database.migrate().expect("migrate v5");
        let storage = Arc::new(FileArtifactStorage::new(dir.path().join("artifacts")));
        storage.prepare().expect("prepare storage");
        let lifecycle = Arc::new(SqliteArtifactLifecycleRepository::new(Arc::clone(
            &database,
        )));
        let publications = Arc::new(SqliteArtifactPublicationRepository::new(Arc::clone(
            &database,
        )));
        let references = Arc::new(MemoryArtifactReferenceCheck::default());
        let ids = Arc::new(IdGenerator::with_nonce(0xd1a0));
        let clock: Arc<dyn ClockPort> =
            Arc::new(FixedClock::new(Timestamp::from_unix_millis(1_000)));
        let artifacts: Arc<DefaultArtifactApplicationService> =
            Arc::new(DefaultArtifactApplicationService::new(
                lifecycle,
                publications,
                Arc::clone(&storage) as Arc<dyn ArtifactStorage>,
                Arc::clone(&references) as Arc<dyn ArtifactReferenceCheck>,
                Arc::clone(&ids),
                Arc::clone(&clock),
            ));
        let repository = Arc::new(SqliteDiagnosticRepository::new(Arc::clone(&database)));
        let service = DefaultDiagnosticApplicationService::new(
            repository,
            DiagnosticCodeRegistry::standard(),
            Arc::clone(&artifacts) as Arc<dyn ArtifactApplicationService>,
            ids,
            clock,
        );
        Self {
            service,
            artifacts,
            database,
            _dir: dir,
        }
    }
}

/// A finding shaped exactly as an adapter hands it to the service: no id and
/// no fingerprint, because the service assigns both on ingest (§15.2).
fn finding(
    task: &str,
    class: Option<&str>,
    method: Option<&str>,
    code: &str,
    severity: DiagnosticSeverity,
    message: &str,
) -> Diagnostic {
    Diagnostic {
        id: DiagnosticId::from(String::new()),
        code: DiagnosticCode::from(code),
        severity,
        category: DiagnosticCategory::ClassParsing,
        title: String::new(),
        message: message.to_string(),
        origin: DiagnosticOrigin::of(DiagnosticSource::ClassParser),
        context: DiagnosticContext {
            task_id: Some(TaskId::from(task)),
            class_id: class.map(str::to_string),
            method_id: method.map(str::to_string),
            ..DiagnosticContext::default()
        },
        location: None,
        evidence: Vec::new(),
        status: DiagnosticStatus::Active,
        fingerprint: String::new(),
        created_at: Timestamp::from_unix_millis(0),
        version: 0,
    }
}

fn task_filter(task: &str) -> DiagnosticFilter {
    DiagnosticFilter {
        task_id: Some(TaskId::from(task)),
        ..DiagnosticFilter::default()
    }
}

// --- DIA-005 / DIA-009: batch ingest and context association ---------------

#[test]
fn dia009_batch_ingest_persists_and_associates() {
    let harness = Harness::new();
    let result = harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![
            finding(
                "task-1",
                Some("Foo"),
                Some("run"),
                "CLASS-INVALID-MAGIC",
                DiagnosticSeverity::Warning,
                "magic off",
            ),
            finding(
                "task-1",
                Some("Foo"),
                Some("stop"),
                "CFG-IRREDUCIBLE",
                DiagnosticSeverity::Error,
                "irreducible",
            ),
        ]))
        .expect("ingest");
    assert_eq!(result.ingested, 2);
    assert_eq!(result.deduplicated, 0);
    // Context columns (task/class/method) are queryable after the round trip.
    let by_method = harness
        .service
        .query(DiagnosticQuery {
            filter: DiagnosticFilter {
                method_id: Some("run".into()),
                ..task_filter("task-1")
            },
            ..DiagnosticQuery::default()
        })
        .expect("query");
    assert_eq!(by_method.total, 1);
    assert_eq!(by_method.items[0].context.class_id.as_deref(), Some("Foo"));
}

// --- DIA-008: duplicate fingerprint collapses, distinct locations do not ----

#[test]
fn dia008_ingest_dedupes_by_fingerprint() {
    let harness = Harness::new();
    let first = harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![finding(
            "task-1",
            Some("Foo"),
            Some("run"),
            "CLASS-INVALID-MAGIC",
            DiagnosticSeverity::Warning,
            "same event",
        )]))
        .expect("first");
    assert_eq!(first.ingested, 1);
    // The identical event surfacing again collapses; a different method does
    // not, because the fingerprint carries the location (§10.2).
    let second = harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![
            finding(
                "task-1",
                Some("Foo"),
                Some("run"),
                "CLASS-INVALID-MAGIC",
                DiagnosticSeverity::Warning,
                "same event",
            ),
            finding(
                "task-1",
                Some("Foo"),
                Some("stop"),
                "CLASS-INVALID-MAGIC",
                DiagnosticSeverity::Warning,
                "distinct",
            ),
        ]))
        .expect("second");
    assert_eq!(second.deduplicated, 1);
    assert_eq!(second.ingested, 1);
    assert_eq!(
        harness
            .service
            .count(task_filter("task-1"))
            .expect("count")
            .total,
        2
    );
}

// --- DIA-010: filtered query ------------------------------------------------

#[test]
fn dia010_query_filters() {
    let harness = Harness::new();
    harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![
            finding(
                "task-1",
                Some("Foo"),
                Some("run"),
                "CLASS-INVALID-MAGIC",
                DiagnosticSeverity::Warning,
                "a",
            ),
            finding(
                "task-1",
                Some("Foo"),
                Some("stop"),
                "CFG-IRREDUCIBLE",
                DiagnosticSeverity::Error,
                "b",
            ),
            finding(
                "task-1",
                Some("Bar"),
                Some("run"),
                "TASK-RESOURCE-LIMIT",
                DiagnosticSeverity::Fatal,
                "c",
            ),
        ]))
        .expect("ingest");
    let by_class = harness
        .service
        .query(DiagnosticQuery {
            filter: DiagnosticFilter {
                class_id: Some("Foo".into()),
                ..DiagnosticFilter::default()
            },
            ..DiagnosticQuery::default()
        })
        .expect("q");
    assert_eq!(by_class.total, 2);
    let severe = harness
        .service
        .query(DiagnosticQuery {
            filter: DiagnosticFilter {
                severities: vec![DiagnosticSeverity::Fatal, DiagnosticSeverity::Error],
                ..DiagnosticFilter::default()
            },
            ..DiagnosticQuery::default()
        })
        .expect("q");
    assert_eq!(severe.total, 2);
    // count() shares the same filter semantics and never double-counts.
    let counts = harness.service.count(task_filter("task-1")).expect("count");
    assert_eq!(
        (counts.fatal, counts.error, counts.warning, counts.total),
        (1, 1, 1, 3)
    );
}

// --- DIA-011: stable pagination --------------------------------------------

#[test]
fn dia011_pagination_is_stable() {
    let harness = Harness::new();
    let batch = (0..5)
        .map(|i| {
            finding(
                "task-1",
                Some("Foo"),
                Some(&format!("m{i}")),
                "CFG-IRREDUCIBLE",
                DiagnosticSeverity::Warning,
                "x",
            )
        })
        .collect::<Vec<_>>();
    harness
        .service
        .ingest(DiagnosticIngestRequest::new(batch))
        .expect("ingest");
    let mut seen = Vec::new();
    let mut offset = 0_u64;
    loop {
        let page = harness
            .service
            .query(DiagnosticQuery {
                filter: task_filter("task-1"),
                pagination: PageRequest { offset, limit: 2 },
                sort: classveil_application::diagnostics::DiagnosticSort::CreatedAtAsc,
            })
            .expect("page");
        assert_eq!(page.total, 5);
        assert_eq!(page.offset, offset);
        for item in &page.items {
            seen.push(item.id.clone());
        }
        if !page.has_more {
            break;
        }
        offset += 2;
    }
    // Every id appears exactly once across the pages.
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), seen.len());
    assert_eq!(seen.len(), 5);
}

// --- DIA-013: status update under optimistic lock ---------------------------

#[test]
fn dia013_status_update_and_optimistic_lock() {
    let harness = Harness::new();
    harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![finding(
            "task-1",
            Some("Foo"),
            None,
            "CFG-IRREDUCIBLE",
            DiagnosticSeverity::Warning,
            "x",
        )]))
        .expect("ingest");
    let page = harness
        .service
        .query(DiagnosticQuery {
            filter: task_filter("task-1"),
            ..DiagnosticQuery::default()
        })
        .expect("q");
    let stored = &page.items[0];
    harness
        .service
        .update_status(UpdateDiagnosticStatusRequest {
            id: stored.id.clone(),
            status: DiagnosticStatus::Resolved,
            expected_version: stored.version,
        })
        .expect("first update");
    // A stale expected version is reported, not silently overwritten.
    let stale = harness
        .service
        .update_status(UpdateDiagnosticStatusRequest {
            id: stored.id.clone(),
            status: DiagnosticStatus::Suppressed,
            expected_version: 0,
        });
    assert!(matches!(stale, Err(ApplicationError::Conflict { .. })));
    let reloaded = harness
        .service
        .get(&stored.id)
        .expect("get")
        .expect("present");
    assert_eq!(reloaded.status, DiagnosticStatus::Resolved);
    assert_eq!(reloaded.version, 1);
}

// --- DIA-014: persistence failure is never swallowed -----------------------

#[test]
fn dia014_sqlite_failure_is_not_silent() {
    let harness = Harness::new();
    // Drop the table out from under the repository so the batch write fails.
    harness
        .database
        .with_connection(|conn| {
            conn.execute("DROP TABLE diagnostics", rusqlite::params![])
                .map_err(|source| ApplicationError::Internal {
                    reason: source.to_string(),
                })?;
            Ok(())
        })
        .expect("drop");
    let result = harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![finding(
            "task-1",
            Some("Foo"),
            None,
            "CFG-IRREDUCIBLE",
            DiagnosticSeverity::Warning,
            "x",
        )]));
    // §15.4: the failure surfaces as an error rather than an Ok(ingested: 0).
    assert!(matches!(result, Err(ApplicationError::Repository { .. })));
}

// --- DIA-015 / DIA-016: export renders and the Artifact is readable --------

#[test]
fn dia016_export_report_is_readable_artifact() {
    let harness = Harness::new();
    harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![
            finding(
                "task-1",
                Some("Foo"),
                None,
                "CLASS-INVALID-MAGIC",
                DiagnosticSeverity::Error,
                "a",
            ),
            finding(
                "task-1",
                Some("Bar"),
                None,
                "CFG-IRREDUCIBLE",
                DiagnosticSeverity::Warning,
                "b",
            ),
        ]))
        .expect("ingest");
    let reference = harness
        .service
        .export(DiagnosticExportRequest {
            task_id: TaskId::from("task-1"),
            format: DiagnosticExportFormat::Json,
            filter: task_filter("task-1"),
        })
        .expect("export");
    assert_eq!(reference.artifact_type, ArtifactType::DiagnosticReport);
    assert_eq!(reference.role, ArtifactRole::Diagnostic);
    assert!(reference.display_name.as_str().ends_with(".json"));
    assert!(reference.size_bytes > 0);
    // The published report is readable straight back through the Artifact
    // service (§20 core acceptance).
    let mut reader = harness
        .artifacts
        .open(&reference.artifact_id)
        .expect("open");
    let mut text = String::new();
    reader.read_to_string(&mut text).expect("read");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    assert_eq!(value["task_id"], "task-1");
    assert_eq!(value["exported"], 2);
    assert_eq!(value["diagnostics"].as_array().map(Vec::len), Some(2));
}

// --- DIA-017: correlation id survives the SQLite round trip ----------------

#[test]
fn dia017_logging_correlation_round_trips() {
    let harness = Harness::new();
    let mut diagnostic = finding(
        "task-1",
        Some("Foo"),
        None,
        "CFG-IRREDUCIBLE",
        DiagnosticSeverity::Warning,
        "x",
    );
    diagnostic.context.correlation_id = Some("corr-42".into());
    harness
        .service
        .ingest(DiagnosticIngestRequest::new(vec![diagnostic]))
        .expect("ingest");
    let page = harness
        .service
        .query(DiagnosticQuery {
            filter: task_filter("task-1"),
            ..DiagnosticQuery::default()
        })
        .expect("q");
    assert_eq!(
        page.items[0].context.correlation_id.as_deref(),
        Some("corr-42")
    );
}

// --- DIA-018: large diagnostic set stays bounded ---------------------------

#[test]
fn dia018_large_set_is_bounded() {
    let harness = Harness::new();
    let batch = (0..600)
        .map(|i| {
            finding(
                "task-1",
                Some(&format!("Class{i}")),
                None,
                "CFG-IRREDUCIBLE",
                DiagnosticSeverity::Warning,
                "bulk",
            )
        })
        .collect::<Vec<_>>();
    let result = harness
        .service
        .ingest(DiagnosticIngestRequest::new(batch))
        .expect("ingest");
    assert_eq!(result.ingested, 600);
    assert_eq!(
        harness
            .service
            .count(task_filter("task-1"))
            .expect("count")
            .total,
        600
    );
    // An over-large page is clamped to MAX_PAGE_SIZE so memory stays bounded.
    let page = harness
        .service
        .query(DiagnosticQuery {
            filter: task_filter("task-1"),
            pagination: PageRequest {
                offset: 0,
                limit: 10_000,
            },
            ..DiagnosticQuery::default()
        })
        .expect("q");
    assert_eq!(page.items.len() as u32, MAX_PAGE_SIZE);
    assert_eq!(page.total, 600);
    assert!(page.has_more);
}
