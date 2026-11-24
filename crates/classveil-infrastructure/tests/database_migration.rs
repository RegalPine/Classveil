//! M7-WF-01 database migration and failure-path tests (JRX-TECH-011 §10,
//! JRX-TECH-017 §21.2 Infrastructure).
//!
//! The published promise is that *any* older Classveil database upgrades in
//! place: `SqliteDatabase::migrate()` is incremental over `schema_migrations`,
//! so a file written by the v1..v5 sequence must reach the current schema
//! without data loss. These tests rewind a fully migrated database to each
//! historical version — dropping exactly the tables that version did not yet
//! have — and then run the production migration, which is the only faithful way
//! to exercise the upgrade branches without shipping stale binary fixtures.

use std::path::Path;

use classveil_application::bootstrap::DatabasePort;
use classveil_application::error::ApplicationError;
use classveil_infrastructure::database::{DatabaseError, SqliteDatabase};
use rusqlite::Connection;

/// Newest schema version this build can apply.
const CURRENT: i64 = 6;

/// Turns a SQLite failure into the test-local error the port expects.
fn io_error(source: rusqlite::Error) -> ApplicationError {
    ApplicationError::Internal {
        reason: format!("test fixture sql failed: {source}"),
    }
}

/// Tables introduced by each migration version (JRX-TECH-011 §8).
fn tables_of(version: i64) -> &'static [&'static str] {
    match version {
        2 => &["tasks", "task_events", "task_dispatches"],
        3 => &[
            "task_results",
            "class_results",
            "method_results",
            "result_artifacts",
            "result_diagnostics",
            "result_provenance",
        ],
        4 => &["artifacts", "artifact_publications"],
        5 => &["diagnostics", "diagnostic_links"],
        6 => &["projects", "inputs"],
        _ => &[],
    }
}

fn table_exists(database: &SqliteDatabase, name: &str) -> bool {
    database
        .with_connection(|connection: &Connection| {
            let found: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [name],
                    |row| row.get(0),
                )
                .map_err(io_error)?;
            Ok(found > 0)
        })
        .expect("sqlite_master readable")
}

