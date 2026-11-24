//! SQLite-backed task persistence (JRX-M5-WF-105 §7, §15, §17).
//!
//! These adapters implement the Application task ports against the shared
//! [`SqliteDatabase`] connection. They honour the specification's persistence
//! invariants:
//! - optimistic locking (`version`) so a concurrent status change is a reported
//!   conflict, never a silent overwrite (§7.2);
//! - the task row and its dispatch outbox commit in one transaction, so a
//!   submitted task always has a recoverable schedule record (§7.4);
//! - a status change and its history event commit in one transaction, and events
//!   are append-only with a monotonic per-task sequence (§17.4);
//! - dispatch claims are atomic so a record is never handed out twice (§9.3).
//!
//! Large IR / source / class content is never stored here (§2.1) — only task
//! metadata. Options, progress and failure are snapshotted as JSON columns.

use std::sync::Arc;

use classveil_application::common::{
    InputId, Page, PageRequest, ProjectId, TaskId, TaskStatus, Timestamp,
};
use classveil_application::error::ApplicationError;
use classveil_application::repo::{
    DispatchStatus, TaskDispatchRecord, TaskDispatchRepository, TaskEventRecord,
    TaskEventRepository, TaskRecord, TaskRepository,
};
use classveil_application::task::{
    RecoveryAction, TaskErrorClass, TaskEventType, TaskFailure, event_type_for_status,
    recovery_action_for,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::database::SqliteDatabase;

/// Task persistence adapter failures.
#[derive(Debug, Error)]
pub enum TaskError {
    /// A JSON column could not be encoded on write.
    #[error("could not encode persisted task field: {field}")]
    Encode {
        /// Which field failed to serialize.
        field: &'static str,
        /// Original serialization error.
        #[source]
        source: serde_json::Error,
    },
    /// A JSON/TEXT column could not be decoded on read.
    #[error("could not decode persisted task field: {field}")]
    Decode {
        /// Which field failed to deserialize.
        field: &'static str,
        /// Original deserialization error.
        #[source]
        source: serde_json::Error,
    },
}

impl TaskError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Encode { .. } => "CV-INF-TASK-001",
            Self::Decode { .. } => "CV-INF-TASK-002",
        }
    }
}

/// Wraps an adapter failure as the repository error the port reports.
fn repository_failed(
    operation: &'static str,
    source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> ApplicationError {
    ApplicationError::Repository {
        operation: operation.into(),
        source: source.into(),
    }
}

/// Database-side failures from rusqlite keep their chain through `Repository`.
fn db_failed(operation: &'static str, source: rusqlite::Error) -> ApplicationError {
    repository_failed(operation, source)
}

/// Encodes a unit-style enum as its variant name for a TEXT column.
fn enum_to_text<T: Serialize>(value: &T) -> String {
    // serde_json writes a unit variant as `"Variant"`; the quotes are trimmed.
    serde_json::to_string(value)
        .unwrap_or_default()
        .trim_matches('"')
        .to_string()
}

/// Wraps a JSON/enum decode failure as a rusqlite error so row mappers can use
/// `?`; the underlying [`TaskError`] stays reachable via the error chain.
fn decode_error(field: &'static str, source: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        Box::new(TaskError::Decode { field, source }),
    )
}

/// Decodes a variant-name TEXT column back into a unit-style enum.
fn text_to_enum<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(&format!("\"{text}\"")).map_err(|source| decode_error(field, source))
}

/// Encodes a `Serialize` value into a JSON TEXT column.
fn json_to_text<T: Serialize>(field: &'static str, value: &T) -> Result<String, ApplicationError> {
    serde_json::to_string(value)
        .map_err(|source| repository_failed("task.encode", TaskError::Encode { field, source }))
}

/// Decodes a JSON TEXT column back into a `DeserializeOwned` value.
fn text_to_json<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(text).map_err(|source| decode_error(field, source))
}

/// The dispatch outbox row id for a task (one submission → one record).
fn dispatch_id(task_id: &TaskId) -> String {
    format!("disp-{}", task_id.as_str())
}

/// Maps a terminal task status onto the dispatch record outcome (§7.4).
fn dispatch_status_for_terminal(status: TaskStatus) -> DispatchStatus {
    match status {
        TaskStatus::Cancelled => DispatchStatus::Cancelled,
        TaskStatus::Failed | TaskStatus::ResourceLimited => DispatchStatus::Failed,
        _ => DispatchStatus::Accepted,
    }
}

