//! Task persistence integration tests (JRX-M5-WF-105 §19.2, §19.5 TASK-001…
//! 013). These drive the real SQLite adapters over a shared in-memory handle,
//! asserting the persistence invariants the milestone depends on: task CRUD,
//! optimistic locking (§7.2), the transactional dispatch outbox (§7.4),
//! append-only monotonic history (§17.4), atomic dispatch claims (§9.3) and the
//! startup recovery scan (§15.2). Nothing is mocked, so a silent overwrite or a
//! lost schedule record would fail here rather than in the field.

use std::sync::Arc;

use classveil_application::bootstrap::DatabasePort;
use classveil_application::common::{
    InputId, PageRequest, ProjectId, TaskId, TaskStatus, Timestamp,
};
use classveil_application::error::ApplicationError;
use classveil_application::repo::{
    DispatchStatus, TaskDispatchRecord, TaskDispatchRepository, TaskEventRepository, TaskRecord,
    TaskRepository,
};
use classveil_application::task::{TaskEventType, TaskType};
use classveil_infrastructure::database::SqliteDatabase;
use classveil_infrastructure::task::{
    SqliteTaskDispatchRepository, SqliteTaskEventRepository, SqliteTaskRepository,
};

/// A migrated in-memory database shared by every adapter in one test.
fn db() -> Arc<SqliteDatabase> {
    let database = Arc::new(SqliteDatabase::open_in_memory().expect("open in-memory database"));
    database.migrate().expect("migrate to v2");
    database
}

fn task(id: &str, status: TaskStatus) -> TaskRecord {
    TaskRecord {
        id: TaskId::from(id),
        project_id: ProjectId::from("prj-1"),
        input_id: InputId::from("in-1"),
        status,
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

// TASK-001: create persists the task with the correct status and version.
#[test]
fn task_001_create_roundtrip() {
    let repo = SqliteTaskRepository::new(db());
    repo.create(task("task-1", TaskStatus::Queued))
        .expect("create");

    let got = repo
        .find(&TaskId::from("task-1"))
        .expect("find")
        .expect("present");
    assert_eq!(got.status, TaskStatus::Queued);
    assert_eq!(got.version, 0, "a fresh task starts at version 0");
    assert_eq!(got.pipeline_version, "1.0.0");
    assert!(matches!(got.task_type, TaskType::DecompileClass));
    assert_eq!(got.created_at, Timestamp::from_unix_millis(1_000));
}

// A persisted Running task is never assumed still live at restart: recovery
// marks it interrupted -> Failed, never Completed (TASK-010, §15.3).
#[test]
fn task_010_recovery_marks_running_interrupted_never_completed() {
    let repo = SqliteTaskRepository::new(db());
    repo.create(task("task-run", TaskStatus::Running))
        .expect("create");

    let report = repo
        .recover_non_terminal(Timestamp::from_unix_millis(5_000))
        .expect("recover");

    let got = repo
        .find(&TaskId::from("task-run"))
        .expect("find")
        .expect("present");
    assert_eq!(report.interrupted, 1);
    assert_eq!(got.status, TaskStatus::Failed);
    assert_ne!(
        got.status,
        TaskStatus::Completed,
        "never resurrect as success"
    );
    let failure = got.failure.expect("interrupted carries a failure record");
    assert_eq!(failure.code, "CV-INF-TASK-003");
    assert_eq!(got.completed_at, Some(Timestamp::from_unix_millis(5_000)));

    // Idempotent: a second scan sees no non-terminal tasks.
    let again = repo
        .recover_non_terminal(Timestamp::from_unix_millis(6_000))
        .expect("recover again");
    assert_eq!(again.interrupted, 0);
}

// A persisted Cancelling task finishes its cancellation on recovery (§15.2).
#[test]
fn task_010_recovery_completes_pending_cancellation() {
    let repo = SqliteTaskRepository::new(db());
    repo.create(task("task-cancel", TaskStatus::Cancelling))
        .expect("create");

    let report = repo
        .recover_non_terminal(Timestamp::from_unix_millis(5_000))
        .expect("recover");

    assert_eq!(report.cancelled, 1);
    let got = repo
        .find(&TaskId::from("task-cancel"))
        .unwrap()
        .expect("present");
    assert_eq!(got.status, TaskStatus::Cancelled);
}

// TASK-012: a stale optimistic-lock version is a reported conflict, never a
// silent overwrite (§7.2).
#[test]
fn task_012_optimistic_lock_conflict() {
    let repo = SqliteTaskRepository::new(db());
    repo.create(task("task-1", TaskStatus::Queued))
        .expect("create");

    let mut record = repo.find(&TaskId::from("task-1")).unwrap().unwrap();
    record.status = TaskStatus::Dispatching;
    repo.update(record.clone()).expect("first update");

    // The stored version advanced; the stale local copy must now conflict.
    let error = repo.update(record).expect_err("stale update must conflict");
    assert!(
        matches!(error, ApplicationError::Conflict { .. }),
        "{error:?}"
    );

    // A fresh read carries the bumped version and transitions cleanly.
    let mut fresh = repo.find(&TaskId::from("task-1")).unwrap().unwrap();
    assert_eq!(fresh.version, 1);
    fresh.status = TaskStatus::Running;
    repo.update(fresh).expect("update with current version");
    assert_eq!(
        repo.find(&TaskId::from("task-1")).unwrap().unwrap().status,
        TaskStatus::Running
    );
}

// TASK-002/§7.4: creating a task inserts its dispatch outbox row atomically,
// so a committed task always has a recoverable schedule record.
#[test]
fn task_002_create_inserts_dispatch_outbox() {
    let database = db();
    let repo = SqliteTaskRepository::new(Arc::clone(&database));
    let dispatches = SqliteTaskDispatchRepository::new(Arc::clone(&database));
    repo.create(task("task-1", TaskStatus::Queued))
        .expect("create");

    let pending = dispatches
        .list_by_status(DispatchStatus::Pending)
        .expect("list");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].task_id, TaskId::from("task-1"));
    assert_eq!(pending[0].attempt, 1);
}

