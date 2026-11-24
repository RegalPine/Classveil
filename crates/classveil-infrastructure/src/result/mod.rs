//! SQLite-backed structured Result persistence (JRX-M5-WF-106 §8, §9, §16).
//!
//! The single [`SqliteResultRepository`] implements both Application result
//! ports — persistence and query — against the shared [`SqliteDatabase`]
//! handle. It honours the specification's persistence invariants:
//! - a whole [`TaskResultSnapshot`] (header + classes + methods + associations)
//!   commits in one transaction, so a published result is never half-written
//!   (§16.2, RES-015);
//! - the header is keyed uniquely by the producing task, so distinct tasks
//!   never overwrite one another and a re-publish is an idempotent replacement,
//!   never a duplicate (§14.3, §15.3, RES-011/012);
//! - Artifacts, Diagnostics and Provenance are stored *by reference* only, never
//!   as copied content (§2.2, §9.4–§9.6);
//! - queries are parameterized, sort is a fixed whitelist and pagination is
//!   bounded, so no scan is unbounded and no filter string is concatenated
//!   into SQL (§10.5, §11).

use std::sync::Arc;

use classveil_application::common::{
    ArtifactId, ArtifactKind, ClassResultId, DiagnosticId, InputId, MethodResultId, Page, ResultId,
    TaskId, Timestamp,
};
use classveil_application::error::ApplicationError;
use classveil_application::result::{
    ArtifactReference, ArtifactRole, ClassResult, ClassResultQuery, ClassResultStatus,
    ClassResultSummary, DiagnosticsSummary, MethodIdentity, MethodResult, MethodResultQuery,
    MethodResultStatus, MethodSummary, QualitySummary, ResultOwnerType, ResultQuery,
    ResultQueryRepository, ResultRepository, ResultSummary, TaskResult, TaskResultSnapshot,
};
use rusqlite::types::{ToSql, Value};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::database::SqliteDatabase;

/// Result persistence adapter failures.
#[derive(Debug, Error)]
pub enum ResultError {
    /// A JSON column could not be encoded on write.
    #[error("could not encode persisted result field: {field}")]
    Encode {
        /// Which field failed to serialize.
        field: &'static str,
        /// Original serialization error.
        #[source]
        source: serde_json::Error,
    },
    /// A JSON/TEXT column could not be decoded on read.
    #[error("could not decode persisted result field: {field}")]
    Decode {
        /// Which field failed to deserialize.
        field: &'static str,
        /// Original deserialization error.
        #[source]
        source: serde_json::Error,
    },
    /// An association write did not land, which would leave a result without
    /// the reference it claims (§16.1, RES-015).
    #[error("result association invariant failed: {reason}")]
    Association {
        /// Human-readable reason.
        reason: &'static str,
    },
}

impl ResultError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Encode { .. } => "CV-INF-RSLT-001",
            Self::Decode { .. } => "CV-INF-RSLT-002",
            Self::Association { .. } => "CV-INF-RSLT-003",
        }
    }
}

// --- Converter helpers (mirrors the task adapter, kept local) --------------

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

/// Encodes a `Serialize` value into a JSON TEXT column.
fn json_to_text<T: Serialize>(field: &'static str, value: &T) -> Result<String, ApplicationError> {
    serde_json::to_string(value)
        .map_err(|source| repository_failed("result.encode", ResultError::Encode { field, source }))
}

/// Wraps a JSON/enum decode failure as a rusqlite error so row mappers can use
/// `?`; the underlying [`ResultError`] stays reachable via the error chain.
fn decode_error(field: &'static str, source: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        Box::new(ResultError::Decode { field, source }),
    )
}

/// Decodes a JSON TEXT column back into a `DeserializeOwned` value.
fn text_to_json<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(text).map_err(|source| decode_error(field, source))
}

/// Encodes a unit-style enum as its variant name for a TEXT column.
fn enum_to_text<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value)
        .unwrap_or_default()
        .trim_matches('"')
        .to_string()
}

/// Decodes a variant-name TEXT column back into a unit-style enum.
fn text_to_enum<T: DeserializeOwned>(
    field: &'static str,
    text: &str,
) -> Result<T, rusqlite::Error> {
    serde_json::from_str(&format!("\"{text}\"")).map_err(|source| decode_error(field, source))
}

