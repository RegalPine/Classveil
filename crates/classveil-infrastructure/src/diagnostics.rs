//! SQLite diagnostic persistence adapter (JRX-M5-WF-108 §12).
//!
//! [`SqliteDiagnosticRepository`] lands the [`DiagnosticRepository`] port on
//! the shared [`SqliteDatabase`] handle. The domain context is denormalized
//! into queryable columns so a Task/Class/Method/Stage lookup never parses a
//! JSON blob (§12.3), while location and evidence stay opaque JSON — they are
//! payloads, never filter keys. Batch inserts run in a single transaction
//! (§15.3) and status updates honour an optimistic lock (§12.1).

use std::sync::Arc;

use classveil_application::common::{DiagnosticId, Page, TaskId, Timestamp};
use classveil_application::diagnostics::{
    Diagnostic, DiagnosticCategory, DiagnosticCode, DiagnosticContext, DiagnosticCounts,
    DiagnosticEvidence, DiagnosticFilter, DiagnosticLocation, DiagnosticPage, DiagnosticQuery,
    DiagnosticRepository, DiagnosticSort, DiagnosticSource, DiagnosticStatus,
};
use classveil_application::error::ApplicationError;
use rusqlite::{OptionalExtension, params};
use serde::de::Error as _;
use thiserror::Error;

use crate::database::SqliteDatabase;

/// Diagnostic persistence adapter failures.
#[derive(Debug, Error)]
pub enum SqliteDiagnosticError {
    /// A status update did not land because the row version had advanced.
    #[error("diagnostic optimistic lock failed for {diagnostic_id} (expected version {expected})")]
    VersionConflict {
        diagnostic_id: String,
        expected: u64,
    },
    /// A persisted enum/JSON column could not be decoded back into the domain.
    #[error("diagnostic column decode failed: {field}")]
    Decode {
        field: &'static str,
        #[source]
        source: serde_json::Error,
    },
}

impl SqliteDiagnosticError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::VersionConflict { .. } => "CV-INF-DIA-002",
            Self::Decode { .. } => "CV-INF-DIA-003",
        }
    }
}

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
        Box::new(SqliteDiagnosticError::Decode { field, source }),
    )
}

const DIAG_SELECT: &str = "SELECT id, code, category, severity, status, title, message, source, \
     component_version, rule_version, task_id, result_id, class_id, method_id, stage_id, \
     artifact_id, correlation_id, location_json, evidence_json, fingerprint, created_at, version \
     FROM diagnostics";

/// The `ORDER BY` clause ranking severities descending, id as tiebreaker (§14.3).
const SEVERITY_ORDER: &str = "CASE severity WHEN 'trace' THEN 1 WHEN 'info' THEN 2 \
     WHEN 'warning' THEN 3 WHEN 'error' THEN 4 WHEN 'fatal' THEN 5 ELSE 0 END DESC, id ASC";

/// Builds a `WHERE` clause plus the bound text values from a filter (§14.2).
/// Returns a clause that always matches (`1=1`) for an empty filter.
fn build_where(filter: &DiagnosticFilter) -> (String, Vec<String>) {
    fn eq(parts: &mut Vec<String>, values: &mut Vec<String>, column: &str, value: Option<String>) {
        if let Some(value) = value {
            values.push(value);
            parts.push(format!("{column} = ?{}", values.len()));
        }
    }
    fn in_list(
        parts: &mut Vec<String>,
        values: &mut Vec<String>,
        column: &str,
        items: Vec<String>,
    ) {
        if items.is_empty() {
            return;
        }
        let start = values.len() + 1;
        let count = items.len();
        values.extend(items);
        let holders: Vec<String> = (start..start + count).map(|i| format!("?{i}")).collect();
        parts.push(format!("{column} IN ({})", holders.join(",")));
    }
    let mut parts: Vec<String> = Vec::new();
    let mut values: Vec<String> = Vec::new();
    eq(
        &mut parts,
        &mut values,
        "task_id",
        filter.task_id.as_ref().map(|t| t.as_str().to_string()),
    );
    eq(&mut parts, &mut values, "class_id", filter.class_id.clone());
    eq(
        &mut parts,
        &mut values,
        "method_id",
        filter.method_id.clone(),
    );
    eq(&mut parts, &mut values, "stage_id", filter.stage_id.clone());
    eq(
        &mut parts,
        &mut values,
        "artifact_id",
        filter.artifact_id.as_ref().map(|a| a.as_str().to_string()),
    );
    in_list(
        &mut parts,
        &mut values,
        "category",
        filter
            .categories
            .iter()
            .map(|c| c.as_str().to_string())
            .collect(),
    );
    in_list(
        &mut parts,
        &mut values,
        "severity",
        filter
            .severities
            .iter()
            .map(|s| s.as_str().to_string())
            .collect(),
    );
    in_list(
        &mut parts,
        &mut values,
        "status",
        filter
            .statuses
            .iter()
            .map(|s| s.as_str().to_string())
            .collect(),
    );
    in_list(
        &mut parts,
        &mut values,
        "code",
        filter
            .codes
            .iter()
            .map(|c| c.as_str().to_string())
            .collect(),
    );
    let where_sql = if parts.is_empty() {
        "1=1".to_string()
    } else {
        parts.join(" AND ")
    };
    (where_sql, values)
}

