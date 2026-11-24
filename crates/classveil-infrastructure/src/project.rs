//! SQLite-backed project & input persistence (JRX-M5-WF-109 §18, §23).
//!
//! The CLI bootstraps a fresh [`crate::ApplicationContext`] per invocation, so the
//! in-memory project/input stores introduced in WF-102 could never carry a
//! project created by one command into the next (`project create` then
//! `input register`/`decompile` in separate processes). These adapters persist
//! project and input metadata on the shared [`SqliteDatabase`] handle so the
//! documented single-binary workflow holds across process boundaries.
//!
//! Only metadata is stored — never class content. `source_kind`/`status` are
//! written as their serde variant names (mirroring the task store); the
//! optional `source_hash` is an opaque JSON payload that is never a filter key,
//! so it stays a nullable TEXT column (§9.3).

use std::sync::Arc;

use classveil_application::common::{
    InputId, InputSourceKind, InputStatus, Page, PageRequest, ProjectId, Timestamp,
};
use classveil_application::error::ApplicationError;
use classveil_application::input::ContentHash;
use classveil_application::repo::{InputRecord, InputRepository, ProjectRecord, ProjectRepository};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::database::SqliteDatabase;

/// Database-side failures keep their chain through `Repository`.
fn db_failed(operation: &'static str, source: rusqlite::Error) -> ApplicationError {
    ApplicationError::Repository {
        operation: operation.into(),
        source: Box::new(source),
    }
}

/// A JSON column could not be encoded on write; also reported as `Repository`.
fn encode_failed(operation: &'static str, source: serde_json::Error) -> ApplicationError {
    ApplicationError::Repository {
        operation: operation.into(),
        source: Box::new(source),
    }
}

/// A UNIQUE constraint violation surfaces the create-time conflict invariant
/// (§5.5) rather than a raw database error.
fn conflict_or_db_failed(
    operation: &'static str,
    column: &'static str,
    source: rusqlite::Error,
) -> ApplicationError {
    if let rusqlite::Error::SqliteFailure(_, Some(message)) = &source
        && message.contains(column)
    {
        return ApplicationError::Conflict {
            reason: format!("{column} already exists"),
        };
    }
    db_failed(operation, source)
}

/// Encodes a unit-style enum as its variant name for a TEXT column.
fn enum_to_text<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value)
        .unwrap_or_default()
        .trim_matches('"')
        .to_string()
}

/// Wraps a JSON/enum decode failure as a rusqlite error so row mappers can use
/// `?`; the underlying error stays reachable via the error chain.
fn decode_error(field: &'static str, source: serde_json::Error) -> rusqlite::Error {
    let _ = field;
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(source))
}

/// Decodes a variant-name TEXT column back into a unit-style enum.
fn text_to_enum<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(&format!("\"{text}\"")).map_err(|source| decode_error(field, source))
}

/// Decodes a JSON TEXT column back into a `DeserializeOwned` value.
fn text_to_json<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(text).map_err(|source| decode_error(field, source))
}

// Column layout of a `projects` row (matches the v6 migration in `database`).
const PROJECT_COLUMNS: &str = "id, name, description, workspace_path, created_at, updated_at";

/// Builds a `ProjectRecord` from a `projects` row using positional indices.
fn project_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProjectRecord> {
    Ok(ProjectRecord {
        id: ProjectId::from(row.get::<_, String>(0)?),
        name: row.get::<_, String>(1)?,
        description: row.get::<_, Option<String>>(2)?,
        workspace_path: row
            .get::<_, Option<String>>(3)?
            .map(std::path::PathBuf::from),
        created_at: Timestamp::from_unix_millis(row.get::<_, i64>(4)?),
        updated_at: Timestamp::from_unix_millis(row.get::<_, i64>(5)?),
    })
}

/// SQLite-backed [`ProjectRepository`] adapter.
pub struct SqliteProjectRepository {
    db: Arc<SqliteDatabase>,
}