/// The three association owner types are stored as their enum variant text.
fn owner_text(owner: ResultOwnerType) -> String {
    enum_to_text(&owner)
}

// --- Association loaders (free functions over a shared connection) ---------

/// Reads the Artifact references owned by one result node (§9.4).
fn load_artifact_refs(
    connection: &Connection,
    owner_type: &str,
    owner_id: &str,
) -> rusqlite::Result<Vec<ArtifactReference>> {
    let mut statement = connection.prepare_cached(
        "SELECT artifact_id, artifact_kind, artifact_role FROM result_artifacts \
         WHERE owner_type = ?1 AND owner_id = ?2 ORDER BY id;",
    )?;
    let rows = statement.query_map(params![owner_type, owner_id], |row| {
        let kind: ArtifactKind = text_to_enum("artifact_kind", &row.get::<_, String>(1)?)?;
        let role: ArtifactRole = text_to_enum("artifact_role", &row.get::<_, String>(2)?)?;
        Ok(ArtifactReference {
            artifact_id: ArtifactId::from(row.get::<_, String>(0)?),
            kind,
            role,
        })
    })?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row?);
    }
    Ok(items)
}

/// Reads the Diagnostic ids owned by one result node (§9.5).
fn load_diagnostic_ids(
    connection: &Connection,
    owner_type: &str,
    owner_id: &str,
) -> rusqlite::Result<Vec<DiagnosticId>> {
    let mut statement = connection.prepare_cached(
        "SELECT diagnostic_id FROM result_diagnostics \
         WHERE owner_type = ?1 AND owner_id = ?2 ORDER BY sequence;",
    )?;
    let rows = statement.query_map(params![owner_type, owner_id], |row| {
        Ok(DiagnosticId::from(row.get::<_, String>(0)?))
    })?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row?);
    }
    Ok(items)
}

/// Reads the method results under one class, with their associations (§9.3).
fn load_methods(
    connection: &Connection,
    class_result_id: &str,
) -> rusqlite::Result<Vec<MethodResult>> {
    let mut statement = connection.prepare_cached(
        "SELECT id, class_result_id, method_id, method_name, descriptor, status, \
                diagnostics_summary_json, quality_json FROM method_results \
         WHERE class_result_id = ?1 ORDER BY id;",
    )?;
    let rows = statement.query_map(params![class_result_id], |row| {
        let status: MethodResultStatus = text_to_enum("status", &row.get::<_, String>(5)?)?;
        let diagnostics: DiagnosticsSummary =
            text_to_json("diagnostics_summary_json", &row.get::<_, String>(6)?)?;
        let quality: Option<QualitySummary> = match row.get::<_, Option<String>>(7)? {
            Some(text) => Some(text_to_json("quality_json", &text)?),
            None => None,
        };
        Ok(MethodResult {
            id: MethodResultId::from(row.get::<_, String>(0)?),
            class_result_id: ClassResultId::from(row.get::<_, String>(1)?),
            method_id: row.get::<_, String>(2)?,
            identity: MethodIdentity {
                method_name: row.get::<_, String>(3)?,
                descriptor: row.get::<_, String>(4)?,
            },
            status,
            artifact_refs: Vec::new(),
            diagnostic_ids: Vec::new(),
            diagnostics_summary: diagnostics,
            quality_summary: quality,
        })
    })?;
    let mut items = Vec::new();
    for row in rows {
        let mut method = row?;
        let id = method.id.to_string();
        method.artifact_refs =
            load_artifact_refs(connection, &owner_text(ResultOwnerType::Method), &id)?;
        method.diagnostic_ids =
            load_diagnostic_ids(connection, &owner_text(ResultOwnerType::Method), &id)?;
        items.push(method);
    }
    Ok(items)
}