fn order_sql(sort: DiagnosticSort) -> &'static str {
    match sort {
        DiagnosticSort::CreatedAtDesc => "created_at DESC, id ASC",
        DiagnosticSort::CreatedAtAsc => "created_at ASC, id ASC",
        DiagnosticSort::SeverityDesc => SEVERITY_ORDER,
    }
}

/// SQLite-backed implementation of [`DiagnosticRepository`].
pub struct SqliteDiagnosticRepository {
    database: Arc<SqliteDatabase>,
}

impl SqliteDiagnosticRepository {
    /// Wraps the shared [`SqliteDatabase`] handle.
    pub fn new(database: Arc<SqliteDatabase>) -> Self {
        Self { database }
    }
}

impl DiagnosticRepository for SqliteDiagnosticRepository {
    fn insert_batch(&self, diagnostics: &[Diagnostic]) -> Result<(), ApplicationError> {
        if diagnostics.is_empty() {
            return Ok(());
        }
        // Serialize before touching the connection so a JSON error surfaces
        // as a decode failure rather than a half-open transaction.
        let rows = diagnostics
            .iter()
            .map(serialize_row)
            .collect::<Result<Vec<_>, _>>()?;
        self.database.with_connection(move |connection| {
            let transaction = connection
                .unchecked_transaction()
                .map_err(|source| db_failed("diagnostics.insert.tx", source))?;
            for row in &rows {
                transaction
                    .execute(
                        "INSERT OR IGNORE INTO diagnostics (id, code, category, severity, status, \
                            title, message, source, component_version, rule_version, task_id, \
                            result_id, class_id, method_id, stage_id, artifact_id, correlation_id, \
                            location_json, evidence_json, fingerprint, created_at, version) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, \
                            ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)",
                        params![
                            row.id,
                            row.code,
                            row.category,
                            row.severity,
                            row.status,
                            row.title,
                            row.message,
                            row.source,
                            row.component_version,
                            row.rule_version,
                            row.task_id,
                            row.result_id,
                            row.class_id,
                            row.method_id,
                            row.stage_id,
                            row.artifact_id,
                            row.correlation_id,
                            row.location_json,
                            row.evidence_json,
                            row.fingerprint,
                            row.created_at,
                            row.version,
                        ],
                    )
                    .map_err(|source| db_failed("diagnostics.insert", source))?;
                for (owner_type, owner_id) in &row.links {
                    transaction
                        .execute(
                            "INSERT OR IGNORE INTO diagnostic_links \
                                (diagnostic_id, owner_type, owner_id, relation_type, created_at) \
                             VALUES (?1, ?2, ?3, ?4, ?5)",
                            params![row.id, owner_type, owner_id, "owner", row.created_at],
                        )
                        .map_err(|source| db_failed("diagnostics.link", source))?;
                }
            }
            transaction
                .commit()
                .map_err(|source| db_failed("diagnostics.insert.commit", source))?;
            Ok(())
        })
    }

