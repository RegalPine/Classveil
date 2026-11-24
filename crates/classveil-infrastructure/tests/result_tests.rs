//! Result persistence integration tests (JRX-M5-WF-106 §18.5, RES-001…017).
//!
//! These exercise the SQLite `SqliteResultRepository` against a migrated
//! in-memory handle and assert the persistence invariants the milestone
//! depends on: atomic snapshots (§16.2), task-keyed idempotency (§15.3),
//! reference-only Artifact/Diagnostic/Provenance associations (§9.4–§9.6),
//! honest status preservation (§6.5, §7.2) and safe deletion semantics
//! (§14.3). Nothing is mocked, so a silent overwrite or a lost association
//! fails here rather than in the field.

use std::sync::Arc;

use classveil_application::bootstrap::DatabasePort;
use classveil_application::common::{
    ArtifactId, ArtifactKind, ClassResultId, DiagnosticId, InputId, MethodResultId, PageRequest,
    ResultId, TaskId, TaskStatus, Timestamp,
};
use classveil_application::result::{
    ArtifactReference, ArtifactRole, ClassResult, ClassResultQuery, ClassResultStatus,
    ClassResultSummary, DiagnosticsSummary, MethodIdentity, MethodResult, MethodResultStatus,
    QualitySummary, ResultQuery, ResultQueryRepository, ResultRepository, ResultSummary,
    TaskResult, TaskResultSnapshot,
};
use classveil_infrastructure::database::SqliteDatabase;
use classveil_infrastructure::result::SqliteResultRepository;

/// A migrated in-memory database shared by every adapter in one test.
fn db() -> Arc<SqliteDatabase> {
    let database = Arc::new(SqliteDatabase::open_in_memory().expect("open in-memory database"));
    database.migrate().expect("migrate to v3");
    database
}

fn repo() -> SqliteResultRepository {
    SqliteResultRepository::new(db())
}

fn ref_of(key: &str, kind: ArtifactKind, role: ArtifactRole) -> ArtifactReference {
    ArtifactReference {
        artifact_id: ArtifactId::from(key),
        kind,
        role,
    }
}

fn diag(id: &str) -> DiagnosticId {
    DiagnosticId::from(id)
}

fn method(
    class_id: &str,
    name: &str,
    descriptor: &str,
    status: MethodResultStatus,
    refs: Vec<ArtifactReference>,
    diagnostics: Vec<DiagnosticId>,
) -> MethodResult {
    let id = format!("{class_id}.{name}:{descriptor}");
    MethodResult {
        id: MethodResultId::from(id.as_str()),
        class_result_id: ClassResultId::from(class_id),
        method_id: id.clone(),
        identity: MethodIdentity {
            method_name: name.into(),
            descriptor: descriptor.into(),
        },
        status,
        artifact_refs: refs,
        diagnostic_ids: diagnostics,
        diagnostics_summary: DiagnosticsSummary::default(),
        quality_summary: None,
    }
}

fn class_result(
    task_result_id: &str,
    class_id: &str,
    status: ClassResultStatus,
    methods: Vec<MethodResult>,
    refs: Vec<ArtifactReference>,
    diagnostics: Vec<DiagnosticId>,
) -> ClassResult {
    ClassResult {
        id: ClassResultId::from(class_id),
        task_result_id: ResultId::from(task_result_id),
        class_id: class_id.into(),
        class_name: Some(class_id.into()),
        package_name: Some("com.example".into()),
        status,
        method_summary: classveil_application::result::method_summary_of(&methods),
        method_results: methods,
        artifact_refs: refs,
        diagnostic_ids: diagnostics,
        diagnostics_summary: DiagnosticsSummary::default(),
        quality_summary: Some(QualitySummary {
            score: Some(85.0),
            grade: Some("B".into()),
        }),
        created_at: Timestamp::from_unix_millis(2_000),
    }
}

