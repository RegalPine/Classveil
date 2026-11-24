//! SQLite persistence adapter (JRX-M5-WF-101 §7.2 step 4, WF-107 preview).
//!
//! Implements the Application `DatabasePort`. WF-101 owns connection setup,
//! the busy timeout and the migration scaffold; task/result/artifact tables
//! are added by WF-105/WF-106/WF-107 without breaking the version sequence.

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use classveil_application::bootstrap::DatabasePort;
use classveil_application::error::ApplicationError;
use rusqlite::Connection;
use thiserror::Error;

/// Current schema version applied by this build.
const SCHEMA_VERSION: i64 = 6;

/// Database adapter failures.
#[derive(Debug, Error)]
pub enum DatabaseError {
    /// The database file could not be opened.
    #[error("could not open the SQLite database")]
    Open(#[from] rusqlite::Error),
    /// A migration could not be applied.
    #[error("could not apply the database migration")]
    Migrate(#[from] ApplicationError),
}

impl DatabaseError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Open(_) => "CV-INF-DB-001",
            Self::Migrate(_) => "CV-INF-DB-002",
        }
    }
}

/// A SQLite-backed metadata store.
pub struct SqliteDatabase {
    connection: Mutex<Connection>,
    version: AtomicI64,
}

impl SqliteDatabase {
    /// Opens (creating if needed) the database at `path` and applies the busy
    /// timeout. The parent directory must already exist.
    pub fn open(path: &Path, busy_timeout_ms: u64) -> Result<Self, DatabaseError> {
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(busy_timeout_ms))?;
        // Durability and single-writer semantics for a local metadata store.
        connection.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        Ok(Self {
            connection: Mutex::new(connection),
            version: AtomicI64::new(0),
        })
    }

    /// Opens an in-memory database (tests).
    pub fn open_in_memory() -> Result<Self, DatabaseError> {
        let connection = Connection::open_in_memory()?;
        Ok(Self {
            connection: Mutex::new(connection),
            version: AtomicI64::new(0),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// Runs a closure against the shared connection (single-writer SQLite).
    /// Repository adapters use this instead of holding their own connection so
    /// all task/result/artifact persistence shares one handle and its busy
    /// timeout (JRX-M5-WF-105 §7.4 transactional writes).
    pub fn with_connection<R>(
        &self,
        f: impl FnOnce(&Connection) -> Result<R, ApplicationError>,
    ) -> Result<R, ApplicationError> {
        let connection = self.lock();
        f(&connection)
    }
}

impl DatabasePort for SqliteDatabase {
    fn schema_version(&self) -> i64 {
        self.version.load(Ordering::Relaxed)
    }

    fn migrate(&self) -> Result<(), ApplicationError> {
        let connection = self.lock();
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_migrations (
                     version     INTEGER PRIMARY KEY,
                     applied_at  TEXT NOT NULL
                 );",
            )
            .map_err(|source| ApplicationError::PortFailed {
                operation: "database.migrate".into(),
                source: Box::new(DatabaseError::Open(source)),
            })?;

        let current: i64 = connection
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);

        if current < 1 {
            // Migration v1: baseline bookkeeping row.
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![1, "bootstrap"],
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
        }

        if current < 2 {
            // Migration v2 (JRX-M5-WF-105 §7.3): task metadata, append-only
            // history and the dispatch outbox. Large IR/source/class content is
            // never stored here (§2.1); it lives in Artifact Storage.
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS tasks (
                         id                  TEXT PRIMARY KEY,
                         project_id          TEXT NOT NULL,
                         input_id            TEXT NOT NULL,
                         task_type           TEXT NOT NULL,
                         status              TEXT NOT NULL,
                         pipeline_version    TEXT NOT NULL,
                         options_json        TEXT NOT NULL,
                         progress_json       TEXT NOT NULL,
                         failure_json        TEXT,
                         version             INTEGER NOT NULL,
                         created_at          INTEGER NOT NULL,
                         started_at          INTEGER,
                         completed_at        INTEGER
                     );
                     CREATE INDEX IF NOT EXISTS idx_tasks_status_created
                         ON tasks (status, created_at);
                     CREATE INDEX IF NOT EXISTS idx_tasks_project
                         ON tasks (project_id, id);
                     CREATE TABLE IF NOT EXISTS task_events (
                         task_id      TEXT NOT NULL,
                         sequence     INTEGER NOT NULL,
                         event_type   TEXT NOT NULL,
                         occurred_at  INTEGER NOT NULL,
                         PRIMARY KEY (task_id, sequence)
                     );
                     CREATE TABLE IF NOT EXISTS task_dispatches (
                         id             TEXT PRIMARY KEY,
                         task_id        TEXT NOT NULL,
                         status         TEXT NOT NULL,
                         attempt        INTEGER NOT NULL,
                         available_at   INTEGER NOT NULL,
                         dispatched_at  INTEGER,
                         last_error     TEXT
                     );
                     CREATE INDEX IF NOT EXISTS idx_dispatch_status_available
                         ON task_dispatches (status, available_at);
                     CREATE INDEX IF NOT EXISTS idx_dispatch_task
                         ON task_dispatches (task_id);",
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![2, "task-management"],
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
        }

        if current < 3 {
            // Migration v3 (JRX-M5-WF-106 §9): the hierarchical Result store.
            // `task_results` is the aggregate header keyed uniquely by the
            // producing task (so distinct tasks never overwrite history,
            // §14.3), `class_results` / `method_results` carry per-unit status
            // and summaries, and the three association tables cross-reference
            // Artifacts, Diagnostics and Provenance by reference only (§9.4–
            // §9.6). Large source/AST/IR content is never stored here (§2.2);
            // it lives in Artifact Storage and is reached via `result_artifacts`.
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS task_results (
                         id                       TEXT PRIMARY KEY,
                         task_id                  TEXT NOT NULL UNIQUE,
                         input_snapshot_id        TEXT NOT NULL,
                         status                   TEXT NOT NULL,
                         summary_json             TEXT NOT NULL,
                         diagnostics_summary_json TEXT NOT NULL,
                         pipeline_version         TEXT NOT NULL,
                         engine_version           TEXT NOT NULL,
                         created_at               INTEGER NOT NULL,
                         completed_at             INTEGER,
                         version                  INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_task_results_status_created
                         ON task_results (status, created_at);
                     CREATE TABLE IF NOT EXISTS class_results (
                         id                       TEXT PRIMARY KEY,
                         task_result_id           TEXT NOT NULL,
                         class_id                 TEXT NOT NULL,
                         class_name               TEXT,
                         package_name             TEXT,
                         status                   TEXT NOT NULL,
                         summary_json             TEXT NOT NULL,
                         diagnostics_summary_json TEXT NOT NULL,
                         quality_json             TEXT,
                         created_at               INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_class_result_name
                         ON class_results (task_result_id, class_name);
                     CREATE INDEX IF NOT EXISTS idx_class_result_status
                         ON class_results (task_result_id, status);
                     CREATE INDEX IF NOT EXISTS idx_class_result_package
                         ON class_results (package_name);
                     CREATE TABLE IF NOT EXISTS method_results (
                         id                       TEXT PRIMARY KEY,
                         class_result_id          TEXT NOT NULL,
                         method_id                TEXT NOT NULL,
                         method_name              TEXT NOT NULL,
                         descriptor               TEXT NOT NULL,
                         status                   TEXT NOT NULL,
                         diagnostics_summary_json TEXT NOT NULL,
                         quality_json             TEXT
                     );
                     CREATE INDEX IF NOT EXISTS idx_method_result_name
                         ON method_results (class_result_id, method_name);
                     CREATE INDEX IF NOT EXISTS idx_method_result_descriptor
                         ON method_results (class_result_id, descriptor);
                     CREATE INDEX IF NOT EXISTS idx_method_result_status
                         ON method_results (class_result_id, status);
                     CREATE TABLE IF NOT EXISTS result_artifacts (
                         id            TEXT PRIMARY KEY,
                         result_id     TEXT NOT NULL,
                         owner_type    TEXT NOT NULL,
                         owner_id      TEXT NOT NULL,
                         artifact_id   TEXT NOT NULL,
                         artifact_kind TEXT NOT NULL,
                         artifact_role TEXT NOT NULL,
                         created_at    INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_result_artifact_owner
                         ON result_artifacts (owner_type, owner_id);
                     CREATE INDEX IF NOT EXISTS idx_result_artifact_result
                         ON result_artifacts (result_id);
                     CREATE TABLE IF NOT EXISTS result_diagnostics (
                         id            TEXT PRIMARY KEY,
                         result_id     TEXT NOT NULL,
                         owner_type    TEXT NOT NULL,
                         owner_id      TEXT NOT NULL,
                         diagnostic_id TEXT NOT NULL,
                         sequence      INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_result_diagnostic_owner
                         ON result_diagnostics (owner_type, owner_id);
                     CREATE TABLE IF NOT EXISTS result_provenance (
                         id            TEXT PRIMARY KEY,
                         result_id     TEXT NOT NULL,
                         owner_type    TEXT NOT NULL,
                         owner_id      TEXT NOT NULL,
                         provenance_id TEXT NOT NULL,
                         artifact_id   TEXT
                     );
                     CREATE INDEX IF NOT EXISTS idx_result_provenance_result
                         ON result_provenance (result_id);
                     CREATE INDEX IF NOT EXISTS idx_result_provenance_owner
                         ON result_provenance (owner_type, owner_id);",
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![3, "result-management"],
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
        }

        if current < 4 {
            // Migration v4 (JRX-M5-WF-107 §11.1, §11.3): artifact metadata +
            // publication bookkeeping. `artifacts` records the lifecycle row
            // (Pending/Staging/…/Available/Failed/Deleted/Corrupted) plus the
            // opaque `storage_ref`; `artifact_publications` is the idempotency
            // ledger so retries against the same `PublicationId` never create
            // a second physical file (§11.3, ART-012).
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS artifacts (
                         id             TEXT PRIMARY KEY,
                         task_id        TEXT NOT NULL,
                         artifact_type  TEXT NOT NULL,
                         role           TEXT NOT NULL,
                         format         TEXT NOT NULL,
                         display_name   TEXT NOT NULL,
                         status         TEXT NOT NULL,
                         content_hash   TEXT,
                         size_bytes     INTEGER,
                         storage_ref    TEXT,
                         publication_id TEXT,
                         created_at     INTEGER NOT NULL,
                         published_at   INTEGER,
                         version        INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_artifact_task_created
                         ON artifacts (task_id, created_at);
                     CREATE INDEX IF NOT EXISTS idx_artifact_task_type
                         ON artifacts (task_id, artifact_type);
                     CREATE INDEX IF NOT EXISTS idx_artifact_task_status
                         ON artifacts (task_id, status);
                     CREATE INDEX IF NOT EXISTS idx_artifact_content_hash
                         ON artifacts (content_hash);
                     CREATE TABLE IF NOT EXISTS artifact_publications (
                         id          TEXT PRIMARY KEY,
                         artifact_id TEXT NOT NULL,
                         status      TEXT NOT NULL,
                         staging_ref TEXT,
                         target_ref  TEXT,
                         attempt     INTEGER NOT NULL,
                         last_error  TEXT,
                         updated_at  INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_publication_status
                         ON artifact_publications (status);
                     CREATE INDEX IF NOT EXISTS idx_publication_artifact
                         ON artifact_publications (artifact_id);",
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![4, "artifact-integration"],
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
        }

        if current < 5 {
            // Migration v5 (JRX-M5-WF-108 §12.2, §12.3): unified diagnostics.
            // The context is denormalized into queryable columns (§12.3 warns
            // against leaning on JSON blobs for high-frequency Task/Class/
            // Method/Stage lookups); `diagnostic_links` records the same
            // associations as first-class rows for aggregation without a full
            // scan. Location and evidence stay JSON — they are opaque payloads
            // never used as filter keys.
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS diagnostics (
                         id                TEXT PRIMARY KEY,
                         code              TEXT NOT NULL,
                         category          TEXT NOT NULL,
                         severity          TEXT NOT NULL,
                         status            TEXT NOT NULL,
                         title             TEXT NOT NULL,
                         message           TEXT NOT NULL,
                         source            TEXT NOT NULL,
                         component_version TEXT NOT NULL,
                         rule_version      TEXT NOT NULL,
                         task_id           TEXT,
                         result_id         TEXT,
                         class_id          TEXT,
                         method_id         TEXT,
                         stage_id          TEXT,
                         artifact_id       TEXT,
                         correlation_id    TEXT,
                         location_json     TEXT,
                         evidence_json     TEXT NOT NULL,
                         fingerprint       TEXT NOT NULL,
                         created_at        INTEGER NOT NULL,
                         version           INTEGER NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_diag_code_created
                         ON diagnostics (code, created_at);
                     CREATE INDEX IF NOT EXISTS idx_diag_severity_created
                         ON diagnostics (severity, created_at);
                     CREATE INDEX IF NOT EXISTS idx_diag_category_created
                         ON diagnostics (category, created_at);
                     CREATE INDEX IF NOT EXISTS idx_diag_status_created
                         ON diagnostics (status, created_at);
                     CREATE INDEX IF NOT EXISTS idx_diag_task_created
                         ON diagnostics (task_id, created_at);
                     CREATE INDEX IF NOT EXISTS idx_diag_fingerprint
                         ON diagnostics (fingerprint);
                     CREATE TABLE IF NOT EXISTS diagnostic_links (
                         diagnostic_id TEXT NOT NULL,
                         owner_type    TEXT NOT NULL,
                         owner_id      TEXT NOT NULL,
                         relation_type TEXT NOT NULL,
                         created_at    INTEGER NOT NULL,
                         PRIMARY KEY (diagnostic_id, owner_type, owner_id, relation_type)
                     );
                     CREATE INDEX IF NOT EXISTS idx_diaglinks_owner
                         ON diagnostic_links (owner_type, owner_id);",
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![5, "diagnostics-integration"],
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
        }

        if current < 6 {
            // Migration v6 (JRX-M5-WF-109): project and input metadata.
            // The CLI runs one bootstrap per invocation, so the earlier
            // in-memory project/input stores cannot carry a project created by
            // one command into the next (§23 core acceptance). `projects.name`
            // is UNIQUE to preserve the create-time name-conflict invariant
            // (§5.5); `source_hash` is the JSON-encoded ContentHash, opaque and
            // never used as a filter key, so it stays a nullable TEXT column.
            connection
                .execute_batch(
                    "CREATE TABLE IF NOT EXISTS projects (
                         id              TEXT PRIMARY KEY,
                         name            TEXT NOT NULL UNIQUE,
                         description     TEXT,
                         workspace_path  TEXT,
                         created_at      INTEGER NOT NULL,
                         updated_at      INTEGER NOT NULL
                     );
                     CREATE TABLE IF NOT EXISTS inputs (
                         id            TEXT PRIMARY KEY,
                         project_id    TEXT NOT NULL,
                         source_kind   TEXT NOT NULL,
                         source_name   TEXT NOT NULL,
                         source_path   TEXT NOT NULL,
                         class_count   INTEGER,
                         source_hash   TEXT,
                         status        TEXT NOT NULL
                     );
                     CREATE INDEX IF NOT EXISTS idx_inputs_project
                         ON inputs (project_id, id);",
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![6, "project-input-persistence"],
                )
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "database.migrate".into(),
                    source: Box::new(DatabaseError::Open(source)),
                })?;
        }

        // Report the applied version; `version` mirrors the persisted row and
        // is only advanced after a successful migration.
        self.version.store(SCHEMA_VERSION, Ordering::Relaxed);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_migration_is_idempotent() {
        let database = SqliteDatabase::open_in_memory().expect("open");
        assert_eq!(database.schema_version(), 0);
        database.migrate().expect("first migrate");
        assert_eq!(database.schema_version(), SCHEMA_VERSION);
        database.migrate().expect("second migrate is a no-op");
        assert_eq!(database.schema_version(), SCHEMA_VERSION);
    }

    #[test]
    fn file_database_persists_schema_version() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("classveil.sqlite");
        {
            let database = SqliteDatabase::open(&path, 1000).expect("open");
            database.migrate().expect("migrate");
        }
        let reopened = SqliteDatabase::open(&path, 1000).expect("reopen");
        reopened.migrate().expect("migrate");
        assert_eq!(reopened.schema_version(), SCHEMA_VERSION);
    }
}