// Column layout of a `tasks` row (matches the v2 migration in `database`).
const TASK_COLUMNS: &str = "id, project_id, input_id, task_type, status, pipeline_version, \
     options_json, progress_json, failure_json, version, created_at, started_at, completed_at";

/// Builds a `TaskRecord` from a `tasks` row using positional column indices.
fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskRecord> {
    let task_type: classveil_application::task::TaskType =
        text_to_enum("task_type", &row.get::<_, String>(3)?)?;
    let status: TaskStatus = text_to_enum("status", &row.get::<_, String>(4)?)?;
    let options = text_to_json("options_json", &row.get::<_, String>(6)?)?;
    let progress = text_to_json("progress_json", &row.get::<_, String>(7)?)?;
    let failure: Option<TaskFailure> = match row.get::<_, Option<String>>(8)? {
        Some(text) => Some(text_to_json("failure_json", &text)?),
        None => None,
    };
    Ok(TaskRecord {
        id: TaskId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        input_id: InputId::from(row.get::<_, String>(2)?),
        task_type,
        status,
        pipeline_version: row.get::<_, String>(5)?,
        options,
        progress,
        failure,
        version: row.get::<_, i64>(9)? as u64,
        created_at: Timestamp::from_unix_millis(row.get::<_, i64>(10)?),
        started_at: row
            .get::<_, Option<i64>>(11)?
            .map(Timestamp::from_unix_millis),
        completed_at: row
            .get::<_, Option<i64>>(12)?
            .map(Timestamp::from_unix_millis),
    })
}

/// Appends a history event, returning its assigned per-task sequence. Shared by
/// the task repository (transactional status+event writes) and the standalone
/// [`SqliteTaskEventRepository`]. Events are append-only (§17.4).
fn append_event(
    connection: &Connection,
    task_id: &TaskId,
    event_type: TaskEventType,
    at: Timestamp,
) -> Result<u64, ApplicationError> {
    let next: i64 = connection
        .query_row(
            "SELECT COALESCE(MAX(sequence), 0) + 1 FROM task_events WHERE task_id = ?1",
            params![task_id.as_str()],
            |row| row.get(0),
        )
        .map_err(|source| db_failed("task.event_sequence", source))?;
    connection
        .execute(
            "INSERT INTO task_events (task_id, sequence, event_type, occurred_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                task_id.as_str(),
                next,
                enum_to_text(&event_type),
                at.as_unix_millis()
            ],
        )
        .map_err(|source| db_failed("task.event_append", source))?;
    Ok(next as u64)
}

/// SQLite task metadata repository (§7.1).
pub struct SqliteTaskRepository {
    db: Arc<SqliteDatabase>,
}

impl SqliteTaskRepository {
    /// Builds the adapter over the shared database handle.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }

