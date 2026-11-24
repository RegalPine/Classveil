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
const SCHEMA_VERSION: i64 = 2;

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