fn applied_versions(database: &SqliteDatabase) -> Vec<i64> {
    database
        .with_connection(|connection: &Connection| {
            let mut statement = connection
                .prepare("SELECT version FROM schema_migrations ORDER BY version")
                .map_err(io_error)?;
            let rows = statement
                .query_map([], |row| row.get::<_, i64>(0))
                .map_err(io_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(io_error)?;
            Ok(rows)
        })
        .expect("schema_migrations readable")
}

/// Rewinds `database` to the schema state of `version`, keeping its rows.
fn rewind_to(database: &SqliteDatabase, version: i64) {
    database
        .with_connection(|connection: &Connection| {
            connection
                .execute(
                    "DELETE FROM schema_migrations WHERE version > ?1",
                    [version],
                )
                .map_err(io_error)?;
            for later in (version + 1)..=CURRENT {
                for table in tables_of(later) {
                    connection
                        .execute_batch(&format!("DROP TABLE IF EXISTS {table};"))
                        .map_err(io_error)?;
                }
            }
            Ok(())
        })
        .expect("rewind to the historical schema must succeed");
}

/// §10.2: a v1..v5 database migrates to the current schema and keeps the rows
/// that were written before the upgrade.
#[test]
fn every_historical_schema_version_upgrades_in_place() {
    for version in 1..=5 {
        let database = SqliteDatabase::open_in_memory().expect("open");
        database.migrate().expect("full migrate");
        if version >= 2 {
            database
                .with_connection(|connection: &Connection| {
                    connection
                        .execute(
                            "INSERT INTO tasks (id, project_id, input_id, task_type, status, \
                             pipeline_version, options_json, progress_json, version, created_at) \
                             VALUES ('task-1', 'project-1', 'input-1', 'decompile', 'queued', \
                                     '1', '{}', '{}', 1, 1700000000)",
                            [],
                        )
                        .map_err(io_error)?;
                    Ok(())
                })
                .expect("seed task row");
        }
        rewind_to(&database, version);
        assert_eq!(
            applied_versions(&database),
            (1..=version).collect::<Vec<_>>(),
            "rewinding to v{version} must stamp exactly versions 1..={version}"
        );
        for later in (version + 1)..=CURRENT {
            for table in tables_of(later) {
                assert!(
                    !table_exists(&database, table),
                    "v{version} must not already carry {table}"
                );
            }
        }

        database
            .migrate()
            .unwrap_or_else(|error| panic!("upgrading from v{version} failed: {error}"));

        assert_eq!(database.schema_version(), CURRENT);
        assert_eq!(
            applied_versions(&database),
            vec![1, 2, 3, 4, 5, 6],
            "upgrading from v{version} must stamp every version exactly once"
        );
        for owned in 2..=CURRENT {
            for table in tables_of(owned) {
                assert!(
                    table_exists(&database, table),
                    "upgrading from v{version} must create {table}"
                );
            }
        }
        if version >= 2 {
            let survived: i64 = database
                .with_connection(|connection: &Connection| -> Result<i64, ApplicationError> {
                    connection
                        .query_row(
                            "SELECT COUNT(*) FROM tasks WHERE id = 'task-1'",
                            [],
                            |row| row.get(0),
                        )
                        .map_err(io_error)
                })
                .expect("seed row counted");
            assert_eq!(survived, 1, "an upgrade must never rewrite task rows");
        }
    }
}

/// §10.4: an unusable bookkeeping table surfaces a mapped port failure instead
/// of a panic, so bootstrap can report `CV-INF-DB-001`.
#[test]
fn a_broken_bookkeeping_table_fails_the_migration() {
    let database = SqliteDatabase::open_in_memory().expect("open");
    database
        .with_connection(|connection: &Connection| {
            connection
                .execute_batch(
                    "DROP TABLE IF EXISTS schema_migrations;
                     CREATE TABLE schema_migrations (id INTEGER);",
                )
                .map_err(io_error)?;
            Ok(())
        })
        .expect("corrupted bookkeeping");
    let error = database.migrate().expect_err("migration must fail");
    assert_eq!(error.code(), "CV-APP-PRT-001");
    match &error {
        ApplicationError::PortFailed { operation, source } => {
            assert_eq!(operation, "database.migrate");
            assert!(
                source.downcast_ref::<DatabaseError>().is_some(),
                "the SQLite failure must stay reachable in the error chain"
            );
            assert_eq!(
                source.to_string(),
                "could not open the SQLite database",
                "a failed migration statement carries CV-INF-DB-001"
            );
        }
        other => panic!("expected a port failure, got {other:?}"),
    }
}

/// A path whose parent directory is missing maps to `DatabaseError::Open`.
#[test]
fn opening_below_a_missing_directory_fails() {
    let dir = tempfile::tempdir().expect("temp dir");
    let missing: &Path = &dir.path().join("no-such-dir").join("classveil.sqlite");
    let error = match SqliteDatabase::open(missing, 1000) {
        Ok(_) => panic!("opening below a missing directory must fail"),
        Err(error) => error,
    };
    assert_eq!(error.code(), "CV-INF-DB-001");
    assert!(matches!(error, DatabaseError::Open(_)));
}

/// `with_connection` forwards the closure error unchanged and keeps the
/// single-writer handle usable for the next call.
#[test]
fn closure_errors_pass_through_the_connection_wrapper() {
    let database = SqliteDatabase::open_in_memory().expect("open");
    let error = database
        .with_connection(|_| -> Result<(), ApplicationError> {
            Err(ApplicationError::Validation {
                reason: "rejected by the caller".to_string(),
            })
        })
        .expect_err("the closure error must not be swallowed");
    assert_eq!(error.code(), "CV-APP-VAL-001");
    database
        .migrate()
        .expect("the connection stays usable afterwards");
}