    fn find_by_id(&self, id: &DiagnosticId) -> Result<Option<Diagnostic>, ApplicationError> {
        let id = id.as_str().to_string();
        self.database.with_connection(move |connection| {
            let sql = format!("{DIAG_SELECT} WHERE id = ?1");
            let row = connection
                .query_row(&sql, params![id], row_to_diagnostic)
                .optional()
                .map_err(|source| db_failed("diagnostics.find", source))?;
            Ok(row)
        })
    }

    fn query(&self, query: &DiagnosticQuery) -> Result<DiagnosticPage, ApplicationError> {
        let (where_sql, values) = build_where(&query.filter);
        let page = query.pagination.clamped();
        let sort = query.sort;
        let bound: Vec<Box<dyn rusqlite::types::ToSql>> =
            values.into_iter().map(|v| Box::new(v) as Box<_>).collect();
        self.database.with_connection(move |connection| {
            let refs: Vec<&dyn rusqlite::types::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
            let total: i64 = connection
                .query_row(
                    &format!("SELECT COUNT(*) FROM diagnostics WHERE {where_sql}"),
                    rusqlite::params_from_iter(refs.iter()),
                    |row| row.get(0),
                )
                .map_err(|source| db_failed("diagnostics.query.count", source))?;
            let sql = format!(
                "{DIAG_SELECT} WHERE {where_sql} ORDER BY {} LIMIT ?{} OFFSET ?{}",
                order_sql(sort),
                bound.len() + 1,
                bound.len() + 2,
            );
            let limit = i64::from(page.limit);
            let offset = page.offset as i64;
            let mut refs = bound
                .iter()
                .map(|v| v.as_ref() as &dyn rusqlite::types::ToSql)
                .collect::<Vec<_>>();
            refs.push(&limit);
            refs.push(&offset);
            let mut statement = connection
                .prepare(&sql)
                .map_err(|source| db_failed("diagnostics.query.prepare", source))?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(refs.iter()), row_to_diagnostic)
                .map_err(|source| db_failed("diagnostics.query", source))?;
            let mut items = Vec::with_capacity(page.limit as usize);
            for row in rows {
                items.push(row.map_err(|source| db_failed("diagnostics.query.row", source))?);
            }
            Ok(Page::new(items, total as u64, page))
        })
    }

    fn update_status(
        &self,
        id: &DiagnosticId,
        status: DiagnosticStatus,
        expected_version: u64,
    ) -> Result<(), ApplicationError> {
        let id = id.as_str().to_string();
        let status = status.as_str().to_string();
        let expected_version = expected_version as i64;
        self.database.with_connection(move |connection| {
            let affected = connection
                .execute(
                    "UPDATE diagnostics SET status = ?2, version = version + 1 \
                     WHERE id = ?1 AND version = ?3",
                    params![id, status, expected_version],
                )
                .map_err(|source| db_failed("diagnostics.update", source))?;
            if affected == 1 {
                return Ok(());
            }
            // Distinguish a vanished row from a version conflict (§12.1).
            let exists: i64 = connection
                .query_row(
                    "SELECT COUNT(*) FROM diagnostics WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .map_err(|source| db_failed("diagnostics.update.exists", source))?;
            if exists == 0 {
                return Err(ApplicationError::NotFound {
                    entity: "diagnostic",
                    id,
                });
            }
            Err(ApplicationError::Conflict {
                reason: format!("diagnostic {id} version conflict: expected {expected_version}"),
            })
        })
    }

    fn count(&self, filter: &DiagnosticFilter) -> Result<DiagnosticCounts, ApplicationError> {
        let (where_sql, values) = build_where(filter);
        let bound: Vec<Box<dyn rusqlite::types::ToSql>> =
            values.into_iter().map(|v| Box::new(v) as Box<_>).collect();
        self.database.with_connection(move |connection| {
            let sql = format!("SELECT severity FROM diagnostics WHERE {where_sql}");
            let refs: Vec<&dyn rusqlite::types::ToSql> = bound.iter().map(|v| v.as_ref()).collect();
            let mut statement = connection
                .prepare(&sql)
                .map_err(|source| db_failed("diagnostics.count.prepare", source))?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(refs.iter()), |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|source| db_failed("diagnostics.count", source))?;
            let mut counts = DiagnosticCounts::default();
            for row in rows {
                let text = row.map_err(|source| db_failed("diagnostics.count.row", source))?;
                let severity = DiagnosticSeverityOf::parse(&text);
                counts.add(severity);
            }
            Ok(counts)
        })
    }

    fn known_fingerprints(&self, task_id: &TaskId) -> Result<Vec<String>, ApplicationError> {
        let task_id = task_id.as_str().to_string();
        self.database.with_connection(move |connection| {
            let mut statement = connection
                .prepare("SELECT fingerprint FROM diagnostics WHERE task_id = ?1")
                .map_err(|source| db_failed("diagnostics.fingerprints.prepare", source))?;
            let rows = statement
                .query_map(params![task_id], |row| row.get::<_, String>(0))
                .map_err(|source| db_failed("diagnostics.fingerprints", source))?;
            let mut out = Vec::new();
            for row in rows {
                out.push(row.map_err(|source| db_failed("diagnostics.fingerprints.row", source))?);
            }
            Ok(out)
        })
    }
}

