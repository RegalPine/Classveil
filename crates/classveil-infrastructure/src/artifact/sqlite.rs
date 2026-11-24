//! SQLite artifact persistence adapters (JRX-M5-WF-107 §11.1, §11.3, §16.1).
//!
//! Two ports land on the shared [`SqliteDatabase`] handle:
//! - [`SqliteArtifactLifecycleRepository`] owns the `artifacts` table and
//!   honours optimistic locking via `WHERE version = expected` so a stale
//!   writer never clobbers a fresh transition (§11.1, ART-013).
//! - [`SqliteArtifactPublicationRepository`] owns the `artifact_publications`
//!   idempotency ledger (§11.3) and lists in-flight rows for §16 recovery.
//!
//! Rows are written with parameterized statements; the enum TEXT columns
//! mirror the Application variant names 1:1 so decode never reorders or
//! reinterprets state.

use std::sync::Arc;

use classveil_application::artifact::{
    Artifact, ArtifactFormat, ArtifactLifecycleRepository, ArtifactPublicationRepository,
    ArtifactQuery, ArtifactReferenceCheck, ArtifactRole, ArtifactStatus, ArtifactStorageRef,
    ArtifactType, DisplayName, PublicationRecord, PublicationStatus,
};
use classveil_application::common::PublicationId;
use classveil_application::common::{ArtifactId, TaskId, Timestamp};
use classveil_application::error::ApplicationError;
use classveil_application::input::{ContentHash, HashAlgorithm};
use rusqlite::OptionalExtension;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde::de::Error as _;
use thiserror::Error;

use crate::database::SqliteDatabase;

/// Artifact persistence adapter failures.
#[derive(Debug, Error)]
pub enum SqliteArtifactError {
    /// A lifecycle update did not land because the row version had advanced.
    #[error("artifact optimistic lock failed for {artifact_id} (expected version {expected})")]
    VersionConflict { artifact_id: String, expected: u64 },
    /// A persisted enum/JSON column could not be decoded back into the domain.
    #[error("artifact column decode failed: {field}")]
    Decode {
        field: &'static str,
        #[source]
        source: serde_json::Error,
    },
    /// The artifact row vanished between check and update.
    #[error("artifact row missing during update: {artifact_id}")]
    Missing { artifact_id: String },
}

impl SqliteArtifactError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::VersionConflict { .. } => "CV-INF-ART-005",
            Self::Decode { .. } => "CV-INF-ART-006",
            Self::Missing { .. } => "CV-INF-ART-007",
        }
    }
}

// --- Converter helpers -----------------------------------------------------

fn repo_failed(
    operation: &'static str,
    source: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> ApplicationError {
    ApplicationError::Repository {
        operation: operation.into(),
        source: source.into(),
    }
}

fn db_failed(operation: &'static str, source: rusqlite::Error) -> ApplicationError {
    repo_failed(operation, source)
}

fn decode_error(field: &'static str, source: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        Box::new(SqliteArtifactError::Decode { field, source }),
    )
}

fn enum_to_text<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value)
        .unwrap_or_default()
        .trim_matches('"')
        .to_string()
}

fn text_to_enum<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(&format!("\"{text}\"")).map_err(|source| decode_error(field, source))
}

// --- Lifecycle repository --------------------------------------------------

/// SQLite-backed implementation of [`ArtifactLifecycleRepository`].
pub struct SqliteArtifactLifecycleRepository {
    database: Arc<SqliteDatabase>,
}

impl SqliteArtifactLifecycleRepository {
    /// Wraps the shared [`SqliteDatabase`] handle.
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }
}

const ARTIFACT_SELECT: &str = "SELECT id, task_id, artifact_type, role, format, display_name, \
     status, content_hash, size_bytes, storage_ref, publication_id, created_at, published_at, \
     version FROM artifacts";