/// Projects a class header row into a summary (no method detail, §3.4).
fn class_summary_from_row(
    connection: &Connection,
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ClassResultSummary> {
    let status: ClassResultStatus = text_to_enum("status", &row.get::<_, String>(4)?)?;
    let method_summary: MethodSummary = text_to_json("summary_json", &row.get::<_, String>(5)?)?;
    let diagnostics: DiagnosticsSummary =
        text_to_json("diagnostics_summary_json", &row.get::<_, String>(6)?)?;
    let id = row.get::<_, String>(0)?;
    Ok(ClassResultSummary {
        id: ClassResultId::from(id.clone()),
        class_id: row.get::<_, String>(1)?,
        class_name: row.get(2)?,
        package_name: row.get(3)?,
        status,
        method_summary,
        artifact_refs: load_artifact_refs(connection, &owner_text(ResultOwnerType::Class), &id)?,
        diagnostics_summary: diagnostics,
    })
}

const CLASS_HEADER_SELECT: &str = "SELECT id, class_id, class_name, package_name, \
     status, summary_json, diagnostics_summary_json FROM class_results";

/// Loads the class summaries of one task result, ordered by id (§3.4).
fn load_class_summaries(
    connection: &Connection,
    task_result_id: &str,
) -> rusqlite::Result<Vec<ClassResultSummary>> {
    let sql = format!("{CLASS_HEADER_SELECT} WHERE task_result_id = ?1 ORDER BY id;");
    let mut statement = connection.prepare_cached(&sql)?;
    let rows = statement.query_map(params![task_result_id], |row| {
        class_summary_from_row(connection, row)
    })?;
    let mut items = Vec::new();
    for row in rows {
        items.push(row?);
    }
    Ok(items)
}

const TASK_HEADER_SELECT: &str = "SELECT id, task_id, input_snapshot_id, status, summary_json, \
     diagnostics_summary_json, pipeline_version, engine_version, created_at, completed_at, version \
     FROM task_results";

/// Builds a [`TaskResult`] (header + class summaries) from a header row,
/// resolving class summaries through the shared connection (§3.4).
fn task_result_from_row(
    connection: &Connection,
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<TaskResult> {
    let status: classveil_application::common::ResultStatus =
        text_to_enum("status", &row.get::<_, String>(3)?)?;
    let summary: ResultSummary = text_to_json("summary_json", &row.get::<_, String>(4)?)?;
    let diagnostics: DiagnosticsSummary =
        text_to_json("diagnostics_summary_json", &row.get::<_, String>(5)?)?;
    let task_result_id = row.get::<_, String>(0)?;
    let class_results = load_class_summaries(connection, &task_result_id)?;
    Ok(TaskResult {
        id: ResultId::from(task_result_id),
        task_id: TaskId::from(row.get::<_, String>(1)?),
        input_snapshot_id: InputId::from(row.get::<_, String>(2)?),
        status,
        summary,
        class_results,
        diagnostics_summary: diagnostics,
        pipeline_version: row.get::<_, String>(6)?,
        engine_version: row.get::<_, String>(7)?,
        created_at: Timestamp::from_unix_millis(row.get::<_, i64>(8)?),
        completed_at: row
            .get::<_, Option<i64>>(9)?
            .map(Timestamp::from_unix_millis),
        version: row.get::<_, i64>(10)? as u64,
    })
}

/// SQLite structured result repository implementing both Application ports
/// (§8, §9, §16).
pub struct SqliteResultRepository {
    db: Arc<SqliteDatabase>,
}

impl SqliteResultRepository {
    /// Builds the adapter over the shared database handle.
    pub fn new(db: Arc<SqliteDatabase>) -> Self {
        Self { db }
    }
}

impl ResultRepository for SqliteResultRepository {
    fn save(&self, snapshot: &TaskResultSnapshot) -> Result<(), ApplicationError> {
        // Pre-encode every JSON column outside the transaction so a
        // serialization failure aborts before any write begins (§16.2).
        let summary_json = json_to_text("summary_json", &snapshot.result.summary)?;
        let task_diag_json = json_to_text(
            "diagnostics_summary_json",
            &snapshot.result.diagnostics_summary,
        )?;
        let status_text = enum_to_text(&snapshot.result.status);
        let completed_at = snapshot.result.completed_at.map(|t| t.as_unix_millis());

        // Class/method records captured for the association inserts below.
        let mut provenance = Vec::new();

        let db = Arc::clone(&self.db);
        let task_id = snapshot.result.task_id.as_str().to_string();
        let result_id = snapshot.result.id.as_str().to_string();
        let input_snapshot_id = snapshot.result.input_snapshot_id.as_str().to_string();
        let created_at = snapshot.result.created_at.as_unix_millis();

        for class in &snapshot.class_results {
            for reference in &class.artifact_refs {
                // §13.2: the generated-source artifact carries the class's
                // provenance link back to the consumed input snapshot.
                provenance.push((
                    owner_text(ResultOwnerType::Class),
                    class.id.as_str().to_string(),
                    reference.artifact_id.as_str().to_string(),
                ));
            }
        }

        db.with_connection(move |connection| {
            let tx = connection
                .unchecked_transaction()
                .map_err(|source| db_failed("result.save.begin", source))?;

            // Idempotent header write: keyed uniquely by task, a re-publish
            // replaces in place and bumps the optimistic version (§15.3).
            tx.execute(
                "INSERT INTO task_results (id, task_id, input_snapshot_id, status, summary_json, \
                     diagnostics_summary_json, pipeline_version, engine_version, created_at, completed_at, version) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
                 ON CONFLICT(task_id) DO UPDATE SET \
                     id = excluded.id, input_snapshot_id = excluded.input_snapshot_id, \
                     status = excluded.status, summary_json = excluded.summary_json, \
                     diagnostics_summary_json = excluded.diagnostics_summary_json, \
                     pipeline_version = excluded.pipeline_version, engine_version = excluded.engine_version, \
                     created_at = excluded.created_at, completed_at = excluded.completed_at, \
                     version = task_results.version + 1",
                params![
                    result_id,
                    task_id,
                    input_snapshot_id,
                    status_text,
                    summary_json,
                    task_diag_json,
                    snapshot.result.pipeline_version,
                    snapshot.result.engine_version,
                    created_at,
                    completed_at,
                    snapshot.result.version as i64,
                ],
            )
            .map_err(|source| db_failed("result.save.header", source))?;

            // Replace the child rows atomically: clearing then re-inserting by
            // the task result id keeps a re-publish from duplicating (§14.3).
            clear_children(&tx, &result_id)?;

            for class in &snapshot.class_results {
                write_class(&tx, &result_id, class)?;
                for reference in &class.artifact_refs {
                    write_artifact(
                        &tx,
                        &result_id,
                        &owner_text(ResultOwnerType::Class),
                        class.id.as_str(),
                        reference,
                        created_at,
                    )?;
                }
                for (sequence, diagnostic_id) in class.diagnostic_ids.iter().enumerate() {
                    write_diagnostic(
                        &tx,
                        &result_id,
                        &owner_text(ResultOwnerType::Class),
                        class.id.as_str(),
                        diagnostic_id.as_str(),
                        sequence as i64,
                    )?;
                }
                for method in &class.method_results {
                    write_method(&tx, method)?;
                    for reference in &method.artifact_refs {
                        write_artifact(
                            &tx,
                            &result_id,
                            &owner_text(ResultOwnerType::Method),
                            method.id.as_str(),
                            reference,
                            created_at,
                        )?;
                    }
                    for (sequence, diagnostic_id) in method.diagnostic_ids.iter().enumerate() {
                        write_diagnostic(
                            &tx,
                            &result_id,
                            &owner_text(ResultOwnerType::Method),
                            method.id.as_str(),
                            diagnostic_id.as_str(),
                            sequence as i64,
                        )?;
                    }
                }
            }
            for (owner_type, owner_id, artifact_id) in &provenance {
                write_provenance(&tx, &result_id, owner_type, owner_id, artifact_id, &task_id)?;
            }

            tx.commit()
                .map_err(|source| db_failed("result.save.commit", source))?;
            Ok(())
        })
    }

    fn find_task_result(&self, task_id: &TaskId) -> Result<Option<TaskResult>, ApplicationError> {
        let sql = format!("{TASK_HEADER_SELECT} WHERE task_id = ?1;");
        let task_id = task_id.clone();
        self.db.with_connection(move |connection| {
            let mut statement = connection
                .prepare_cached(&sql)
                .map_err(|source| db_failed("result.find_task", source))?;
            statement
                .query_row(params![task_id.as_str()], |row| {
                    task_result_from_row(connection, row)
                })
                .optional()
                .map_err(|source| db_failed("result.find_task", source))
        })
    }

    fn find_class_result(
        &self,
        id: &ClassResultId,
    ) -> Result<Option<ClassResult>, ApplicationError> {
        let id_text = id.as_str().to_string();
        self.db.with_connection(move |connection| {
            let row = connection
                .query_row(
                    "SELECT task_result_id, class_id, class_name, package_name, status, \
                     summary_json, diagnostics_summary_json, quality_json, created_at \
                     FROM class_results WHERE id = ?1;",
                    params![id_text],
                    |row| {
                        let status: ClassResultStatus =
                            text_to_enum("status", &row.get::<_, String>(4)?)?;
                        let method_summary: MethodSummary =
                            text_to_json("summary_json", &row.get::<_, String>(5)?)?;
                        let diagnostics: DiagnosticsSummary =
                            text_to_json("diagnostics_summary_json", &row.get::<_, String>(6)?)?;
                        let quality: Option<QualitySummary> =
                            match row.get::<_, Option<String>>(7)? {
                                Some(text) => Some(text_to_json("quality_json", &text)?),
                                None => None,
                            };
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, Option<String>>(3)?,
                            status,
                            method_summary,
                            diagnostics,
                            quality,
                            Timestamp::from_unix_millis(row.get::<_, i64>(8)?),
                        ))
                    },
                )
                .optional()
                .map_err(|source| db_failed("result.find_class", source))?;
            let Some((
                task_result_id,
                class_id,
                class_name,
                package_name,
                status,
                method_summary,
                diagnostics_summary,
                quality_summary,
                created_at,
            )) = row
            else {
                return Ok(None);
            };
            let method_results = load_methods(connection, &id_text)
                .map_err(|s| db_failed("result.class_methods", s))?;
            let class_owner = owner_text(ResultOwnerType::Class);
            let artifact_refs = load_artifact_refs(connection, &class_owner, &id_text)
                .map_err(|s| db_failed("result.class_refs", s))?;
            let diagnostic_ids = load_diagnostic_ids(connection, &class_owner, &id_text)
                .map_err(|s| db_failed("result.class_diags", s))?;
            Ok(Some(ClassResult {
                id: id.clone(),
                task_result_id: ResultId::from(task_result_id),
                class_id,
                class_name,
                package_name,
                status,
                method_summary,
                method_results,
                artifact_refs,
                diagnostic_ids,
                diagnostics_summary,
                quality_summary,
                created_at,
            }))
        })
    }

    fn find_method_result(
        &self,
        id: &MethodResultId,
    ) -> Result<Option<MethodResult>, ApplicationError> {
        let id_text = id.as_str().to_string();
        self.db.with_connection(move |connection| {
            let mut methods = connection
                .prepare_cached(
                    "SELECT id, class_result_id, method_id, method_name, descriptor, status, \
                     diagnostics_summary_json, quality_json FROM method_results WHERE id = ?1;",
                )
                .map_err(|source| db_failed("result.find_method", source))?;
            let base = methods
                .query_row(params![id_text], |row| {
                    let status: MethodResultStatus =
                        text_to_enum("status", &row.get::<_, String>(5)?)?;
                    let diagnostics: DiagnosticsSummary =
                        text_to_json("diagnostics_summary_json", &row.get::<_, String>(6)?)?;
                    let quality: Option<QualitySummary> = match row.get::<_, Option<String>>(7)? {
                        Some(text) => Some(text_to_json("quality_json", &text)?),
                        None => None,
                    };
                    Ok(MethodResult {
                        id: MethodResultId::from(row.get::<_, String>(0)?),
                        class_result_id: ClassResultId::from(row.get::<_, String>(1)?),
                        method_id: row.get::<_, String>(2)?,
                        identity: MethodIdentity {
                            method_name: row.get::<_, String>(3)?,
                            descriptor: row.get::<_, String>(4)?,
                        },
                        status,
                        artifact_refs: Vec::new(),
                        diagnostic_ids: Vec::new(),
                        diagnostics_summary: diagnostics,
                        quality_summary: quality,
                    })
                })
                .optional()
                .map_err(|source| db_failed("result.find_method", source))?;
            let Some(mut method) = base else {
                return Ok(None);
            };
            let method_owner = owner_text(ResultOwnerType::Method);
            method.artifact_refs = load_artifact_refs(connection, &method_owner, &id_text)
                .map_err(|s| db_failed("result.method_refs", s))?;
            method.diagnostic_ids = load_diagnostic_ids(connection, &method_owner, &id_text)
                .map_err(|s| db_failed("result.method_diags", s))?;
            Ok(Some(method))
        })
    }
}