/// Maps a persisted severity label; falls back to `Warning` for unknown text
/// so a corrupt row cannot silently disappear from aggregation counts.
struct DiagnosticSeverityOf;

impl DiagnosticSeverityOf {
    fn parse(text: &str) -> classveil_application::diagnostics::DiagnosticSeverity {
        use classveil_application::diagnostics::DiagnosticSeverity;
        DiagnosticSeverity::parse(text).unwrap_or(DiagnosticSeverity::Warning)
    }
}

/// Pre-serialized insert row (owned strings), produced before the connection
/// is locked so serialization never fails mid-transaction.
struct InsertRow {
    id: String,
    code: String,
    category: String,
    severity: String,
    status: String,
    title: String,
    message: String,
    source: String,
    component_version: String,
    rule_version: String,
    task_id: Option<String>,
    result_id: Option<String>,
    class_id: Option<String>,
    method_id: Option<String>,
    stage_id: Option<String>,
    artifact_id: Option<String>,
    correlation_id: Option<String>,
    location_json: Option<String>,
    evidence_json: String,
    fingerprint: String,
    created_at: i64,
    version: i64,
    links: Vec<(String, String)>,
}

fn encode_field(
    field: &'static str,
    value: &impl serde::Serialize,
) -> Result<String, ApplicationError> {
    serde_json::to_string(value).map_err(|source| ApplicationError::Repository {
        operation: "diagnostics.insert".into(),
        source: Box::new(SqliteDiagnosticError::Decode { field, source }),
    })
}

fn serialize_row(diagnostic: &Diagnostic) -> Result<InsertRow, ApplicationError> {
    let evidence_json = encode_field("evidence", &diagnostic.evidence)?;
    let location_json = diagnostic
        .location
        .as_ref()
        .map(|location| encode_field("location", location))
        .transpose()?;
    let mut links = Vec::new();
    if let Some(task) = &diagnostic.context.task_id {
        links.push(("task".to_string(), task.as_str().to_string()));
    }
    if let Some(result) = &diagnostic.context.result_id {
        links.push(("result".to_string(), result.as_str().to_string()));
    }
    if let Some(class) = &diagnostic.context.class_id {
        links.push(("class".to_string(), class.clone()));
    }
    if let Some(method) = &diagnostic.context.method_id {
        links.push(("method".to_string(), method.clone()));
    }
    if let Some(stage) = &diagnostic.context.stage_id {
        links.push(("stage".to_string(), stage.clone()));
    }
    if let Some(artifact) = &diagnostic.context.artifact_id {
        links.push(("artifact".to_string(), artifact.as_str().to_string()));
    }
    Ok(InsertRow {
        id: diagnostic.id.as_str().to_string(),
        code: diagnostic.code.as_str().to_string(),
        category: diagnostic.category.as_str().to_string(),
        severity: diagnostic.severity.as_str().to_string(),
        status: diagnostic.status.as_str().to_string(),
        title: diagnostic.title.clone(),
        message: diagnostic.message.clone(),
        source: diagnostic.origin.component.as_str().to_string(),
        component_version: diagnostic.origin.component_version.clone(),
        rule_version: diagnostic.origin.rule_version.clone(),
        task_id: diagnostic
            .context
            .task_id
            .as_ref()
            .map(|t| t.as_str().to_string()),
        result_id: diagnostic
            .context
            .result_id
            .as_ref()
            .map(|r| r.as_str().to_string()),
        class_id: diagnostic.context.class_id.clone(),
        method_id: diagnostic.context.method_id.clone(),
        stage_id: diagnostic.context.stage_id.clone(),
        artifact_id: diagnostic
            .context
            .artifact_id
            .as_ref()
            .map(|a| a.as_str().to_string()),
        correlation_id: diagnostic.context.correlation_id.clone(),
        location_json,
        evidence_json,
        fingerprint: diagnostic.fingerprint.clone(),
        created_at: diagnostic.created_at.as_unix_millis(),
        version: diagnostic.version as i64,
        links,
    })
}