impl ArtifactLifecycleRepository for SqliteArtifactLifecycleRepository {
    fn insert(&self, artifact: &Artifact) -> Result<(), ApplicationError> {
        let id = artifact.id.as_str().to_string();
        let task_id = artifact.task_id.as_str().to_string();
        let artifact_type = enum_to_text(&artifact.artifact_type);
        let role = enum_to_text(&artifact.role);
        let format = enum_to_text(&artifact.format);
        let display_name = artifact.display_name.as_str().to_string();
        let status = enum_to_text(&artifact.status);
        let content_hash = artifact.content_hash.as_ref().map(hash_to_text);
        let size_bytes = artifact.size_bytes.map(|v| v as i64);
        let storage_ref = artifact
            .storage_ref
            .as_ref()
            .map(|reference| reference.as_str().to_string());
        let publication_id = artifact
            .publication_id
            .as_ref()
            .map(|pid| pid.as_str().to_string());
        let created_at = artifact.created_at.as_unix_millis();
        let published_at = artifact.published_at.map(|t| t.as_unix_millis());
        let version: i64 = artifact.version as i64;
        self.database.with_connection(move |connection| {
            connection
                .execute(
                    "INSERT INTO artifacts (id, task_id, artifact_type, role, format, display_name, \
                        status, content_hash, size_bytes, storage_ref, publication_id, created_at, \
                        published_at, version) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                    rusqlite::params![
                        id, task_id, artifact_type, role, format, display_name, status,
                        content_hash, size_bytes, storage_ref, publication_id, created_at,
                        published_at, version,
                    ],
                )
                .map_err(|source| db_failed("artifact.insert", source))?;
            Ok(())
        })
    }

    fn find_by_id(&self, id: &ArtifactId) -> Result<Option<Artifact>, ApplicationError> {
        let id = id.as_str().to_string();
        self.database.with_connection(move |connection| {
            let sql = format!("{ARTIFACT_SELECT} WHERE id = ?1");
            let row = connection
                .query_row(&sql, rusqlite::params![id], artifact_from_row)
                .optional()
                .map_err(|source| db_failed("artifact.find", source))?;
            Ok(row)
        })
    }

    fn update_with_version(&self, artifact: &Artifact) -> Result<(), ApplicationError> {
        let expected = artifact.version.saturating_sub(1) as i64;
        let id = artifact.id.as_str().to_string();
        let status = enum_to_text(&artifact.status);
        let content_hash = artifact.content_hash.as_ref().map(hash_to_text);
        let size_bytes = artifact.size_bytes.map(|v| v as i64);
        let storage_ref = artifact
            .storage_ref
            .as_ref()
            .map(|reference| reference.as_str().to_string());
        let published_at = artifact.published_at.map(|t| t.as_unix_millis());
        let new_version = artifact.version as i64;
        let display_name = artifact.display_name.as_str().to_string();
        let role = enum_to_text(&artifact.role);
        let affected = self.database.with_connection(move |connection| {
            let affected = connection
                .execute(
                    "UPDATE artifacts SET status = ?2, content_hash = ?3, size_bytes = ?4, \
                        storage_ref = ?5, published_at = ?6, version = ?7, display_name = ?8, \
                        role = ?9 \
                     WHERE id = ?1 AND version = ?10",
                    rusqlite::params![
                        id,
                        status,
                        content_hash,
                        size_bytes,
                        storage_ref,
                        published_at,
                        new_version,
                        display_name,
                        role,
                        expected,
                    ],
                )
                .map_err(|source| db_failed("artifact.update", source))?;
            Ok(affected)
        })?;
        if affected == 1 {
            return Ok(());
        }
        // Either the row vanished (NotFound) or another writer advanced the
        // version (Conflict). ART-013 must be able to tell them apart.
        let exists: bool = self.database.with_connection({
            let id = artifact.id.as_str().to_string();
            move |connection| {
                let count: i64 = connection
                    .query_row(
                        "SELECT COUNT(*) FROM artifacts WHERE id = ?1",
                        rusqlite::params![id],
                        |row| row.get(0),
                    )
                    .map_err(|source| db_failed("artifact.update.exists", source))?;
                Ok(count > 0)
            }
        })?;
        if exists {
            Err(repo_failed(
                "artifact.update",
                SqliteArtifactError::VersionConflict {
                    artifact_id: artifact.id.to_string(),
                    expected: expected as u64,
                },
            ))
        } else {
            Err(repo_failed(
                "artifact.update",
                SqliteArtifactError::Missing {
                    artifact_id: artifact.id.to_string(),
                },
            ))
        }
    }

    fn list_by_task(
        &self,
        task_id: &TaskId,
        query: ArtifactQuery,
    ) -> Result<classveil_application::common::Page<Artifact>, ApplicationError> {
        let task_id = task_id.as_str().to_string();
        let page = query.page.clamped();
        let type_filter = query.artifact_type.map(|value| enum_to_text(&value));
        let role_filter = query.role.map(|value| enum_to_text(&value));
        let status_filter = query.status.map(|value| enum_to_text(&value));
        self.database.with_connection(move |connection| {
            let mut where_parts: Vec<String> = vec!["task_id = ?1".into()];
            let mut bound: Vec<Box<dyn rusqlite::types::ToSql>> = vec![Box::new(task_id)];
            if let Some(value) = type_filter {
                bound.push(Box::new(value));
                where_parts.push(format!("artifact_type = ?{}", bound.len()));
            }
            if let Some(value) = role_filter {
                bound.push(Box::new(value));
                where_parts.push(format!("role = ?{}", bound.len()));
            }
            if let Some(value) = status_filter {
                bound.push(Box::new(value));
                where_parts.push(format!("status = ?{}", bound.len()));
            }
            let where_sql = where_parts.join(" AND ");
            let refs: Vec<&dyn rusqlite::types::ToSql> =
                bound.iter().map(|v| v.as_ref()).collect();
            let total: i64 = connection
                .query_row(
                    &format!("SELECT COUNT(*) FROM artifacts WHERE {where_sql}"),
                    rusqlite::params_from_iter(refs.iter()),
                    |row| row.get(0),
                )
                .map_err(|source| db_failed("artifact.list.count", source))?;
            let sql = format!(
                "{ARTIFACT_SELECT} WHERE {where_sql} ORDER BY created_at ASC, id ASC LIMIT ?{} OFFSET ?{}",
                bound.len() + 1,
                bound.len() + 2,
            );
            let limit = i64::from(page.limit);
            let offset = page.offset as i64;
            let mut refs = bound.iter().map(|v| v.as_ref() as &dyn rusqlite::types::ToSql).collect::<Vec<_>>();
            refs.push(&limit);
            refs.push(&offset);
            let mut statement = connection
                .prepare(&sql)
                .map_err(|source| db_failed("artifact.list.prepare", source))?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(refs.iter()), artifact_from_row)
                .map_err(|source| db_failed("artifact.list.query", source))?;
            let mut items = Vec::with_capacity(page.limit as usize);
            for row in rows {
                items.push(row.map_err(|source| db_failed("artifact.list.row", source))?);
            }
            Ok(classveil_application::common::Page::new(items, total as u64, page))
        })
    }
}