// A terminal update reconciles the outbox so a finished task is never
// redispatched (§7.4): Cancelled -> Cancelled dispatch.
#[test]
fn terminal_update_reconciles_dispatch_outbox() {
    let database = db();
    let repo = SqliteTaskRepository::new(Arc::clone(&database));
    let dispatches = SqliteTaskDispatchRepository::new(Arc::clone(&database));
    repo.create(task("task-1", TaskStatus::Queued))
        .expect("create");

    let mut record = repo.find(&TaskId::from("task-1")).unwrap().unwrap();
    record.status = TaskStatus::Cancelled;
    repo.update(record).expect("cancel");

    assert_eq!(
        dispatches
            .list_by_status(DispatchStatus::Pending)
            .unwrap()
            .len(),
        0
    );
    let cancelled = dispatches
        .list_by_status(DispatchStatus::Cancelled)
        .expect("list");
    assert_eq!(cancelled.len(), 1);
}

// TASK-013/§9.3: dispatch claims are atomic — each record is handed out once,
// respecting `available_at`, and an empty queue claims nothing.
#[test]
fn task_013_dispatch_claim_is_atomic_and_bounded() {
    let repo = SqliteTaskDispatchRepository::new(db());
    let now = Timestamp::from_unix_millis(2_000);
    for id in ["a", "b"] {
        repo.insert(TaskDispatchRecord {
            id: format!("disp-{id}"),
            task_id: TaskId::from(id),
            status: DispatchStatus::Pending,
            attempt: 1,
            available_at: Timestamp::from_unix_millis(1_000),
            dispatched_at: None,
            last_error: None,
        })
        .expect("insert");
    }
    // A future record is not yet claimable.
    repo.insert(TaskDispatchRecord {
        id: "disp-future".into(),
        task_id: TaskId::from("future"),
        status: DispatchStatus::Pending,
        attempt: 1,
        available_at: Timestamp::from_unix_millis(9_000),
        dispatched_at: None,
        last_error: None,
    })
    .expect("insert future");

    let first = repo
        .claim_next(now)
        .expect("claim 1")
        .expect("one available");
    let second = repo
        .claim_next(now)
        .expect("claim 2")
        .expect("second available");
    assert_ne!(
        first.id, second.id,
        "distinct records, never the same twice"
    );
    assert_eq!(first.status, DispatchStatus::Claimed);

    // Only the two due records were claimable; the future one stays Pending.
    assert!(repo.claim_next(now).expect("claim 3").is_none());
    let pending = repo.list_by_status(DispatchStatus::Pending).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, "disp-future");
}

// mark records an outcome and rejects an unknown dispatch id.
#[test]
fn dispatch_mark_updates_or_not_found() {
    let repo = SqliteTaskDispatchRepository::new(db());
    repo.insert(TaskDispatchRecord {
        id: "disp-1".into(),
        task_id: TaskId::from("task-1"),
        status: DispatchStatus::Claimed,
        attempt: 1,
        available_at: Timestamp::from_unix_millis(0),
        dispatched_at: None,
        last_error: None,
    })
    .expect("insert");
    repo.mark("disp-1", DispatchStatus::Accepted, None)
        .expect("mark accepted");
    assert_eq!(
        repo.list_by_status(DispatchStatus::Accepted).unwrap().len(),
        1
    );

    let error = repo
        .mark("disp-missing", DispatchStatus::Failed, Some("boom".into()))
        .expect_err("unknown id");
    assert!(matches!(error, ApplicationError::NotFound { .. }));
}