    /// Applies an optimistic-locked update, optionally recording a status event
    /// in the same transaction and reconciling the dispatch outbox on a terminal
    /// transition (§7.2, §7.4, §17.4).
    fn update_with_event(
        &self,
        record: &TaskRecord,
        event: Option<TaskEventType>,
        at: Timestamp,
    ) -> Result<(), ApplicationError> {
        let options_json = json_to_text("options_json", &record.options)?;
        let progress_json = json_to_text("progress_json", &record.progress)?;
        let failure_json = match &record.failure {
            Some(failure) => Some(json_to_text("failure_json", failure)?),
            None => None,
        };
        let status_text = enum_to_text(&record.status);
        let task_text = enum_to_text(&record.task_type);
        let id = record.id.as_str().to_string();
        let expected_version = record.version as i64;
        let terminal = record.status.is_terminal();
        let dispatch_status = enum_to_text(&dispatch_status_for_terminal(record.status));
        let disp_id = dispatch_id(&record.id);

        self.db.with_connection(|connection| {
            let tx = connection
                .unchecked_transaction()
                .map_err(|source| db_failed("task.update.begin", source))?;

            // Optimistic lock: bump the version only if it still matches (§7.2).
            let changed = tx
                .execute(
                    "UPDATE tasks SET
                         project_id = ?2, input_id = ?3, task_type = ?4, status = ?5,
                         pipeline_version = ?6, options_json = ?7, progress_json = ?8,
                         failure_json = ?9, version = ?10, created_at = ?11,
                         started_at = ?12, completed_at = ?13
                     WHERE id = ?1 AND version = ?14",
                    params![
                        id,
                        record.project_id.as_str(),
                        record.input_id.as_str(),
                        task_text,
                        status_text,
                        record.pipeline_version,
                        options_json,
                        progress_json,
                        failure_json,
                        (record.version + 1) as i64,
                        record.created_at.as_unix_millis(),
                        record.started_at.map(|t| t.as_unix_millis()),
                        record.completed_at.map(|t| t.as_unix_millis()),
                        expected_version,
                    ],
                )
                .map_err(|source| db_failed("task.update", source))?;

            if changed == 0 {
                // Distinguish a missing row from a stale-version conflict.
                let exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1)",
                        params![id],
                        |row| row.get(0),
                    )
                    .map_err(|source| db_failed("task.update_probe", source))?;
                let error = if exists {
                    ApplicationError::Conflict {
                        reason: format!(
                            "task {id} version conflict (submitted {expected_version})"
                        ),
                    }
                } else {
                    ApplicationError::NotFound {
                        entity: "task",
                        id: id.clone(),
                    }
                };
                return Err(error);
            }

            if let Some(event_type) = event {
                append_event(&tx, &record.id, event_type, at)?;
            }
            if terminal {
                // The outbox record must reflect that the task will not be
                // redispatched (§7.4); idempotent on a missing dispatch row.
                tx.execute(
                    "UPDATE task_dispatches SET status = ?2 WHERE id = ?1",
                    params![disp_id, dispatch_status],
                )
                .map_err(|source| db_failed("task.dispatch_reconcile", source))?;
            }
            tx.commit()
                .map_err(|source| db_failed("task.update.commit", source))?;
            Ok(())
        })
    }

    /// Startup recovery scan (§15.2). Non-terminal tasks found at boot are never
    /// assumed to still be running: a `Running`/`Dispatching` task is marked
    /// interrupted → `Failed` (§15.3), a `Cancelling` task completes its
    /// cancellation, and a `Created`/`Queued` task is reconciled back into the
    /// queue. Idempotent; terminal tasks are ignored.
    pub fn recover_non_terminal(&self, now: Timestamp) -> Result<RecoveryReport, ApplicationError> {
        let tasks = self.find_non_terminal()?;
        let mut report = RecoveryReport::default();
        for mut record in tasks {
            match recovery_action_for(record.status) {
                RecoveryAction::MarkInterrupted | RecoveryAction::ReconcileDispatch => {
                    record.status = TaskStatus::Failed;
                    record.completed_at = Some(now);
                    record.failure = Some(TaskFailure {
                        code: "CV-INF-TASK-003".into(),
                        message: "task interrupted by an unexpected shutdown".into(),
                        error_class: TaskErrorClass::Retryable,
                        attempts: 0,
                    });
                    self.update_with_event(&record, Some(TaskEventType::TaskInterrupted), now)?;
                    report.interrupted += 1;
                }
                RecoveryAction::CompleteCancellation => {
                    record.status = TaskStatus::Cancelled;
                    record.completed_at = Some(now);
                    self.update_with_event(&record, Some(TaskEventType::TaskCancelled), now)?;
                    report.cancelled += 1;
                }
                RecoveryAction::RebuildQueue => {
                    // Ensure the task is queued and dispatchable again; a Created
                    // task first enters the queue via the legal transition.
                    if record.status == TaskStatus::Created {
                        record.status = TaskStatus::Queued;
                    }
                    self.update_with_event(&record, Some(TaskEventType::TaskRecovered), now)?;
                    self.ensure_pending_dispatch(&record.id, now)?;
                    report.requeued += 1;
                }
                RecoveryAction::None => {}
            }
        }
        Ok(report)
    }

    /// Re-arms a pending dispatch for a task that lost its in-memory job on
    /// restart, so scheduling resumes without duplicating an accepted claim.
    fn ensure_pending_dispatch(
        &self,
        task_id: &TaskId,
        now: Timestamp,
    ) -> Result<(), ApplicationError> {
        let id = dispatch_id(task_id);
        self.db.with_connection(|connection| {
            let existing: Option<String> = connection
                .query_row(
                    "SELECT status FROM task_dispatches WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|source| db_failed("task.dispatch_probe", source))?;
            match existing {
                None => {
                    connection
                        .execute(
                            "INSERT INTO task_dispatches (id, task_id, status, attempt, available_at, dispatched_at, last_error) \
                             VALUES (?1, ?2, ?3, 1, ?4, NULL, NULL)",
                            params![id, task_id.as_str(), enum_to_text(&DispatchStatus::Pending), now.as_unix_millis()],
                        )
                        .map_err(|source| db_failed("task.dispatch_requeue", source))?;
                }
                // A claimed/dispatched record from the dead run is reset so the
                // scheduler may hand it out again; accepted/terminal ones stay.
                Some(status) if status == enum_to_text(&DispatchStatus::Claimed) || status == enum_to_text(&DispatchStatus::Failed) => {
                    connection
                        .execute(
                            "UPDATE task_dispatches SET status = ?2, available_at = ?3 WHERE id = ?1",
                            params![id, enum_to_text(&DispatchStatus::Pending), now.as_unix_millis()],
                        )
                        .map_err(|source| db_failed("task.dispatch_reset", source))?;
                }
                Some(_) => {}
            }
            Ok(())
        })
    }
}