fn decode_json<T>(field: &'static str, text: &str) -> Result<T, rusqlite::Error>
where
    T: serde::de::DeserializeOwned,
{
    serde_json::from_str(text).map_err(|source| decode_error(field, source))
}

fn row_to_diagnostic(row: &rusqlite::Row<'_>) -> rusqlite::Result<Diagnostic> {
    use classveil_application::diagnostics::DiagnosticSeverity;
    let severity_text: String = row.get(3)?;
    let severity = DiagnosticSeverity::parse(&severity_text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            3,
            rusqlite::types::Type::Text,
            Box::new(SqliteDiagnosticError::Decode {
                field: "severity",
                source: serde_json::Error::custom(format!("unknown severity {severity_text}")),
            }),
        )
    })?;
    let category_text: String = row.get(2)?;
    let category = DiagnosticCategory::parse(&category_text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            Box::new(SqliteDiagnosticError::Decode {
                field: "category",
                source: serde_json::Error::custom(format!("unknown category {category_text}")),
            }),
        )
    })?;
    let status_text: String = row.get(4)?;
    let status = DiagnosticStatus::parse(&status_text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            Box::new(SqliteDiagnosticError::Decode {
                field: "status",
                source: serde_json::Error::custom(format!("unknown status {status_text}")),
            }),
        )
    })?;
    let source_text: String = row.get(7)?;
    let component = DiagnosticSource::parse(&source_text).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            7,
            rusqlite::types::Type::Text,
            Box::new(SqliteDiagnosticError::Decode {
                field: "source",
                source: serde_json::Error::custom(format!("unknown source {source_text}")),
            }),
        )
    })?;

    let location_json: Option<String> = row.get(17)?;
    let location: Option<DiagnosticLocation> = match location_json.as_deref() {
        Some(text) => Some(decode_json("location_json", text)?),
        None => None,
    };
    let evidence_json: String = row.get(18)?;
    let evidence: Vec<DiagnosticEvidence> = decode_json("evidence_json", &evidence_json)?;

    let task_id: Option<String> = row.get(10)?;
    let result_id: Option<String> = row.get(11)?;
    let class_id: Option<String> = row.get(12)?;
    let method_id: Option<String> = row.get(13)?;
    let stage_id: Option<String> = row.get(14)?;
    let artifact_id: Option<String> = row.get(15)?;
    let correlation_id: Option<String> = row.get(16)?;
    let component_version: String = row.get(8)?;
    let rule_version: String = row.get(9)?;
    let created_at: i64 = row.get(20)?;
    let version: i64 = row.get(21)?;

    Ok(Diagnostic {
        id: DiagnosticId::from(row.get::<_, String>(0)?),
        code: DiagnosticCode(row.get::<_, String>(1)?),
        severity,
        category,
        title: row.get(5)?,
        message: row.get(6)?,
        origin: classveil_application::diagnostics::DiagnosticOrigin {
            component,
            component_version,
            rule_version,
        },
        context: DiagnosticContext {
            task_id: task_id.map(TaskId::from),
            result_id: result_id.map(classveil_application::common::ResultId::from),
            class_id,
            method_id,
            stage_id,
            artifact_id: artifact_id.map(classveil_application::common::ArtifactId::from),
            correlation_id,
        },
        location,
        evidence,
        status,
        fingerprint: row.get(19)?,
        created_at: Timestamp::from_unix_millis(created_at),
        version: version as u64,
    })
}