// --- Publication repository ------------------------------------------------

/// SQLite-backed implementation of [`ArtifactPublicationRepository`].
pub struct SqliteArtifactPublicationRepository {
    database: Arc<SqliteDatabase>,
}

impl SqliteArtifactPublicationRepository {
    /// Wraps the shared [`SqliteDatabase`] handle.
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }
}

const PUBLICATION_SELECT: &str = "SELECT id, artifact_id, status, staging_ref, target_ref, \
     attempt, last_error, updated_at FROM artifact_publications";

impl ArtifactPublicationRepository for SqliteArtifactPublicationRepository {
    fn save(&self, record: &PublicationRecord) -> Result<(), ApplicationError> {
        let id = record.id.as_str().to_string();
        let artifact_id = record.artifact_id.as_str().to_string();
        let status = enum_to_text(&record.status);
        let staging_ref = record.staging_ref.clone();
        let target_ref = record
            .target_ref
            .as_ref()
            .map(|reference| reference.as_str().to_string());
        let attempt = record.attempt as i64;
        let last_error = record.last_error.clone();
        let updated_at = record.updated_at.as_unix_millis();
        self.database.with_connection(move |connection| {
            connection
                .execute(
                    "INSERT INTO artifact_publications (id, artifact_id, status, staging_ref, \
                        target_ref, attempt, last_error, updated_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                     ON CONFLICT(id) DO UPDATE SET status = excluded.status, \
                        staging_ref = excluded.staging_ref, target_ref = excluded.target_ref, \
                        attempt = excluded.attempt, last_error = excluded.last_error, \
                        updated_at = excluded.updated_at",
                    rusqlite::params![
                        id,
                        artifact_id,
                        status,
                        staging_ref,
                        target_ref,
                        attempt,
                        last_error,
                        updated_at,
                    ],
                )
                .map_err(|source| db_failed("publication.save", source))?;
            Ok(())
        })
    }

    fn find(&self, id: &PublicationId) -> Result<Option<PublicationRecord>, ApplicationError> {
        let id = id.as_str().to_string();
        self.database.with_connection(move |connection| {
            let sql = format!("{PUBLICATION_SELECT} WHERE id = ?1");
            let row = connection
                .query_row(&sql, rusqlite::params![id], publication_from_row)
                .optional()
                .map_err(|source| db_failed("publication.find", source))?;
            Ok(row)
        })
    }