impl TaskRepository for SqliteTaskRepository {
    fn create(&self, record: TaskRecord) -> Result<(), ApplicationError> {
        let options_json = json_to_text("options_json", &record.options)?;
        let progress_json = json_to_text("progress_json", &record.progress)?;
        let failure_json = match &record.failure {
            Some(failure) => Some(json_to_text("failure_json", failure)?),
            None => None,
        };
        let task_text = enum_to_text(&record.task_type);
        let status_text = enum_to_text(&record.status);
        let dispatch_status = enum_to_text(&DispatchStatus::Pending);
        let disp_id = dispatch_id(&record.id);

        self.db.with_connection(|connection| {
            // §7.4: task row + history event + dispatch outbox in one txn so a
            // committed task always has a recoverable schedule record.
            let tx = connection
                .unchecked_transaction()
                .map_err(|source| db_failed("task.create.begin", source))?;
            tx.execute(
                "INSERT INTO tasks (id, project_id, input_id, task_type, status, pipeline_version, \
                     options_json, progress_json, failure_json, version, created_at, started_at, completed_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    record.id.as_str(),
                    record.project_id.as_str(),
                    record.input_id.as_str(),
                    task_text,
                    status_text,
                    record.pipeline_version,
                    options_json,
                    progress_json,
                    failure_json,
                    record.version as i64,
                    record.created_at.as_unix_millis(),
                    record.started_at.map(|t| t.as_unix_millis()),
                    record.completed_at.map(|t| t.as_unix_millis()),
                ],
            )
            .map_err(|source| db_failed("task.create", source))?;
            append_event(&tx, &record.id, TaskEventType::TaskCreated, record.created_at)?;
            tx.execute(
                "INSERT INTO task_dispatches (id, task_id, status, attempt, available_at, dispatched_at, last_error) \
                 VALUES (?1, ?2, ?3, 1, ?4, NULL, NULL)",
                params![disp_id, record.id.as_str(), dispatch_status, record.created_at.as_unix_millis()],
            )
            .map_err(|source| db_failed("task.dispatch_create", source))?;
            tx.commit().map_err(|source| db_failed("task.create.commit", source))?;
            Ok(())
        })
    }

    fn find(&self, id: &TaskId) -> Result<Option<TaskRecord>, ApplicationError> {
        let statement = format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1;");
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(&statement)
                .map_err(|source| db_failed("task.find", source))?;
            statement
                .query_row(params![id.as_str()], task_from_row)
                .optional()
                .map_err(|source| db_failed("task.find", source))
        })
    }

    fn list_by_project(
        &self,
        project_id: &ProjectId,
        page: PageRequest,
    ) -> Result<Page<TaskRecord>, ApplicationError> {
        let page = page.clamped();
        let select = format!(
            "SELECT {TASK_COLUMNS} FROM tasks WHERE project_id = ?1 ORDER BY id LIMIT ?2 OFFSET ?3;"
        );
        let count = "SELECT COUNT(*) FROM tasks WHERE project_id = ?1;";
        self.db.with_connection(|connection| {
            let total: i64 = connection
                .query_row(count, params![project_id.as_str()], |row| row.get(0))
                .map_err(|source| db_failed("task.count", source))?;
            let mut statement = connection
                .prepare_cached(&select)
                .map_err(|source| db_failed("task.list", source))?;
            let rows = statement
                .query_map(
                    params![project_id.as_str(), page.limit as i64, page.offset as i64],
                    task_from_row,
                )
                .map_err(|source| db_failed("task.list", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("task.list.row", source))?);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }

    fn update(&self, record: TaskRecord) -> Result<(), ApplicationError> {
        let event = event_type_for_status(record.status);
        let at = record.completed_at.unwrap_or_else(Timestamp::now);
        self.update_with_event(&record, Some(event), at)
    }

    fn find_non_terminal(&self) -> Result<Vec<TaskRecord>, ApplicationError> {
        // Terminal statuses are the six recorded outcomes (§4.5).
        let select = format!(
            "SELECT {TASK_COLUMNS} FROM tasks \
             WHERE status NOT IN ('Completed','CompletedWithWarnings','Partial','Failed','Cancelled','ResourceLimited') \
             ORDER BY id;"
        );
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(&select)
                .map_err(|source| db_failed("task.non_terminal", source))?;
            let rows = statement
                .query_map([], task_from_row)
                .map_err(|source| db_failed("task.non_terminal", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("task.non_terminal.row", source))?);
            }
            Ok(items)
        })
    }
}