// TASK-011/§17.4: history events are append-only with a monotonic per-task
// sequence, and a status change records its lifecycle event.
#[test]
fn task_011_events_are_append_only_and_monotonic() {
    let database = db();
    let repo = SqliteTaskRepository::new(Arc::clone(&database));
    let events = SqliteTaskEventRepository::new(Arc::clone(&database));
    repo.create(task("task-1", TaskStatus::Queued))
        .expect("create");

    // create() recorded TaskCreated as sequence 1.
    let initial = events.list(&TaskId::from("task-1")).expect("list");
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].sequence, 1);
    assert_eq!(initial[0].event_type, TaskEventType::TaskCreated);

    // A status transition records its event in the same write.
    let mut record = repo.find(&TaskId::from("task-1")).unwrap().unwrap();
    record.status = TaskStatus::Running;
    record.started_at = Some(Timestamp::from_unix_millis(2_000));
    repo.update(record).expect("start");

    let after = events.list(&TaskId::from("task-1")).expect("list");
    assert_eq!(after.len(), 2, "created + started");
    assert_eq!(after[1].sequence, 2);
    assert_eq!(after[1].event_type, TaskEventType::TaskStarted);
}

// The standalone event append assigns the next sequence after transition
// events, keeping the per-task order continuous (§17.4).
#[test]
fn event_append_continues_the_sequence() {
    let database = db();
    let repo = SqliteTaskRepository::new(Arc::clone(&database));
    let events = SqliteTaskEventRepository::new(Arc::clone(&database));
    repo.create(task("task-1", TaskStatus::Queued))
        .expect("create");

    let sequence = events
        .append(
            &TaskId::from("task-1"),
            TaskEventType::TaskProgressUpdated,
            Timestamp::from_unix_millis(3_000),
        )
        .expect("append");
    assert_eq!(sequence, 2, "follows the create event");
    assert_eq!(events.list(&TaskId::from("task-1")).unwrap().len(), 2);
}

// list_by_project filters by project, orders deterministically and paginates.
#[test]
fn list_by_project_filters_and_paginates() {
    let repo = SqliteTaskRepository::new(db());
    for index in 0..5 {
        let mut record = task(&format!("task-{index}"), TaskStatus::Queued);
        record.project_id = ProjectId::from("prj-1");
        repo.create(record).expect("create");
    }
    let mut other = task("task-other", TaskStatus::Queued);
    other.project_id = ProjectId::from("prj-2");
    repo.create(other).expect("create other");

    let page = repo
        .list_by_project(
            &ProjectId::from("prj-1"),
            PageRequest {
                offset: 0,
                limit: 2,
            },
        )
        .expect("list");
    assert_eq!(page.total, 5, "only prj-1 tasks counted");
    assert_eq!(page.items.len(), 2);
    assert!(page.has_more);
    // Deterministic order by id.
    assert_eq!(page.items[0].id, TaskId::from("task-0"));
}

// find_non_terminal returns exactly the not-yet-terminal tasks (§15.2).
#[test]
fn find_non_terminal_selects_active_tasks() {
    let repo = SqliteTaskRepository::new(db());
    repo.create(task("task-active", TaskStatus::Queued))
        .expect("create");
    repo.create(task("task-done", TaskStatus::Completed))
        .expect("create");

    let active = repo.find_non_terminal().expect("non-terminal");
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, TaskId::from("task-active"));
}

// Recovery re-queues a Queued task, leaving its status intact but re-arming a
// pending dispatch so scheduling resumes (§15.2 RebuildQueue).
#[test]
fn task_010_recovery_requeues_queued_task() {
    let database = db();
    let repo = SqliteTaskRepository::new(Arc::clone(&database));
    let dispatches = SqliteTaskDispatchRepository::new(Arc::clone(&database));
    repo.create(task("task-q", TaskStatus::Queued))
        .expect("create");
    // Simulate a claim left dangling by the crash.
    dispatches
        .mark("disp-task-q", DispatchStatus::Claimed, None)
        .expect("claim");

    let report = repo
        .recover_non_terminal(Timestamp::from_unix_millis(5_000))
        .expect("recover");

    assert_eq!(report.requeued, 1);
    assert_eq!(
        repo.find(&TaskId::from("task-q")).unwrap().unwrap().status,
        TaskStatus::Queued,
        "still queued, ready to run again"
    );
    let pending = dispatches.list_by_status(DispatchStatus::Pending).unwrap();
    assert_eq!(
        pending.len(),
        1,
        "the claimed dispatch was reset to pending"
    );
}