    fn list_in_flight(&self) -> Result<Vec<PublicationRecord>, ApplicationError> {
        self.database.with_connection(|connection| {
            let sql = format!(
                "{PUBLICATION_SELECT} WHERE status IN ('Pending', 'Staging', 'Validating', 'Publishing') \
                 ORDER BY updated_at ASC, id ASC"
            );
            let mut statement = connection
                .prepare(&sql)
                .map_err(|source| db_failed("publication.list_in_flight.prepare", source))?;
            let rows = statement
                .query_map([], publication_from_row)
                .map_err(|source| db_failed("publication.list_in_flight.query", source))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|source| db_failed("publication.list_in_flight.row", source))?);
            }
            Ok(out)
        })
    }
}

// --- Row mappers -----------------------------------------------------------

fn hash_to_text(hash: &ContentHash) -> String {
    let _ = hash.algorithm;
    hash.value.clone()
}

fn parse_hash(text: &str) -> Result<ContentHash, rusqlite::Error> {
    Ok(ContentHash {
        algorithm: HashAlgorithm::Sha256,
        value: text.to_string(),
    })
}

fn artifact_from_row(row: &rusqlite::Row<'_>) -> Result<Artifact, rusqlite::Error> {
    let id: String = row.get(0)?;
    let task_id: String = row.get(1)?;
    let artifact_type: ArtifactType = text_to_enum("artifact_type", &row.get::<_, String>(2)?)?;
    let role: ArtifactRole = text_to_enum("role", &row.get::<_, String>(3)?)?;
    let format: ArtifactFormat = text_to_enum("format", &row.get::<_, String>(4)?)?;
    let display_name_raw: String = row.get(5)?;
    let status: ArtifactStatus = text_to_enum("status", &row.get::<_, String>(6)?)?;
    let content_hash_text: Option<String> = row.get(7)?;
    let size_bytes: Option<i64> = row.get(8)?;
    let storage_ref_text: Option<String> = row.get(9)?;
    let publication_id: Option<String> = row.get(10)?;
    let created_at: i64 = row.get(11)?;
    let published_at: Option<i64> = row.get(12)?;
    let version: i64 = row.get(13)?;
    Ok(Artifact {
        id: ArtifactId::from(id.as_str()),
        task_id: TaskId::from(task_id.as_str()),
        artifact_type,
        role,
        format,
        display_name: DisplayName::new(display_name_raw).map_err(|_| {
            decode_error(
                "display_name",
                serde_json::Error::custom("stored display name fails traversal check"),
            )
        })?,
        status,
        content_hash: match content_hash_text.as_deref() {
            Some(text) => Some(parse_hash(text)?),
            None => None,
        },
        size_bytes: size_bytes.map(|v| v as u64),
        storage_ref: storage_ref_text.map(ArtifactStorageRef::new),
        publication_id: publication_id.map(|value| PublicationId::from(value.as_str())),
        created_at: Timestamp::from_unix_millis(created_at),
        published_at: published_at.map(Timestamp::from_unix_millis),
        version: version as u64,
    })
}

fn publication_from_row(row: &rusqlite::Row<'_>) -> Result<PublicationRecord, rusqlite::Error> {
    let id: String = row.get(0)?;
    let artifact_id: String = row.get(1)?;
    let status: PublicationStatus = text_to_enum("status", &row.get::<_, String>(2)?)?;
    let staging_ref: Option<String> = row.get(3)?;
    let target_ref: Option<String> = row.get(4)?;
    let attempt: i64 = row.get(5)?;
    let last_error: Option<String> = row.get(6)?;
    let updated_at: i64 = row.get(7)?;
    Ok(PublicationRecord {
        id: PublicationId::from(id.as_str()),
        artifact_id: ArtifactId::from(artifact_id.as_str()),
        status,
        staging_ref,
        target_ref: target_ref.map(ArtifactStorageRef::new),
        attempt: attempt as u64,
        last_error,
        updated_at: Timestamp::from_unix_millis(updated_at),
    })
}

// --- Reference check -------------------------------------------------------

/// Answers whether any live Result still links the given artifact by scanning
/// the WF-106 `result_artifacts` association table (§15.2, ART-011).
pub struct SqliteArtifactReferenceCheck {
    database: Arc<SqliteDatabase>,
}

impl SqliteArtifactReferenceCheck {
    /// Wraps the shared [`SqliteDatabase`] handle.
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }
}

impl ArtifactReferenceCheck for SqliteArtifactReferenceCheck {
    fn is_referenced(&self, artifact_id: &ArtifactId) -> Result<bool, ApplicationError> {
        let id = artifact_id.as_str().to_string();
        self.database.with_connection(move |connection| {
            let count: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM result_artifacts WHERE artifact_id = ?1",
                    rusqlite::params![id],
                    |row| row.get(0),
                )
                .map_err(|source| db_failed("artifact.reference_check", source))?;
            Ok(count > 0)
        })
    }
}