/// Outcome of the startup recovery scan (§15.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    /// Tasks marked interrupted because they were running/dispatching.
    pub interrupted: usize,
    /// Pending cancellations completed.
    pub cancelled: usize,
    /// Tasks reconciled back into the queue.
    pub requeued: usize,
}

/// SQLite append-only task history repository (§17).
pub struct SqliteTaskEventRepository {
    db: Arc<SqliteDatabase>,
}

impl SqliteTaskEventRepository {
    /// Builds the adapter over the shared database handle.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }
}

impl TaskEventRepository for SqliteTaskEventRepository {
    fn append(
        &self,
        task_id: &TaskId,
        event_type: TaskEventType,
        at: Timestamp,
    ) -> Result<u64, ApplicationError> {
        let task_id = task_id.clone();
        self.db.with_connection(|connection| {
            let tx = connection
                .unchecked_transaction()
                .map_err(|source| db_failed("task.event.begin", source))?;
            let sequence = append_event(&tx, &task_id, event_type, at)?;
            tx.commit()
                .map_err(|source| db_failed("task.event.commit", source))?;
            Ok(sequence)
        })
    }

    fn list(&self, task_id: &TaskId) -> Result<Vec<TaskEventRecord>, ApplicationError> {
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(
                    "SELECT sequence, event_type, occurred_at FROM task_events WHERE task_id = ?1 ORDER BY sequence;",
                )
                .map_err(|source| db_failed("task.event.list", source))?;
            let rows = statement
                .query_map(params![task_id.as_str()], |row| {
                    let event_text: String = row.get(1)?;
                    Ok(TaskEventRecord {
                        task_id: task_id.clone(),
                        sequence: row.get::<_, i64>(0)? as u64,
                        event_type: text_to_enum("event_type", &event_text)?,
                        occurred_at: Timestamp::from_unix_millis(row.get::<_, i64>(2)?),
                    })
                })
                .map_err(|source| db_failed("task.event.list", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("task.event.list.row", source))?);
            }
            Ok(items)
        })
    }
}

/// SQLite dispatch outbox repository (§9). Claims are atomic so a record is
/// never handed out twice (§9.3).
pub struct SqliteTaskDispatchRepository {
    db: Arc<SqliteDatabase>,
}

impl SqliteTaskDispatchRepository {
    /// Builds the adapter over the shared database handle.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }
}

/// Reads a `task_dispatches` row by positional columns.
fn dispatch_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskDispatchRecord> {
    Ok(TaskDispatchRecord {
        id: row.get(0)?,
        task_id: TaskId::from(row.get::<_, String>(1)?),
        status: text_to_enum("dispatch_status", &row.get::<_, String>(2)?)?,
        attempt: row.get::<_, i64>(3)? as u32,
        available_at: Timestamp::from_unix_millis(row.get::<_, i64>(4)?),
        dispatched_at: row
            .get::<_, Option<i64>>(5)?
            .map(Timestamp::from_unix_millis),
        last_error: row.get(6)?,
    })
}