impl ResultQueryRepository for SqliteResultRepository {
    fn search(&self, query: ResultQuery) -> Result<Page<TaskResult>, ApplicationError> {
        let page = query.page.clamped();
        // Parameterized, whitelisted predicates — no filter text is ever
        // concatenated into the SQL (§10.5).
        let mut conditions = Vec::new();
        let mut values: Vec<Value> = Vec::new();
        if let Some(task_id) = &query.task_id {
            conditions.push("task_id = ?");
            values.push(Value::Text(task_id.as_str().to_string()));
        }
        if let Some(status) = query.status {
            conditions.push("status = ?");
            values.push(Value::Text(enum_to_text(&status)));
        }
        if let Some(after) = query.created_after {
            conditions.push("created_at >= ?");
            values.push(Value::Integer(after.as_unix_millis()));
        }
        if let Some(before) = query.created_before {
            conditions.push("created_at <= ?");
            values.push(Value::Integer(before.as_unix_millis()));
        }
        let predicate = if conditions.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", conditions.join(" AND "))
        };
        let count_sql = format!("SELECT COUNT(*) FROM task_results{predicate};");
        let select_sql = format!(
            "{TASK_HEADER_SELECT}{predicate} ORDER BY created_at DESC, id LIMIT ? OFFSET ?;"
        );
        let offset_value = page.offset as i64;
        let limit_value = page.limit as i64;
        self.db.with_connection(move |connection| {
            let bound: Vec<&dyn ToSql> = values.iter().map(|v| v as &dyn ToSql).collect();
            let total: i64 = connection
                .query_row(&count_sql, bound.as_slice(), |row| row.get(0))
                .map_err(|source| db_failed("result.search.count", source))?;
            let mut params_with_page = bound.to_vec();
            let limit_sql = limit_value;
            let offset_sql = offset_value;
            params_with_page.push(&limit_sql);
            params_with_page.push(&offset_sql);
            let mut statement = connection
                .prepare_cached(&select_sql)
                .map_err(|source| db_failed("result.search", source))?;
            let rows = statement
                .query_map(params_with_page.as_slice(), |row| {
                    task_result_from_row(connection, row)
                })
                .map_err(|source| db_failed("result.search", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("result.search.row", source))?);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }

    fn list_classes(
        &self,
        query: ClassResultQuery,
    ) -> Result<Page<ClassResultSummary>, ApplicationError> {
        let page = query.page.clamped();
        let mut conditions = vec!["task_result_id = ?"];
        let mut values: Vec<Value> = vec![Value::Text(query.task_result_id.as_str().to_string())];
        if query.class_name.is_some() {
            conditions.push("class_name = ?");
            values.push(Value::Text(query.class_name.clone().unwrap_or_default()));
        }
        if query.package_name.is_some() {
            conditions.push("package_name = ?");
            values.push(Value::Text(query.package_name.clone().unwrap_or_default()));
        }
        if let Some(status) = query.status {
            conditions.push("status = ?");
            values.push(Value::Text(enum_to_text(&status)));
        }
        let predicate = conditions.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM class_results WHERE {predicate};");
        let select_sql =
            format!("{CLASS_HEADER_SELECT} WHERE {predicate} ORDER BY id LIMIT ? OFFSET ?;");
        let limit_value = page.limit as i64;
        let offset_value = page.offset as i64;
        self.db.with_connection(move |connection| {
            let bound: Vec<&dyn ToSql> = values.iter().map(|v| v as &dyn ToSql).collect();
            let total: i64 = connection
                .query_row(&count_sql, bound.as_slice(), |row| row.get(0))
                .map_err(|source| db_failed("result.list_classes.count", source))?;
            let mut params_with_page = bound.to_vec();
            params_with_page.push(&limit_value);
            params_with_page.push(&offset_value);
            let mut statement = connection
                .prepare_cached(&select_sql)
                .map_err(|source| db_failed("result.list_classes", source))?;
            let rows = statement
                .query_map(params_with_page.as_slice(), |row| {
                    class_summary_from_row(connection, row)
                })
                .map_err(|source| db_failed("result.list_classes", source))?;
            let mut items = Vec::new();
            for row in rows {
                items.push(row.map_err(|source| db_failed("result.list_classes.row", source))?);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }

    fn list_methods(
        &self,
        query: MethodResultQuery,
    ) -> Result<Page<MethodResult>, ApplicationError> {
        let page = query.page.clamped();
        let mut conditions = vec!["class_result_id = ?"];
        let mut values: Vec<Value> = vec![Value::Text(query.class_result_id.as_str().to_string())];
        if query.method_name.is_some() {
            conditions.push("method_name = ?");
            values.push(Value::Text(query.method_name.clone().unwrap_or_default()));
        }
        if query.descriptor.is_some() {
            conditions.push("descriptor = ?");
            values.push(Value::Text(query.descriptor.clone().unwrap_or_default()));
        }
        if let Some(status) = query.status {
            conditions.push("status = ?");
            values.push(Value::Text(enum_to_text(&status)));
        }
        let predicate = conditions.join(" AND ");
        let count_sql = format!("SELECT COUNT(*) FROM method_results WHERE {predicate};");
        let select_sql = format!(
            "SELECT id, class_result_id, method_id, method_name, descriptor, status, \
             diagnostics_summary_json, quality_json FROM method_results \
             WHERE {predicate} ORDER BY id LIMIT ? OFFSET ?;"
        );
        let limit_value = page.limit as i64;
        let offset_value = page.offset as i64;
        self.db.with_connection(move |connection| {
            let bound: Vec<&dyn ToSql> = values.iter().map(|v| v as &dyn ToSql).collect();
            let total: i64 = connection
                .query_row(&count_sql, bound.as_slice(), |row| row.get(0))
                .map_err(|source| db_failed("result.list_methods.count", source))?;
            let mut params_with_page = bound.to_vec();
            params_with_page.push(&limit_value);
            params_with_page.push(&offset_value);
            let mut statement = connection
                .prepare_cached(&select_sql)
                .map_err(|source| db_failed("result.list_methods", source))?;
            let rows = statement
                .query_map(params_with_page.as_slice(), |row| {
                    let status: MethodResultStatus =
                        text_to_enum("status", &row.get::<_, String>(5)?)?;
                    let diagnostics: DiagnosticsSummary =
                        text_to_json("diagnostics_summary_json", &row.get::<_, String>(6)?)?;
                    let quality: Option<QualitySummary> = match row.get::<_, Option<String>>(7)? {
                        Some(text) => Some(text_to_json("quality_json", &text)?),
                        None => None,
                    };
                    Ok(MethodResult {
                        id: MethodResultId::from(row.get::<_, String>(0)?),
                        class_result_id: ClassResultId::from(row.get::<_, String>(1)?),
                        method_id: row.get::<_, String>(2)?,
                        identity: MethodIdentity {
                            method_name: row.get::<_, String>(3)?,
                            descriptor: row.get::<_, String>(4)?,
                        },
                        status,
                        artifact_refs: Vec::new(),
                        diagnostic_ids: Vec::new(),
                        diagnostics_summary: diagnostics,
                        quality_summary: quality,
                    })
                })
                .map_err(|source| db_failed("result.list_methods", source))?;
            let mut items = Vec::new();
            for row in rows {
                let mut method =
                    row.map_err(|source| db_failed("result.list_methods.row", source))?;
                let id = method.id.to_string();
                method.artifact_refs =
                    load_artifact_refs(connection, &owner_text(ResultOwnerType::Method), &id)
                        .map_err(|source| db_failed("result.list_methods.refs", source))?;
                items.push(method);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }
}

// --- Save-side writers -----------------------------------------------------

/// Clears the child rows of one task result before a re-publish (§14.3).
fn clear_children(tx: &rusqlite::Transaction<'_>, result_id: &str) -> Result<(), ApplicationError> {
    tx.execute(
        "DELETE FROM method_results WHERE class_result_id IN \
         (SELECT id FROM class_results WHERE task_result_id = ?1)",
        params![result_id],
    )
    .map_err(|source| db_failed("result.clear_methods", source))?;
    tx.execute(
        "DELETE FROM class_results WHERE task_result_id = ?1",
        params![result_id],
    )
    .map_err(|source| db_failed("result.clear_classes", source))?;
    tx.execute(
        "DELETE FROM result_artifacts WHERE result_id = ?1",
        params![result_id],
    )
    .map_err(|source| db_failed("result.clear_artifacts", source))?;
    tx.execute(
        "DELETE FROM result_diagnostics WHERE result_id = ?1",
        params![result_id],
    )
    .map_err(|source| db_failed("result.clear_diagnostics", source))?;
    tx.execute(
        "DELETE FROM result_provenance WHERE result_id = ?1",
        params![result_id],
    )
    .map_err(|source| db_failed("result.clear_provenance", source))?;
    Ok(())
}

/// Writes one class header row (§9.2).
fn write_class(
    tx: &rusqlite::Transaction<'_>,
    result_id: &str,
    class: &ClassResult,
) -> Result<(), ApplicationError> {
    let summary = json_to_text("class_summary", &class.method_summary)?;
    let diagnostics = json_to_text("class_diagnostics", &class.diagnostics_summary)?;
    let quality = match &class.quality_summary {
        Some(q) => Some(json_to_text("class_quality", q)?),
        None => None,
    };
    tx.execute(
        "INSERT INTO class_results (id, task_result_id, class_id, class_name, package_name, \
             status, summary_json, diagnostics_summary_json, quality_json, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            class.id.as_str(),
            result_id,
            class.class_id,
            class.class_name,
            class.package_name,
            enum_to_text(&class.status),
            summary,
            diagnostics,
            quality,
            class.created_at.as_unix_millis(),
        ],
    )
    .map_err(|source| db_failed("result.write_class", source))?;
    Ok(())
}

/// Writes one method row (§9.3).
fn write_method(
    tx: &rusqlite::Transaction<'_>,
    method: &MethodResult,
) -> Result<(), ApplicationError> {
    let diagnostics = json_to_text("method_diagnostics", &method.diagnostics_summary)?;
    let quality = match &method.quality_summary {
        Some(q) => Some(json_to_text("method_quality", q)?),
        None => None,
    };
    tx.execute(
        "INSERT INTO method_results (id, class_result_id, method_id, method_name, descriptor, \
             status, diagnostics_summary_json, quality_json) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            method.id.as_str(),
            method.class_result_id.as_str(),
            method.method_id,
            method.identity.method_name,
            method.identity.descriptor,
            enum_to_text(&method.status),
            diagnostics,
            quality,
        ],
    )
    .map_err(|source| db_failed("result.write_method", source))?;
    Ok(())
}

/// Writes one Artifact association (§9.4, RES-006).
fn write_artifact(
    tx: &rusqlite::Transaction<'_>,
    result_id: &str,
    owner_type: &str,
    owner_id: &str,
    reference: &ArtifactReference,
    created_at: i64,
) -> Result<(), ApplicationError> {
    let id = format!("{owner_type}:{owner_id}:{}", reference.artifact_id);
    tx.execute(
        "INSERT INTO result_artifacts (id, result_id, owner_type, owner_id, artifact_id, \
             artifact_kind, artifact_role, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            result_id,
            owner_type,
            owner_id,
            reference.artifact_id.as_str(),
            enum_to_text(&reference.kind),
            enum_to_text(&reference.role),
            created_at,
        ],
    )
    .map_err(|source| db_failed("result.write_artifact", source))?;
    Ok(())
}

/// Writes one Diagnostic association (§9.5, RES-007).
fn write_diagnostic(
    tx: &rusqlite::Transaction<'_>,
    result_id: &str,
    owner_type: &str,
    owner_id: &str,
    diagnostic_id: &str,
    sequence: i64,
) -> Result<(), ApplicationError> {
    let id = format!("{owner_type}:{owner_id}:{diagnostic_id}");
    tx.execute(
        "INSERT INTO result_diagnostics (id, result_id, owner_type, owner_id, diagnostic_id, sequence) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, result_id, owner_type, owner_id, diagnostic_id, sequence],
    )
    .map_err(|source| db_failed("result.write_diagnostic", source))?;
    Ok(())
}

/// Writes one Provenance association (§9.6, §13.2, RES-008). The provenance id
/// chains the consumed input snapshot to the generated-source artifact.
fn write_provenance(
    tx: &rusqlite::Transaction<'_>,
    result_id: &str,
    owner_type: &str,
    owner_id: &str,
    artifact_id: &str,
    task_id: &str,
) -> Result<(), ApplicationError> {
    let id = format!("{owner_type}:{owner_id}:{artifact_id}");
    let provenance_id = format!("prov-{task_id}-{owner_id}");
    tx.execute(
        "INSERT INTO result_provenance (id, result_id, owner_type, owner_id, provenance_id, artifact_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, result_id, owner_type, owner_id, provenance_id, artifact_id],
    )
    .map_err(|source| db_failed("result.write_provenance", source))?;
    Ok(())
}
