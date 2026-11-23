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
const SCHEMA_VERSION: i64 = 1;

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

        if current < SCHEMA_VERSION {
            // Migration v1: baseline bookkeeping table only. Domain tables are
            // introduced by their own work packages (WF-105/106/107).
            connection
                .execute(
                    "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                    rusqlite::params![SCHEMA_VERSION, "bootstrap"],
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