const DISPATCH_COLUMNS: &str =
    "id, task_id, status, attempt, available_at, dispatched_at, last_error";

impl TaskDispatchRepository for SqliteTaskDispatchRepository {
    fn insert(&self, record: TaskDispatchRecord) -> Result<(), ApplicationError> {
        let status = enum_to_text(&record.status);
        self.db.with_connection(|connection| {
            connection
                .execute(
                    "INSERT INTO task_dispatches (id, task_id, status, attempt, available_at, dispatched_at, last_error) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        record.id,
                        record.task_id.as_str(),
                        status,
                        record.attempt as i64,
                        record.available_at.as_unix_millis(),
                        record.dispatched_at.map(|t| t.as_unix_millis()),
                        record.last_error,
                    ],
                )
                .map_err(|source| db_failed("dispatch.insert", source))?;
            Ok(())
        })
    }

    fn claim_next(&self, now: Timestamp) -> Result<Option<TaskDispatchRecord>, ApplicationError> {
        let pending = enum_to_text(&DispatchStatus::Pending);
        let claimed = enum_to_text(&DispatchStatus::Claimed);
        self.db.with_connection(|connection| {
            let tx = connection
                .unchecked_transaction()
                .map_err(|source| db_failed("dispatch.claim.begin", source))?;
            let candidate: Option<String> = tx
                .query_row(
                    "SELECT id FROM task_dispatches WHERE status = ?1 AND available_at <= ?2 ORDER BY available_at, id LIMIT 1",
                    params![pending, now.as_unix_millis()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|source| db_failed("dispatch.claim.select", source))?;
            let Some(id) = candidate else {
                tx.commit().map_err(|source| db_failed("dispatch.claim.commit", source))?;
                return Ok(None);
            };
            // Atomic guard: only flip Pending -> Claimed exactly once (§9.3).
            let changed = tx
                .execute(
                    "UPDATE task_dispatches SET status = ?2, dispatched_at = ?3 WHERE id = ?1 AND status = ?4",
                    params![id, claimed, now.as_unix_millis(), pending],
                )
                .map_err(|source| db_failed("dispatch.claim.update", source))?;
            if changed == 0 {
                tx.commit().map_err(|source| db_failed("dispatch.claim.commit", source))?;
                return Ok(None);
            }
            let record = tx
                .query_row(
                    &format!("SELECT {DISPATCH_COLUMNS} FROM task_dispatches WHERE id = ?1"),
                    params![id],
                    dispatch_from_row,
                )
                .map_err(|source| db_failed("dispatch.claim.read", source))?;
            tx.commit().map_err(|source| db_failed("dispatch.claim.commit", source))?;
            Ok(Some(record))
        })
    }

    fn mark(
        &self,
        id: &str,
        status: DispatchStatus,
        error: Option<String>,
    ) -> Result<(), ApplicationError> {
        let status_text = enum_to_text(&status);
        self.db.with_connection(|connection| {
            let changed = connection
                .execute(
                    "UPDATE task_dispatches SET status = ?2, last_error = ?3 WHERE id = ?1",
                    params![id, status_text, error],
                )
                .map_err(|source| db_failed("dispatch.mark", source))?;
            if changed == 0 {
                return Err(ApplicationError::NotFound {
                    entity: "dispatch",
                    id: id.to_string(),
                });
            }
            Ok(())
        })
    }

    fn list_by_status(
        &self,
        status: DispatchStatus,
    ) -> Result<Vec<TaskDispatchRecord>, ApplicationError> {
        let status_text = enum_to_text(&status);
        let select = format!(
            "SELECT {DISPATCH_COLUMNS} FROM task_dispatches WHERE status = ?1 ORDER BY id;"
        );
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(&select)
                .map_err(|source| db_failed("dispatch.list", source))?;
            let rows = statement
                .query_map(params![status_text], dispatch_from_row)
                .map_err(|source| db_failed("dispatch.list", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("dispatch.list.row", source))?);
            }
            Ok(items)
        })
    }
}