impl SqliteProjectRepository {
    /// Builds the adapter over the shared database handle.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }
}

impl ProjectRepository for SqliteProjectRepository {
    fn create(&self, record: ProjectRecord) -> Result<(), ApplicationError> {
        let workspace_path = record
            .workspace_path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned());
        self.db.with_connection(|connection| {
            connection
                .execute(
                    "INSERT INTO projects (id, name, description, workspace_path, created_at, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        record.id.as_str(),
                        record.name,
                        record.description,
                        workspace_path,
                        record.created_at.as_unix_millis(),
                        record.updated_at.as_unix_millis(),
                    ],
                )
                .map_err(|source| {
                    conflict_or_db_failed("project.create", "projects.name", source)
                })?;
            Ok(())
        })
    }

    fn find(&self, id: &ProjectId) -> Result<Option<ProjectRecord>, ApplicationError> {
        let statement = format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE id = ?1;");
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(&statement)
                .map_err(|source| db_failed("project.find", source))?;
            statement
                .query_row(params![id.as_str()], project_from_row)
                .optional()
                .map_err(|source| db_failed("project.find", source))
        })
    }

    fn find_by_name(&self, name: &str) -> Result<Option<ProjectRecord>, ApplicationError> {
        let statement = format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE name = ?1;");
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(&statement)
                .map_err(|source| db_failed("project.find_by_name", source))?;
            statement
                .query_row(params![name], project_from_row)
                .optional()
                .map_err(|source| db_failed("project.find_by_name", source))
        })
    }

    fn update(&self, record: ProjectRecord) -> Result<(), ApplicationError> {
        let workspace_path = record
            .workspace_path
            .as_ref()
            .map(|path| path.to_string_lossy().into_owned());
        self.db.with_connection(|connection| {
            let changed = connection
                .execute(
                    "UPDATE projects SET name = ?2, description = ?3, workspace_path = ?4, updated_at = ?5 \
                     WHERE id = ?1",
                    params![
                        record.id.as_str(),
                        record.name,
                        record.description,
                        workspace_path,
                        record.updated_at.as_unix_millis(),
                    ],
                )
                .map_err(|source| {
                    conflict_or_db_failed("project.update", "projects.name", source)
                })?;
            if changed == 0 {
                return Err(ApplicationError::NotFound {
                    entity: "project",
                    id: record.id.to_string(),
                });
            }
            Ok(())
        })
    }

    fn delete(&self, id: &ProjectId) -> Result<(), ApplicationError> {
        self.db.with_connection(|connection| {
            connection
                .execute("DELETE FROM projects WHERE id = ?1", params![id.as_str()])
                .map_err(|source| db_failed("project.delete", source))?;
            Ok(())
        })
    }

    fn list(&self, page: PageRequest) -> Result<Page<ProjectRecord>, ApplicationError> {
        let page = page.clamped();
        let select =
            format!("SELECT {PROJECT_COLUMNS} FROM projects ORDER BY id LIMIT ?1 OFFSET ?2;");
        let count = "SELECT COUNT(*) FROM projects;";
        self.db.with_connection(|connection| {
            let total: i64 = connection
                .query_row(count, [], |row| row.get(0))
                .map_err(|source| db_failed("project.count", source))?;
            let mut statement = connection
                .prepare_cached(&select)
                .map_err(|source| db_failed("project.list", source))?;
            let rows = statement
                .query_map(
                    params![page.limit as i64, page.offset as i64],
                    project_from_row,
                )
                .map_err(|source| db_failed("project.list", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("project.list.row", source))?);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }
}

// Column layout of an `inputs` row (matches the v6 migration in `database`).
const INPUT_COLUMNS: &str =
    "id, project_id, source_kind, source_name, source_path, class_count, source_hash, status";

/// Builds an `InputRecord` from an `inputs` row using positional indices.
fn input_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<InputRecord> {
    let source_kind: InputSourceKind = text_to_enum("source_kind", &row.get::<_, String>(2)?)?;
    let status: InputStatus = text_to_enum("status", &row.get::<_, String>(7)?)?;
    let source_hash: Option<ContentHash> = match row.get::<_, Option<String>>(6)? {
        Some(text) => Some(text_to_json("source_hash", &text)?),
        None => None,
    };
    Ok(InputRecord {
        id: InputId::from(row.get::<_, String>(0)?),
        project_id: ProjectId::from(row.get::<_, String>(1)?),
        source_kind,
        source_name: row.get::<_, String>(3)?,
        source_path: std::path::PathBuf::from(row.get::<_, String>(4)?),
        class_count: row.get::<_, Option<i64>>(5)?.map(|count| count as u64),
        source_hash,
        status,
    })
}

/// SQLite-backed [`InputRepository`] adapter.
pub struct SqliteInputRepository {
    db: Arc<SqliteDatabase>,
}

impl SqliteInputRepository {
    /// Builds the adapter over the shared database handle.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }
}

impl InputRepository for SqliteInputRepository {
    fn create(&self, record: InputRecord) -> Result<(), ApplicationError> {
        let source_hash = record
            .source_hash
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|source| encode_failed("input.encode_hash", source))?;
        self.db.with_connection(|connection| {
            connection
                .execute(
                    "INSERT INTO inputs (id, project_id, source_kind, source_name, source_path, class_count, source_hash, status) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        record.id.as_str(),
                        record.project_id.as_str(),
                        enum_to_text(&record.source_kind),
                        record.source_name,
                        record.source_path.to_string_lossy(),
                        record.class_count.map(|count| count as i64),
                        source_hash,
                        enum_to_text(&record.status),
                    ],
                )
                .map_err(|source| db_failed("input.create", source))?;
            Ok(())
        })
    }

    fn find(&self, id: &InputId) -> Result<Option<InputRecord>, ApplicationError> {
        let statement = format!("SELECT {INPUT_COLUMNS} FROM inputs WHERE id = ?1;");
        self.db.with_connection(|connection| {
            let mut statement = connection
                .prepare_cached(&statement)
                .map_err(|source| db_failed("input.find", source))?;
            statement
                .query_row(params![id.as_str()], input_from_row)
                .optional()
                .map_err(|source| db_failed("input.find", source))
        })
    }

    fn list_by_project(
        &self,
        project_id: &ProjectId,
        page: PageRequest,
    ) -> Result<Page<InputRecord>, ApplicationError> {
        let page = page.clamped();
        let select = format!(
            "SELECT {INPUT_COLUMNS} FROM inputs WHERE project_id = ?1 ORDER BY id LIMIT ?2 OFFSET ?3;"
        );
        let count = "SELECT COUNT(*) FROM inputs WHERE project_id = ?1;";
        self.db.with_connection(|connection| {
            let total: i64 = connection
                .query_row(count, params![project_id.as_str()], |row| row.get(0))
                .map_err(|source| db_failed("input.count", source))?;
            let mut statement = connection
                .prepare_cached(&select)
                .map_err(|source| db_failed("input.list", source))?;
            let rows = statement
                .query_map(
                    params![project_id.as_str(), page.limit as i64, page.offset as i64],
                    input_from_row,
                )
                .map_err(|source| db_failed("input.list", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("input.list.row", source))?);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }

    fn update(&self, record: InputRecord) -> Result<(), ApplicationError> {
        let source_hash = record
            .source_hash
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|source| encode_failed("input.encode_hash", source))?;
        self.db.with_connection(|connection| {
            connection
                .execute(
                    "UPDATE inputs SET project_id = ?2, source_kind = ?3, source_name = ?4, \
                     source_path = ?5, class_count = ?6, source_hash = ?7, status = ?8 WHERE id = ?1",
                    params![
                        record.id.as_str(),
                        record.project_id.as_str(),
                        enum_to_text(&record.source_kind),
                        record.source_name,
                        record.source_path.to_string_lossy(),
                        record.class_count.map(|count| count as i64),
                        source_hash,
                        enum_to_text(&record.status),
                    ],
                )
                .map_err(|source| db_failed("input.update", source))?;
            Ok(())
        })
    }

    fn delete(&self, id: &InputId) -> Result<(), ApplicationError> {
        self.db.with_connection(|connection| {
            connection
                .execute("DELETE FROM inputs WHERE id = ?1", params![id.as_str()])
                .map_err(|source| db_failed("input.delete", source))?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use classveil_application::bootstrap::DatabasePort;
    use classveil_application::common::ProjectId;

    fn database() -> Arc<SqliteDatabase> {
        let db = Arc::new(SqliteDatabase::open_in_memory().expect("open"));
        db.migrate().expect("migrate");
        db
    }

    fn project(id: &str, name: &str) -> ProjectRecord {
        ProjectRecord {
            id: ProjectId::from(id),
            name: name.to_string(),
            description: Some("desc".into()),
            workspace_path: Some(std::path::PathBuf::from("/tmp/ws")),
            created_at: Timestamp::from_unix_millis(10),
            updated_at: Timestamp::from_unix_millis(20),
        }
    }

    #[test]
    fn project_roundtrip_and_conflict() {
        let repo = SqliteProjectRepository::new(database());
        repo.create(project("prj-1", "alpha")).expect("create");
        let found = repo.find(&ProjectId::from("prj-1")).expect("find");
        assert_eq!(found.expect("row").name, "alpha");
        assert_eq!(
            repo.find_by_name("alpha").expect("by-name").map(|r| r.id),
            Some(ProjectId::from("prj-1"))
        );
        // §5.5 name conflict on create.
        let err = repo.create(project("prj-2", "alpha")).expect_err("dup");
        assert!(matches!(err, ApplicationError::Conflict { .. }));
    }

    #[test]
    fn project_update_missing_is_not_found() {
        let repo = SqliteProjectRepository::new(database());
        let err = repo
            .update(project("prj-missing", "ghost"))
            .expect_err("update");
        assert!(matches!(err, ApplicationError::NotFound { .. }));
    }

    #[test]
    fn project_list_is_ordered_and_paged() {
        let repo = SqliteProjectRepository::new(database());
        repo.create(project("prj-2", "beta")).expect("create 2");
        repo.create(project("prj-1", "alpha")).expect("create 1");
        let page = repo.list(PageRequest::first(10)).expect("list");
        assert_eq!(page.total, 2);
        assert_eq!(page.items[0].id, ProjectId::from("prj-1"));
    }

    #[test]
    fn input_roundtrip_preserves_hash_and_status() {
        let db = database();
        SqliteProjectRepository::new(Arc::clone(&db))
            .create(project("prj-1", "alpha"))
            .expect("project");
        let inputs = SqliteInputRepository::new(Arc::clone(&db));
        let record = InputRecord {
            id: InputId::from("in-1"),
            project_id: ProjectId::from("prj-1"),
            source_kind: InputSourceKind::JarArchive,
            source_name: "app.jar".into(),
            source_path: std::path::PathBuf::from("/tmp/app.jar"),
            class_count: Some(42),
            source_hash: Some(ContentHash {
                algorithm: classveil_application::input::HashAlgorithm::Sha256,
                value: "abcd".into(),
            }),
            status: InputStatus::Ready,
        };
        inputs.create(record.clone()).expect("create");
        let found = inputs.find(&InputId::from("in-1")).expect("find");
        assert_eq!(found.expect("row"), record);
        let page = inputs
            .list_by_project(&ProjectId::from("prj-1"), PageRequest::first(10))
            .expect("list");
        assert_eq!(page.total, 1);
    }
}