fn snapshot(
    task_id: &str,
    status: TaskStatus,
    result_status: classveil_application::common::ResultStatus,
    classes: Vec<ClassResult>,
) -> TaskResultSnapshot {
    let _ = status;
    let result_id = ResultId::from(task_id);
    let summary = classveil_application::result::aggregate_summary(&classes);
    TaskResultSnapshot {
        result: TaskResult {
            id: result_id.clone(),
            task_id: TaskId::from(task_id),
            input_snapshot_id: InputId::from(task_id),
            status: result_status,
            summary,
            class_results: classes.iter().map(ClassResultSummary::from_class).collect(),
            diagnostics_summary: DiagnosticsSummary::default(),
            pipeline_version: "1.0.0".into(),
            engine_version: "1.0.0".into(),
            created_at: Timestamp::from_unix_millis(1_000),
            completed_at: Some(Timestamp::from_unix_millis(3_000)),
            version: 0,
        },
        class_results: classes,
    }
}

fn rs() -> classveil_application::common::ResultStatus {
    classveil_application::common::ResultStatus::Complete
}

// RES-001: a Task Result snapshot saves and reloads with every field intact.
#[test]
fn res_001_task_result_roundtrip() {
    let r = repo();
    let classes = vec![class_result(
        "task-1",
        "cls-A",
        ClassResultStatus::Complete,
        vec![method(
            "cls-A",
            "run",
            "()V",
            MethodResultStatus::Complete,
            vec![],
            vec![],
        )],
        vec![],
        vec![],
    )];
    r.save(&snapshot("task-1", TaskStatus::Completed, rs(), classes))
        .expect("save");

    let got = r
        .find_task_result(&TaskId::from("task-1"))
        .expect("find")
        .expect("present");
    assert_eq!(got.task_id, TaskId::from("task-1"));
    assert_eq!(got.input_snapshot_id, InputId::from("task-1"));
    assert_eq!(got.status, rs());
    assert_eq!(
        got.summary,
        ResultSummary {
            total_classes: 1,
            completed_classes: 1,
            total_methods: 1,
            completed_methods: 1,
            ..Default::default()
        }
    );
    assert_eq!(
        got.class_results.len(),
        1,
        "class summaries come with the header"
    );
    assert_eq!(got.class_results[0].class_id, "cls-A");
    assert_eq!(got.pipeline_version, "1.0.0");
    assert_eq!(got.engine_version, "1.0.0");
    assert_eq!(got.created_at, Timestamp::from_unix_millis(1_000));
    assert_eq!(got.completed_at, Some(Timestamp::from_unix_millis(3_000)));
}

// RES-002: a Class Result reloads fully, wired to the parent task result.
#[test]
fn res_002_class_result_association_is_correct() {
    let r = repo();
    let classes = vec![class_result(
        "task-2",
        "cls-A",
        ClassResultStatus::Partial,
        vec![
            method(
                "cls-A",
                "run",
                "()V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            ),
            method(
                "cls-A",
                "halt",
                "()V",
                MethodResultStatus::Partial,
                vec![],
                vec![],
            ),
        ],
        vec![ref_of(
            "art-source-A",
            ArtifactKind::JavaSource,
            ArtifactRole::GeneratedSource,
        )],
        vec![diag("dg-1"), diag("dg-2")],
    )];
    r.save(&snapshot("task-2", TaskStatus::Completed, rs(), classes))
        .expect("save");

    let got = r
        .find_class_result(&ClassResultId::from("cls-A"))
        .expect("find")
        .expect("present");
    assert_eq!(got.task_result_id, ResultId::from("task-2"));
    assert_eq!(got.class_id, "cls-A");
    assert_eq!(got.class_name.as_deref(), Some("cls-A"));
    assert_eq!(got.package_name.as_deref(), Some("com.example"));
    assert_eq!(got.status, ClassResultStatus::Partial);
    assert_eq!(got.method_results.len(), 2);
    assert_eq!(got.method_summary.total, 2);
    assert_eq!(got.method_summary.completed, 1);
    assert_eq!(got.method_summary.partial, 1);
    assert_eq!(got.artifact_refs.len(), 1);
    assert_eq!(got.diagnostic_ids.len(), 2);
    // Quality is stored per class, never fabricated as `Some(0)` on read.
    assert_eq!(
        got.quality_summary.as_ref().map(|q| q.score),
        Some(Some(85.0))
    );
}

// RES-003: overloads keep distinct Method Result identities via the descriptor.
#[test]
fn res_003_method_result_identities_are_unique() {
    let r = repo();
    let classes = vec![class_result(
        "task-3",
        "cls-A",
        ClassResultStatus::Complete,
        vec![
            method(
                "cls-A",
                "run",
                "()V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            ),
            method(
                "cls-A",
                "run",
                "(I)V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            ),
            method(
                "cls-A",
                "run",
                "(II)V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            ),
        ],
        vec![],
        vec![],
    )];
    r.save(&snapshot("task-3", TaskStatus::Completed, rs(), classes))
        .expect("save");

    let a = r
        .find_method_result(&MethodResultId::from("cls-A.run:()V"))
        .expect("find")
        .expect("present");
    let b = r
        .find_method_result(&MethodResultId::from("cls-A.run:(I)V"))
        .expect("find")
        .expect("present");
    assert_eq!(a.identity.method_name, "run");
    assert_eq!(a.identity.descriptor, "()V");
    assert_eq!(b.identity.descriptor, "(I)V");
    assert_ne!(a.id, b.id, "overloads never collide on the descriptor");
}

// RES-004: the mapped Task Result status is preserved verbatim on reload,
// including the honest Cancelled mapping (§6.3, §11.2).
#[test]
fn res_004_status_mapping_survives_persistence() {
    let r = repo();
    let classes = vec![class_result(
        "task-cancel",
        "cls-A",
        ClassResultStatus::Skipped,
        Vec::new(),
        vec![],
        vec![],
    )];
    let snap = snapshot(
        "task-cancel",
        TaskStatus::Cancelled,
        classveil_application::common::ResultStatus::Cancelled,
        classes,
    );
    r.save(&snap).expect("save");

    let got = r
        .find_task_result(&TaskId::from("task-cancel"))
        .expect("find")
        .expect("present");
    assert_eq!(
        got.status,
        classveil_application::common::ResultStatus::Cancelled
    );
    assert_eq!(got.class_results[0].status, ClassResultStatus::Skipped);
}

// RES-005: aggregation counts are stored faithfully and never hide a failure.
#[test]
fn res_005_aggregation_never_masks_failures() {
    let r = repo();
    let classes = vec![
        class_result(
            "task-mixed",
            "cls-A",
            ClassResultStatus::Complete,
            vec![method(
                "cls-A",
                "run",
                "()V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            )],
            vec![],
            vec![],
        ),
        class_result(
            "task-mixed",
            "cls-B",
            ClassResultStatus::Failed,
            vec![method(
                "cls-B",
                "run",
                "()V",
                MethodResultStatus::Failed,
                vec![],
                vec![],
            )],
            vec![],
            vec![],
        ),
    ];
    r.save(&snapshot(
        "task-mixed",
        TaskStatus::Partial,
        classveil_application::common::ResultStatus::Partial,
        classes,
    ))
    .expect("save");

    let got = r
        .find_task_result(&TaskId::from("task-mixed"))
        .expect("find")
        .expect("present");
    assert_eq!(got.summary.total_classes, 2);
    assert_eq!(got.summary.completed_classes, 1);
    assert_eq!(
        got.summary.failed_classes, 1,
        "a failure remains visible (§7.2)"
    );
    assert_eq!(got.summary.total_methods, 2);
    assert_eq!(got.summary.failed_methods, 1);
    assert_eq!(
        got.status,
        classveil_application::common::ResultStatus::Partial
    );
}

// RES-006: Artifact references (never content) round-trip through the
// association table (§9.4, §2.2).
#[test]
fn res_006_artifact_association_is_by_reference() {
    let r = repo();
    let class_refs = vec![ref_of(
        "art-source-1",
        ArtifactKind::JavaSource,
        ArtifactRole::GeneratedSource,
    )];
    let method_refs = vec![ref_of(
        "art-smap-1",
        ArtifactKind::SourceMap,
        ArtifactRole::SourceMap,
    )];
    let classes = vec![class_result(
        "task-art",
        "cls-A",
        ClassResultStatus::Complete,
        vec![method(
            "cls-A",
            "run",
            "()V",
            MethodResultStatus::Complete,
            method_refs,
            vec![],
        )],
        class_refs,
        vec![],
    )];
    r.save(&snapshot("task-art", TaskStatus::Completed, rs(), classes))
        .expect("save");

    let class = r
        .find_class_result(&ClassResultId::from("cls-A"))
        .expect("find class")
        .expect("present");
    assert_eq!(class.artifact_refs.len(), 1);
    assert_eq!(
        class.artifact_refs[0].artifact_id,
        ArtifactId::from("art-source-1")
    );
    assert_eq!(class.artifact_refs[0].kind, ArtifactKind::JavaSource);
    assert_eq!(class.artifact_refs[0].role, ArtifactRole::GeneratedSource);
    let method = &class.method_results[0];
    assert_eq!(method.artifact_refs.len(), 1);
    assert_eq!(method.artifact_refs[0].kind, ArtifactKind::SourceMap);
}

// RES-007: Diagnostic ids attach to the correct owner (class vs. method)
// and preserve order (§9.5, §12.3).
#[test]
fn res_007_diagnostic_ownership_is_correct() {
    let r = repo();
    let classes = vec![class_result(
        "task-diag",
        "cls-A",
        ClassResultStatus::CompleteWithWarnings,
        vec![method(
            "cls-A",
            "run",
            "()V",
            MethodResultStatus::CompleteWithWarnings,
            vec![],
            vec![diag("dg-method-1"), diag("dg-method-2")],
        )],
        vec![],
        vec![diag("dg-class-1")],
    )];
    r.save(&snapshot(
        "task-diag",
        TaskStatus::CompletedWithWarnings,
        rs(),
        classes,
    ))
    .expect("save");

    let class = r
        .find_class_result(&ClassResultId::from("cls-A"))
        .expect("find")
        .expect("present");
    assert_eq!(class.diagnostic_ids, vec![diag("dg-class-1")]);
    assert_eq!(
        class.method_results[0].diagnostic_ids,
        vec![diag("dg-method-1"), diag("dg-method-2")],
        "diagnostic ids never migrate between owners"
    );
}

// RES-008: Provenance links the generated-source artifact back to the
// consuming task; the association is queryable and idempotent (§9.6, §13.2).
#[test]
fn res_008_provenance_is_traceable() {
    let database = db();
    let r = SqliteResultRepository::new(Arc::clone(&database));
    let classes = vec![class_result(
        "task-prov",
        "cls-A",
        ClassResultStatus::Complete,
        Vec::new(),
        vec![ref_of(
            "art-source-A",
            ArtifactKind::JavaSource,
            ArtifactRole::GeneratedSource,
        )],
        vec![],
    )];
    r.save(&snapshot("task-prov", TaskStatus::Completed, rs(), classes))
        .expect("save");

    let count: i64 = database
        .with_connection(move |connection| {
            let v: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM result_provenance WHERE owner_id = ?1",
                    rusqlite::params!["cls-A"],
                    |row| row.get(0),
                )
                .expect("provenance count");
            Ok(v)
        })
        .expect("query");
    assert_eq!(count, 1, "one provenance row per class artifact reference");

    let provenance_id: String = database
        .with_connection(move |connection| {
            let v: String = connection
                .query_row(
                    "SELECT provenance_id FROM result_provenance WHERE owner_id = ?1",
                    rusqlite::params!["cls-A"],
                    |row| row.get(0),
                )
                .expect("provenance id");
            Ok(v)
        })
        .expect("query");
    assert!(
        provenance_id.contains("task-prov"),
        "the provenance id chains the producing task, saw {provenance_id}"
    );
}

// RES-009: search / list_classes / list_methods paginate deterministically
// and honour the requested limit and offset (§10.5, MAX_PAGE_SIZE).
#[test]
fn res_009_pagination_is_bounded_and_deterministic() {
    let r = repo();
    for index in 0..5 {
        let task_id = format!("task-page-{index}");
        let class_id = format!("cls-page-{index}");
        let classes = vec![class_result(
            &task_id,
            &class_id,
            ClassResultStatus::Complete,
            Vec::new(),
            vec![],
            vec![],
        )];
        let mut snap = snapshot(&task_id, TaskStatus::Completed, rs(), classes);
        // Distinct creation timestamps so the DESC order is stable and testable.
        snap.result.created_at = Timestamp::from_unix_millis(1_000 + index);
        r.save(&snap).expect("save");
    }

    let first = r
        .search(ResultQuery {
            page: PageRequest::first(2),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(first.total, 5);
    assert_eq!(first.items.len(), 2);
    assert!(first.has_more);
    assert_eq!(
        first.items[0].task_id,
        TaskId::from("task-page-4"),
        "created_at DESC puts the newest first"
    );

    let last = r
        .search(ResultQuery {
            page: classveil_application::common::PageRequest {
                offset: 4,
                limit: 2,
            },
            ..Default::default()
        })
        .expect("search");
    assert_eq!(last.items.len(), 1);
    assert!(!last.has_more);

    let class_page = r
        .list_classes(ClassResultQuery {
            task_result_id: ResultId::from("task-page-0"),
            class_name: None,
            package_name: None,
            status: None,
            page: PageRequest::first(10),
        })
        .expect("list classes");
    assert_eq!(class_page.total, 1);
    assert_eq!(class_page.items[0].class_id, "cls-page-0");
}

// RES-010: task/class/method filters combine with AND semantics; every value
// is bound, never interpolated into SQL (§10.2–§10.5).
#[test]
fn res_010_filtering_is_parameterized() {
    let r = repo();
    let mut partial = snapshot(
        "task-filter-1",
        TaskStatus::Partial,
        classveil_application::common::ResultStatus::Partial,
        vec![class_result(
            "task-filter-1",
            "cls-A",
            ClassResultStatus::Complete,
            Vec::new(),
            vec![],
            vec![],
        )],
    );
    partial.result.created_at = Timestamp::from_unix_millis(10_000);
    r.save(&partial).expect("save partial");
    let mut complete = snapshot(
        "task-filter-2",
        TaskStatus::Completed,
        classveil_application::common::ResultStatus::Complete,
        vec![class_result(
            "task-filter-2",
            "cls-B",
            ClassResultStatus::Failed,
            Vec::new(),
            vec![],
            vec![],
        )],
    );
    complete.result.created_at = Timestamp::from_unix_millis(20_000);
    r.save(&complete).expect("save complete");

    let only_partial = r
        .search(ResultQuery {
            status: Some(classveil_application::common::ResultStatus::Partial),
            ..Default::default()
        })
        .expect("search partial");
    assert_eq!(only_partial.items.len(), 1);
    assert_eq!(only_partial.items[0].task_id, TaskId::from("task-filter-1"));

    let since = r
        .search(ResultQuery {
            created_after: Some(Timestamp::from_unix_millis(15_000)),
            ..Default::default()
        })
        .expect("search since");
    assert_eq!(since.items.len(), 1);
    assert_eq!(since.items[0].task_id, TaskId::from("task-filter-2"));

    let failed_classes = r
        .list_classes(ClassResultQuery {
            task_result_id: ResultId::from("task-filter-2"),
            class_name: None,
            package_name: None,
            status: Some(ClassResultStatus::Failed),
            page: PageRequest::first(10),
        })
        .expect("list failed classes");
    assert_eq!(failed_classes.items.len(), 1);

    // Even an SQL-shaped string is treated as data, never as an injection.
    let sneaky = r
        .list_classes(ClassResultQuery {
            task_result_id: ResultId::from("task-filter-1"),
            class_name: Some("cls-A' OR '1'='1".into()),
            package_name: None,
            status: None,
            page: PageRequest::first(10),
        })
        .expect("list with sneaky filter");
    assert!(sneaky.items.is_empty(), "the sneaky filter matches nothing");
}

// RES-011: results from different tasks coexist; saving one never overwrites
// another (§14.3).
#[test]
fn res_011_history_is_never_overwritten_across_tasks() {
    let r = repo();
    r.save(&snapshot(
        "task-old",
        TaskStatus::Completed,
        rs(),
        vec![class_result(
            "task-old",
            "cls-old",
            ClassResultStatus::Complete,
            Vec::new(),
            vec![],
            vec![],
        )],
    ))
    .expect("save old");
    r.save(&snapshot(
        "task-new",
        TaskStatus::Completed,
        rs(),
        vec![class_result(
            "task-new",
            "cls-new",
            ClassResultStatus::Complete,
            Vec::new(),
            vec![],
            vec![],
        )],
    ))
    .expect("save new");

    let old = r
        .find_task_result(&TaskId::from("task-old"))
        .expect("find old")
        .expect("old still there");
    assert_eq!(old.class_results[0].class_id, "cls-old");
    let new = r
        .find_task_result(&TaskId::from("task-new"))
        .expect("find new")
        .expect("new persisted");
    assert_eq!(new.class_results[0].class_id, "cls-new");
}

// RES-012: a re-publish for the same task replaces in place and bumps the
// optimistic version — no duplicates, no lost history (§15.3).
#[test]
fn res_012_publication_retry_is_idempotent() {
    let r = repo();
    let first = snapshot(
        "task-retry",
        TaskStatus::Completed,
        rs(),
        vec![class_result(
            "task-retry",
            "cls-A",
            ClassResultStatus::Complete,
            Vec::new(),
            vec![],
            vec![],
        )],
    );
    r.save(&first).expect("save first");

    let second = snapshot(
        "task-retry",
        TaskStatus::Completed,
        classveil_application::common::ResultStatus::Partial,
        vec![class_result(
            "task-retry",
            "cls-A",
            ClassResultStatus::Failed,
            Vec::new(),
            vec![],
            vec![],
        )],
    );
    r.save(&second).expect("save retry");

    let got = r
        .find_task_result(&TaskId::from("task-retry"))
        .expect("find")
        .expect("present");
    assert_eq!(got.version, 1, "the retry bumps version exactly once");
    assert_eq!(
        got.status,
        classveil_application::common::ResultStatus::Partial
    );
    assert_eq!(
        got.class_results.len(),
        1,
        "the retry replaces, not appends"
    );

    // A third publish keeps incrementing (no duplicate rows ever appear).
    r.save(&first).expect("save third");
    let after_third = r
        .find_task_result(&TaskId::from("task-retry"))
        .expect("find")
        .expect("present");
    assert_eq!(after_third.version, 2);
}

// RES-013: a Partial snapshot retains every class/method that did recover,
// even when one failed (§4.3, §7.2).
#[test]
fn res_013_partial_result_keeps_successes() {
    let r = repo();
    let classes = vec![
        class_result(
            "task-partial",
            "cls-A",
            ClassResultStatus::Complete,
            vec![method(
                "cls-A",
                "run",
                "()V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            )],
            vec![],
            vec![],
        ),
        class_result(
            "task-partial",
            "cls-B",
            ClassResultStatus::Failed,
            vec![method(
                "cls-B",
                "run",
                "()V",
                MethodResultStatus::Failed,
                vec![],
                vec![],
            )],
            vec![],
            vec![],
        ),
    ];
    r.save(&snapshot(
        "task-partial",
        TaskStatus::Partial,
        classveil_application::common::ResultStatus::Partial,
        classes,
    ))
    .expect("save");

    let kept = r
        .find_class_result(&ClassResultId::from("cls-A"))
        .expect("find")
        .expect("success remains reachable");
    assert_eq!(kept.status, ClassResultStatus::Complete);
    assert_eq!(kept.method_results.len(), 1);

    let failed = r
        .find_class_result(&ClassResultId::from("cls-B"))
        .expect("find")
        .expect("failure remains reachable too");
    assert_eq!(failed.status, ClassResultStatus::Failed);
}

// RES-014: an Unsupported class stays Unsupported after persistence — the
// status is never promoted to Complete or downgraded to Failed (§6.3, §11.2).
#[test]
fn res_014_unsupported_status_is_not_misjudged() {
    let r = repo();
    let classes = vec![class_result(
        "task-unsup",
        "cls-A",
        ClassResultStatus::Unsupported,
        vec![method(
            "cls-A",
            "run",
            "()V",
            MethodResultStatus::Unsupported,
            vec![],
            vec![],
        )],
        vec![],
        vec![],
    )];
    r.save(&snapshot(
        "task-unsup",
        TaskStatus::CompletedWithWarnings,
        classveil_application::common::ResultStatus::CompleteWithWarnings,
        classes,
    ))
    .expect("save");

    let class = r
        .find_class_result(&ClassResultId::from("cls-A"))
        .expect("find")
        .expect("present");
    assert_eq!(class.status, ClassResultStatus::Unsupported);
    assert_eq!(
        class.method_results[0].status,
        MethodResultStatus::Unsupported
    );
    assert_eq!(class.method_summary.unsupported, 1);
    assert_eq!(class.method_summary.failed, 0);
}

// RES-015: a save that fails partway is never a false success — the whole
// transaction rolls back, so the previous state is intact and the new task
// result is absent (§16.2).
#[test]
fn res_015_sqlite_failure_leaves_no_partial_state() {
    let r = repo();
    // Plant a first snapshot so the second save has a class-id collision
    // target under a *different* task result (clear_children only removes
    // children of the new task result id, so the INSERT hits the PK check).
    r.save(&snapshot(
        "task-collision-A",
        TaskStatus::Completed,
        rs(),
        vec![class_result(
            "task-collision-A",
            "cls-dup",
            ClassResultStatus::Complete,
            Vec::new(),
            vec![],
            vec![],
        )],
    ))
    .expect("seed");

    let dup = snapshot(
        "task-collision-B",
        TaskStatus::Completed,
        rs(),
        vec![
            class_result(
                "task-collision-B",
                "cls-unique",
                ClassResultStatus::Complete,
                Vec::new(),
                vec![],
                vec![],
            ),
            class_result(
                "task-collision-B",
                "cls-dup",
                ClassResultStatus::Failed,
                Vec::new(),
                vec![],
                vec![],
            ),
        ],
    );
    let result = r.save(&dup);
    assert!(result.is_err(), "the primary-key collision aborts the save");

    let new_task = r
        .find_task_result(&TaskId::from("task-collision-B"))
        .expect("find new");
    assert!(
        new_task.is_none(),
        "the aborted transaction leaves no header row"
    );
    let unique = r
        .find_class_result(&ClassResultId::from("cls-unique"))
        .expect("find unique");
    assert!(unique.is_none(), "no child row survives either (§16.2)");

    let old_task = r
        .find_task_result(&TaskId::from("task-collision-A"))
        .expect("find old")
        .expect("previous state intact");
    assert_eq!(old_task.version, 0, "the pre-existing task is not modified");
}

// RES-016: many classes under one task paginate through a bounded scan and
// every row is reachable in a fixed number of queries (§10.5).
#[test]
fn res_016_large_archive_stays_queryable() {
    let r = repo();
    let classes: Vec<ClassResult> = (0..200)
        .map(|index| {
            let class_id = format!("cls-{index:04}");
            class_result(
                "task-large",
                &class_id,
                ClassResultStatus::Complete,
                vec![method(
                    &class_id,
                    "run",
                    "()V",
                    MethodResultStatus::Complete,
                    vec![],
                    vec![],
                )],
                vec![],
                vec![],
            )
        })
        .collect();
    r.save(&snapshot(
        "task-large",
        TaskStatus::Completed,
        rs(),
        classes,
    ))
    .expect("save 200 classes");

    let page = r
        .list_classes(ClassResultQuery {
            task_result_id: ResultId::from("task-large"),
            class_name: None,
            package_name: None,
            status: None,
            page: PageRequest::first(20),
        })
        .expect("first page");
    assert_eq!(page.total, 200);
    assert_eq!(page.items.len(), 20);
    assert!(page.has_more);

    // Any arbitrary row is directly reachable by id without a scan.
    let any = r
        .find_class_result(&ClassResultId::from("cls-0150"))
        .expect("find")
        .expect("present");
    assert_eq!(any.class_id, "cls-0150");
    assert_eq!(any.method_results.len(), 1);
}

// RES-017: a re-publish that removes a class actually deletes its rows; the
// Artifact / Diagnostic / Provenance associations disappear too, so no
// dangling reference is retrievable (§14.3, §9.4–§9.6).
#[test]
fn res_017_result_deletion_leaves_no_dangling_reference() {
    let database = db();
    let r = SqliteResultRepository::new(Arc::clone(&database));
    let initial = snapshot(
        "task-del",
        TaskStatus::Completed,
        rs(),
        vec![
            class_result(
                "task-del",
                "cls-A",
                ClassResultStatus::Complete,
                vec![method(
                    "cls-A",
                    "run",
                    "()V",
                    MethodResultStatus::Complete,
                    vec![ref_of(
                        "art-src-A",
                        ArtifactKind::JavaSource,
                        ArtifactRole::GeneratedSource,
                    )],
                    vec![diag("dg-A")],
                )],
                vec![ref_of(
                    "art-src-A",
                    ArtifactKind::JavaSource,
                    ArtifactRole::GeneratedSource,
                )],
                vec![diag("dg-A")],
            ),
            class_result(
                "task-del",
                "cls-B",
                ClassResultStatus::Complete,
                Vec::new(),
                vec![ref_of(
                    "art-src-B",
                    ArtifactKind::JavaSource,
                    ArtifactRole::GeneratedSource,
                )],
                vec![diag("dg-B")],
            ),
        ],
    );
    r.save(&initial).expect("initial save");
    assert!(
        r.find_class_result(&ClassResultId::from("cls-B"))
            .expect("find B")
            .is_some()
    );

    let after = snapshot(
        "task-del",
        TaskStatus::Completed,
        rs(),
        vec![class_result(
            "task-del",
            "cls-A",
            ClassResultStatus::Complete,
            Vec::new(),
            Vec::new(),
            Vec::new(),
        )],
    );
    r.save(&after).expect("re-save without cls-B");

    assert!(
        r.find_class_result(&ClassResultId::from("cls-B"))
            .expect("find B")
            .is_none(),
        "the removed class is gone"
    );

    let artifact_count: i64 = database
        .with_connection(move |connection| {
            let v: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM result_artifacts WHERE owner_id = ?1",
                    rusqlite::params!["cls-B"],
                    |row| row.get(0),
                )
                .expect("artifact count");
            Ok(v)
        })
        .expect("count artifacts");
    assert_eq!(artifact_count, 0, "no dangling artifact reference");

    let diagnostic_count: i64 = database
        .with_connection(move |connection| {
            let v: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM result_diagnostics WHERE owner_id = ?1",
                    rusqlite::params!["cls-B"],
                    |row| row.get(0),
                )
                .expect("diagnostic count");
            Ok(v)
        })
        .expect("count diagnostics");
    assert_eq!(diagnostic_count, 0, "no dangling diagnostic reference");

    let provenance_count: i64 = database
        .with_connection(move |connection| {
            let v: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM result_provenance WHERE owner_id = ?1",
                    rusqlite::params!["cls-B"],
                    |row| row.get(0),
                )
                .expect("provenance count");
            Ok(v)
        })
        .expect("count provenance");
    assert_eq!(provenance_count, 0, "no dangling provenance reference");
}

// Extra safety: an unknown task lookup is None, never a fabricated record.
#[test]
fn find_unknown_is_none() {
    let r = repo();
    assert!(
        r.find_task_result(&TaskId::from("nope"))
            .expect("find")
            .is_none()
    );
    assert!(
        r.find_class_result(&ClassResultId::from("nope"))
            .expect("find")
            .is_none()
    );
    assert!(
        r.find_method_result(&MethodResultId::from("nope"))
            .expect("find")
            .is_none()
    );
}

// The method_summary rolls up to a ClassResultSummary view on the header row
// without loading every method (§3.4 — the aggregate stays lightweight).
#[test]
fn task_result_header_uses_class_summaries() {
    let r = repo();
    let classes = vec![class_result(
        "task-view",
        "cls-A",
        ClassResultStatus::Complete,
        vec![
            method(
                "cls-A",
                "run",
                "()V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            ),
            method(
                "cls-A",
                "halt",
                "()V",
                MethodResultStatus::Complete,
                vec![],
                vec![],
            ),
        ],
        Vec::new(),
        Vec::new(),
    )];
    r.save(&snapshot("task-view", TaskStatus::Completed, rs(), classes))
        .expect("save");

    let got = r
        .find_task_result(&TaskId::from("task-view"))
        .expect("find")
        .expect("present");
    let summary: &ClassResultSummary = &got.class_results[0];
    assert_eq!(summary.method_summary.total, 2);
    assert_eq!(summary.method_summary.completed, 2);
}
