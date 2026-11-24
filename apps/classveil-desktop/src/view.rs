//! Presentation layer: ViewModels and presenters that call the *same*
//! Application Services the CLI calls (JRX-M5-WF-110 §8, §12.3, §15.2).
//!
//! This module depends only on `classveil-application` /
//! `classveil-infrastructure` — never on egui — so the DTO→ViewModel mapping
//! and every service call are unit- and integration-testable without a display
//! (§13.1 "Presenter Test", DT-020 CLI/Desktop consistency).
//!
//! The desktop never opens SQLite, never computes an Artifact's physical path
//! and never re-implements a business rule: it reads DTOs the Application
//! Services already produce (§2.3, §13.3).

use std::io::Read;
use std::path::Path;

use classveil_application::artifact::{ArtifactQuery, ArtifactStatus, ArtifactType};
use classveil_application::assembly::ApplicationServices;
use classveil_application::common::{
    ArtifactId, InputId, PageRequest, ProjectId, TaskId, TaskStatus,
};
use classveil_application::diagnostics::{DiagnosticFilter, DiagnosticQuery, DiagnosticSeverity};
use classveil_application::dto::{
    CreateProjectRequest, InputSource, RegisterInputRequest, TaskProgress,
};
use classveil_application::error::ApplicationError;
use classveil_application::input::{InputScanOptions, InputScanStatus, ScanInputRequest};
use classveil_application::result::TaskResultDto;

use crate::outline::ClassOutline;

// --- Errors ----------------------------------------------------------------

/// A user-facing presentation error. The stable code and message come from the
/// shared [`ApplicationError::to_user_facing`] model, so Desktop surfaces the
/// exact same text the CLI would (§9.1, DT-020).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewError {
    /// Stable business code (never fabricated here).
    pub code: String,
    /// Readable message, never an internal stack trace (§9.1).
    pub message: String,
    /// Whether the failure is retryable (drives "Retry" affordances, §9.1).
    pub retryable: bool,
}

impl ViewError {
    /// Builds a view error from a code/message pair.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable: false,
        }
    }

    /// Projects a user-facing message (what the UI renders verbatim).
    pub fn display(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

impl From<&ApplicationError> for ViewError {
    fn from(error: &ApplicationError) -> Self {
        let user = error.to_user_facing();
        Self {
            code: user.code,
            message: user.message,
            retryable: error.retryable(),
        }
    }
}

impl From<ApplicationError> for ViewError {
    fn from(error: ApplicationError) -> Self {
        Self::from(&error)
    }
}

/// Presenter result alias.
pub type ViewResult<T> = Result<T, ViewError>;

// --- View models (§12.3) ---------------------------------------------------

/// One row in the Projects list (§5.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectItem {
    /// Project id text.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
}

/// One row in the Task Center (§5.5).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskItem {
    /// Task id text.
    pub id: String,
    /// Lifecycle status (drives the UI badge; real values only, §5.5).
    pub status: TaskStatus,
    /// Input the task targets.
    pub input_id: String,
    /// Real progress, never estimated (§7.4).
    pub progress: TaskProgress,
}

/// One row in the Artifact Browser (§5.8). Carries no internal storage path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactItem {
    /// Artifact id text.
    pub id: String,
    /// Content category name.
    pub artifact_type: String,
    /// Business role name.
    pub role: String,
    /// User-visible name.
    pub display_name: String,
    /// Lifecycle status name.
    pub status: String,
    /// Byte length, once published.
    pub size_bytes: Option<u64>,
    /// Whether the artifact can be read/exported right now.
    pub readable: bool,
}

/// One row in the Diagnostic Viewer (§5.9).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiagnosticItem {
    /// Diagnostic id text.
    pub id: String,
    /// Severity name.
    pub severity: String,
    /// Stable code.
    pub code: String,
    /// Short title.
    pub title: String,
    /// Detailed message.
    pub message: String,
    /// Owning task, when known.
    pub task_id: Option<String>,
    /// Related class, when known.
    pub class_id: Option<String>,
    /// Related method, when known.
    pub method_id: Option<String>,
}

/// Severity-bucketed diagnostic counts for a scope (§5.9, §13 Dashboard).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CountsView {
    /// Trace findings.
    pub trace: u64,
    /// Info findings.
    pub info: u64,
    /// Warning findings.
    pub warning: u64,
    /// Error findings.
    pub error: u64,
    /// Fatal findings.
    pub fatal: u64,
    /// Total findings.
    pub total: u64,
}

/// The Input scan summary (§5.3). Distinct statuses are preserved, never
/// collapsed (§9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputScanView {
    /// Scan status name.
    pub status: String,
    /// Total entries seen.
    pub total_entries: u64,
    /// Class entries.
    pub class_entries: u64,
    /// Rejected entries.
    pub rejected_entries: u64,
    /// Number of warnings raised (a count, not a fabricated pass/fail).
    pub warning_count: usize,
    /// Number of errors raised.
    pub error_count: usize,
}

/// A hierarchical result view (§5.6). Fidelity/quality dimensions are kept
/// separate; nothing is averaged into a single score (§5.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultView {
    /// Producing task id text.
    pub task_id: String,
    /// Result status name.
    pub status: String,
    /// Total classes.
    pub total_classes: u64,
    /// Classes recovered completely.
    pub completed_classes: u64,
    /// Classes recovered partially — preserved, never dropped (DT-010).
    pub partial_classes: u64,
    /// Unsupported classes.
    pub unsupported_classes: u64,
    /// Failed classes.
    pub failed_classes: u64,
    /// Per-class views.
    pub classes: Vec<ClassView>,
}

/// One class node in the result tree (§5.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassView {
    /// Class result id text.
    pub id: String,
    /// Binary class name.
    pub class_id: String,
    /// Status name (Complete/Partial/Unsupported/Failed/…).
    pub status: String,
    /// Total methods.
    pub method_total: u64,
    /// Partially recovered methods (kept, not folded into failures).
    pub method_partial: u64,
    /// Failed methods.
    pub method_failed: u64,
}

/// Java source loaded for the Source Viewer (§5.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceView {
    /// Display name of the source artifact.
    pub display_name: String,
    /// The decoded source text.
    pub text: String,
    /// Number of lines (1-based count of newline-delimited rows).
    pub line_count: usize,
}

/// Integrity outcome for the Artifact Browser (§5.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityView {
    /// Integrity status name.
    pub status: String,
    /// Whether the artifact passed verification.
    pub valid: bool,
    /// Human-readable detail (never a raw path, §5.8).
    pub detail: Option<String>,
}

/// Configuration snapshot for the Settings page (§5.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigView {
    /// Active log level.
    pub log_level: String,
    /// Whether console logging is enabled.
    pub console_enabled: bool,
    /// Whether file logging is enabled.
    pub file_enabled: bool,
}

/// One row in the Input browser (M6-WF-01, §5.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputItem {
    /// Input id text.
    pub id: String,
    /// Classified source kind (Class/Jar/Zip/Directory).
    pub kind: String,
    /// Source file/dir name.
    pub name: String,
    /// Class count from the scan, once known.
    pub class_count: Option<u64>,
    /// Registration/scan status name.
    pub status: String,
}

// --- Presenters (§8) -------------------------------------------------------

/// Creates a project through the Project Service (M6-WF-01, §5.2). Mirrors the
/// CLI `project create` path; no desktop-side defaulting of business fields.
pub fn create_project(
    services: &ApplicationServices,
    name: String,
    description: Option<String>,
    path: Option<std::path::PathBuf>,
) -> ViewResult<ProjectItem> {
    let dto = services.project.create_project(CreateProjectRequest {
        name,
        description,
        workspace_path: path,
    })?;
    Ok(ProjectItem {
        id: dto.id.to_string(),
        name: dto.name,
        description: dto.description,
    })
}

/// Lists projects (§5.2).
pub fn present_projects(
    services: &ApplicationServices,
    limit: u32,
) -> ViewResult<Vec<ProjectItem>> {
    let page = services.project.list_projects(PageRequest::first(limit))?;
    Ok(page
        .items
        .into_iter()
        .map(|p| ProjectItem {
            id: p.id.to_string(),
            name: p.name,
            description: p.description,
        })
        .collect())
}

/// Registers, validates and scans an input, returning the WF-103 scan summary
/// (§5.3). Mirrors the CLI `input inspect` path exactly (DT-004, DT-020).
pub fn present_input_scan(
    services: &ApplicationServices,
    project_id: &ProjectId,
    source: InputSource,
) -> ViewResult<InputScanView> {
    let input = services.input.register_input(RegisterInputRequest {
        project_id: project_id.clone(),
        source,
        options: Default::default(),
    })?;
    services.input.validate_input(&input.id)?;
    let scan = services.input.scan(ScanInputRequest {
        input_id: input.id.clone(),
        options: InputScanOptions::default(),
    })?;
    Ok(summarize_scan(
        &scan.status,
        scan.total_entries,
        scan.class_entries,
        scan.rejected_entries,
        &scan.diagnostics,
    ))
}

/// Pure scan-summary mapping (Presenter Test, §13.1). Warnings and errors are
/// kept separate so a `CompleteWithWarnings` never renders as a clean pass.
pub fn summarize_scan(
    status: &InputScanStatus,
    total_entries: u64,
    class_entries: u64,
    rejected_entries: u64,
    diagnostics: &[classveil_application::input::InputDiagnostic],
) -> InputScanView {
    let warning_count = diagnostics.iter().filter(|d| d.warning).count();
    let error_count = diagnostics.iter().filter(|d| !d.warning).count();
    InputScanView {
        status: format!("{status:?}"),
        total_entries,
        class_entries,
        rejected_entries,
        warning_count,
        error_count,
    }
}

/// Reads one task's live status (§5.5, DT-006).
pub fn present_task(services: &ApplicationServices, task_id: &TaskId) -> ViewResult<TaskItem> {
    let dto = services.task.get_task(task_id)?;
    Ok(to_task_item(&dto))
}

/// Lists a project's tasks (§5.5).
pub fn present_tasks(
    services: &ApplicationServices,
    project_id: &ProjectId,
    limit: u32,
) -> ViewResult<Vec<TaskItem>> {
    let page = services
        .task
        .list_tasks(project_id, PageRequest::first(limit))?;
    Ok(page.items.iter().map(to_task_item).collect())
}

fn to_task_item(dto: &classveil_application::dto::TaskDto) -> TaskItem {
    TaskItem {
        id: dto.id.to_string(),
        status: dto.status,
        input_id: dto.input_id.to_string(),
        progress: dto.progress.clone(),
    }
}

/// Requests cancellation and reports the resulting state (§5.5, DT-007). The
/// UI must still distinguish "requested" from "completed" via a follow-up read.
pub fn cancel_task(services: &ApplicationServices, task_id: &TaskId) -> ViewResult<TaskItem> {
    let dto = services.task.cancel_task(task_id)?;
    Ok(to_task_item(&dto))
}

/// Reads the authoritative hierarchical result for a task (§5.6, DT-009).
/// Returns `None` when the task has not published a result yet.
pub fn present_result(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<Option<ResultView>> {
    let owned = services.result_rich.get_task_result(task_id)?;
    Ok(owned
        .as_ref()
        .map(|result| summarize_result(&TaskResultDto::from(result))))
}

/// Pure result-tree mapping (Presenter Test, DT-009/DT-010). Partial and
/// unsupported classes are carried through verbatim; they are never folded into
/// failures or averaged into a single quality score (§5.6, DT-010).
pub fn summarize_result(dto: &TaskResultDto) -> ResultView {
    ResultView {
        task_id: dto.task_id.clone(),
        status: format!("{:?}", dto.status),
        total_classes: dto.summary.total_classes,
        completed_classes: dto.summary.completed_classes,
        partial_classes: dto.summary.partial_classes,
        unsupported_classes: dto.summary.unsupported_classes,
        failed_classes: dto.summary.failed_classes,
        classes: dto
            .class_results
            .iter()
            .map(|class| ClassView {
                id: class.id.clone(),
                class_id: class.class_id.clone(),
                status: format!("{:?}", class.status),
                method_total: class.method_summary.total,
                method_partial: class.method_summary.partial,
                method_failed: class.method_summary.failed,
            })
            .collect(),
    }
}

/// Lists a task's artifacts, exposing no internal storage path (§5.8).
pub fn present_artifacts(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<Vec<ArtifactItem>> {
    let page = services
        .artifact_application
        .list(task_id, ArtifactQuery::default())?;
    Ok(page
        .items
        .iter()
        .map(|a| ArtifactItem {
            id: a.id.to_string(),
            artifact_type: format!("{:?}", a.artifact_type),
            role: format!("{:?}", a.role),
            display_name: a.display_name.as_str().to_string(),
            status: format!("{:?}", a.status),
            size_bytes: a.size_bytes,
            readable: a.status == ArtifactStatus::Available,
        })
        .collect())
}

/// Lists a project's registered inputs (M6-WF-01, §5.3).
pub fn present_inputs(
    services: &ApplicationServices,
    project_id: &ProjectId,
    limit: u32,
) -> ViewResult<Vec<InputItem>> {
    let page = services
        .input
        .list_inputs(project_id, PageRequest::first(limit))?;
    Ok(page
        .items
        .iter()
        .map(|i| InputItem {
            id: i.id.to_string(),
            kind: format!("{:?}", i.source_kind),
            name: i.source_name.clone(),
            class_count: i.class_count,
            status: format!("{:?}", i.status),
        })
        .collect())
}

/// Removes one registered input (M6-WF-01, §5.3).
pub fn remove_input(services: &ApplicationServices, input_id: &InputId) -> ViewResult<()> {
    services.input.remove_input(input_id)?;
    Ok(())
}

/// Lists every *available* generated-source artifact of a task as
/// (artifact id, display name) — the source of Source Viewer tabs and of the
/// class outline view (M6-WF-01, §5.7).
pub fn source_artifacts(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<Vec<(ArtifactId, String)>> {
    let page = services
        .artifact_application
        .list(task_id, ArtifactQuery::default())?;
    Ok(page
        .items
        .iter()
        .filter(|a| {
            a.artifact_type == ArtifactType::SourceCode && a.status == ArtifactStatus::Available
        })
        .map(|a| (a.id.clone(), a.display_name.as_str().to_string()))
        .collect())
}

/// Whether a source artifact's display name belongs to a binary class name
/// (`com.example.Foo` ↔ `Foo.java`). A class matches the artifact named after
/// any segment of its inner-class chain; a miss is a miss — nothing is
/// guessed (§5.7).
#[must_use]
pub fn source_matches_class(display_name: &str, class_id: &str) -> bool {
    let stem = display_name
        .rsplit_once('.')
        .map_or(display_name, |(s, _)| s);
    if stem.is_empty() {
        return false;
    }
    let simple = class_id.rsplit('.').next().unwrap_or(class_id);
    simple.split('$').any(|segment| segment == stem)
}

/// Reads a source artifact through the Artifact Service (§5.7, DT-011). The
/// physical path is never handed to the viewer; only decoded bytes are.
pub fn present_source(
    services: &ApplicationServices,
    artifact_id: &ArtifactId,
) -> ViewResult<SourceView> {
    let artifact = services
        .artifact_application
        .get(artifact_id)?
        .ok_or_else(|| {
            ViewError::new(
                "CV-APP-NOT-001",
                format!("artifact '{artifact_id}' does not exist"),
            )
        })?;
    if artifact.status != ArtifactStatus::Available {
        return Err(ViewError::new(
            "CV-APP-ART-001",
            format!(
                "artifact '{artifact_id}' is {:?} and cannot be previewed",
                artifact.status
            ),
        ));
    }
    let mut reader = services.artifact_application.open(artifact_id)?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|source| {
        ViewError::new(
            "CV-APP-ART-001",
            format!("failed to read artifact '{artifact_id}': {source}"),
        )
    })?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let line_count = text.lines().count().max(usize::from(!text.is_empty()));
    Ok(SourceView {
        display_name: artifact.display_name.as_str().to_string(),
        text,
        line_count,
    })
}

/// Finds the first available generated-source artifact for a task (§5.7).
pub fn find_source_artifact(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<Option<ArtifactId>> {
    let page = services
        .artifact_application
        .list(task_id, ArtifactQuery::default())?;
    Ok(page
        .items
        .iter()
        .find(|a| {
            a.artifact_type == ArtifactType::SourceCode && a.status == ArtifactStatus::Available
        })
        .map(|a| a.id.clone()))
}

/// Verifies artifact integrity through the Artifact Service (§5.8, DT-015).
pub fn verify_artifact(
    services: &ApplicationServices,
    artifact_id: &ArtifactId,
) -> ViewResult<IntegrityView> {
    let result = services.artifact_application.verify(artifact_id)?;
    Ok(IntegrityView {
        status: format!("{:?}", result.status),
        valid: result.status.is_valid(),
        detail: result.detail,
    })
}

/// Exports an artifact's bytes to `path` (§5.8, DT-014). Returns the byte count
/// written; failure to read surfaces as a stable artifact error.
pub fn export_artifact(
    services: &ApplicationServices,
    artifact_id: &ArtifactId,
    path: &Path,
) -> ViewResult<u64> {
    let mut reader = services.artifact_application.open(artifact_id)?;
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|source| {
        ViewError::new(
            "CV-APP-ART-001",
            format!("failed to read artifact '{artifact_id}': {source}"),
        )
    })?;
    std::fs::write(path, &bytes).map_err(|source| {
        ViewError::new(
            "CV-APP-STO-001",
            format!("failed to write '{}': {source}", path.display()),
        )
    })?;
    Ok(bytes.len() as u64)
}

/// Queries diagnostics for a task, optionally filtered by severity (§5.9).
pub fn present_diagnostics(
    services: &ApplicationServices,
    task_id: &TaskId,
    severities: Vec<DiagnosticSeverity>,
    limit: u32,
) -> ViewResult<Vec<DiagnosticItem>> {
    let page = services.diagnostics_application.query(DiagnosticQuery {
        filter: DiagnosticFilter {
            task_id: Some(task_id.clone()),
            severities,
            ..Default::default()
        },
        pagination: PageRequest::first(limit),
        ..Default::default()
    })?;
    Ok(page
        .items
        .iter()
        .map(|d| DiagnosticItem {
            id: d.id.to_string(),
            severity: format!("{:?}", d.severity),
            code: d.code.to_string(),
            title: d.title.clone(),
            message: d.message.clone(),
            task_id: d.context.task_id.as_ref().map(|t| t.to_string()),
            class_id: d.context.class_id.clone(),
            method_id: d.context.method_id.clone(),
        })
        .collect())
}

/// Counts diagnostics for a task by severity (§5.9, Dashboard).
pub fn present_diagnostic_counts(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<CountsView> {
    let counts = services.diagnostics_application.count(DiagnosticFilter {
        task_id: Some(task_id.clone()),
        ..Default::default()
    })?;
    Ok(CountsView {
        trace: counts.trace,
        info: counts.info,
        warning: counts.warning,
        error: counts.error,
        fatal: counts.fatal,
        total: counts.total,
    })
}

/// Reads the resolved configuration snapshot (§5.10).
pub fn present_config(services: &ApplicationServices) -> ViewResult<ConfigView> {
    let config = services.configuration.get_configuration()?;
    Ok(ConfigView {
        log_level: config.logging.level.clone(),
        console_enabled: config.logging.console_enabled,
        file_enabled: config.logging.file_enabled,
    })
}

/// Validates the current configuration (§5.10, DT-017). Returns `Ok` or a
/// validation error whose message is safe to display.
pub fn validate_config(services: &ApplicationServices) -> ViewResult<()> {
    let config = services.configuration.get_configuration()?;
    services.configuration.validate_configuration(&config)?;
    Ok(())
}

// --- Source Map positioning (§5.7, DT-012) ---------------------------------

/// A line-anchored annotation shown next to a source line (M6-WF-02/03).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMarker {
    /// 1-based source line.
    pub line: usize,
    /// Severity name (`warning` / `error` / `info` / `uncertain`).
    pub severity: String,
    /// Stable diagnostic code, or `uncertain` for fidelity placeholders.
    pub code: String,
    /// Short explanation rendered as the inline tooltip.
    pub text: String,
}

/// Lines carrying M4 fidelity placeholders (`/* classveil: … */`) mark output
/// whose semantics are uncertain; the viewer shows them as inline bands instead
/// of hiding the doubt (M6-WF-02, “不确定语义标识”). Pure and exact.
#[must_use]
pub fn uncertainty_markers(text: &str) -> Vec<SourceMarker> {
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.contains("/* classveil:"))
        .map(|(idx, line)| SourceMarker {
            line: idx + 1,
            severity: "uncertain".into(),
            code: "uncertain".into(),
            text: line.split_once("/* classveil:").map_or_else(
                || "uncertain semantics".into(),
                |(_, rest)| rest.replace("*/", "").trim().to_string(),
            ),
        })
        .collect()
}

/// Anchors diagnostics onto the outline: a method-bound diagnostic marks its
/// declaration line, a class-bound one the type line. A diagnostic that
/// anchors nowhere stays list-only — no fabricated positions (M6-WF-03).
#[must_use]
pub fn diagnostic_markers(
    diagnostics: &[DiagnosticItem],
    outlines: &[ClassOutline],
) -> Vec<SourceMarker> {
    let mut markers = Vec::new();
    for d in diagnostics {
        let anchored = if let Some(method_id) = &d.method_id {
            outlines
                .iter()
                .find_map(|class| {
                    class.methods.iter().find(|m| {
                        method_id.contains(&m.name) || m.name.contains(method_id.as_str())
                    })
                })
                .map(|m| (m.line, m.name.clone()))
        } else if let Some(class_id) = &d.class_id {
            let simple = class_id.rsplit('.').next().unwrap_or(class_id);
            outlines
                .iter()
                .find(|c| c.name == simple || simple.contains(&c.name))
                .map(|c| (c.line, c.name.clone()))
        } else {
            None
        };
        if let Some((line, target)) = anchored {
            markers.push(SourceMarker {
                line,
                severity: d.severity.clone(),
                code: d.code.clone(),
                text: format!("{target}: {}", d.message),
            });
        }
    }
    markers
}

/// Case-insensitive line search returning 1-based line numbers (M6-WF-02).
/// An empty query matches nothing rather than everything.
#[must_use]
pub fn find_matches(text: &str, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    text.lines()
        .enumerate()
        .filter(|(_, line)| line.to_lowercase().contains(&needle))
        .map(|(idx, _)| idx + 1)
        .collect()
}

/// Resolves a UTF-8 byte offset within `text` to a 1-based line number.
///
/// Strict boundaries (§5.7): only genuine byte offsets resolve. A negative or
/// out-of-range offset yields `None` rather than a fabricated line, so a
/// missing Source Map never invents a source position.
pub fn line_of_byte_offset(text: &str, byte_offset: usize) -> Option<usize> {
    if byte_offset > text.len() || !text.is_char_boundary(byte_offset) {
        return None;
    }
    let line = text[..byte_offset].matches('\n').count() + 1;
    Some(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use classveil_application::common::Timestamp;

    fn class(
        status: classveil_application::result::ClassResultStatus,
        partial: u64,
    ) -> TaskResultDto {
        TaskResultDto {
            id: "res-1".into(),
            task_id: "task-1".into(),
            status: classveil_application::common::ResultStatus::Partial,
            summary: classveil_application::result::ResultSummary {
                total_classes: 2,
                completed_classes: 1,
                partial_classes: 1,
                unsupported_classes: 0,
                failed_classes: 0,
                skipped_classes: 0,
                ..Default::default()
            },
            diagnostics: Default::default(),
            class_results: vec![classveil_application::result::ClassResultDto {
                id: "cls-1".into(),
                class_id: "com.example.Foo".into(),
                class_name: None,
                package_name: None,
                status,
                method_summary: classveil_application::result::MethodSummary {
                    total: 3,
                    completed: 1,
                    partial,
                    unsupported: 0,
                    failed: 1,
                    skipped: 0,
                },
                artifacts: vec![],
                diagnostics: Default::default(),
                quality: None,
                methods: vec![],
            }],
            pipeline_version: "1".into(),
            engine_version: "1".into(),
            created_at: Timestamp::from_unix_millis(0),
            completed_at: None,
        }
    }

    #[test]
    fn summarize_result_preserves_partial_classes() {
        // DT-010: partial recovery is carried through verbatim, not dropped.
        let dto = class(classveil_application::result::ClassResultStatus::Partial, 1);
        let view = summarize_result(&dto);
        assert_eq!(view.partial_classes, 1);
        assert_eq!(view.completed_classes, 1);
        assert_eq!(view.status, "Partial");
        assert_eq!(view.classes.len(), 1);
        assert_eq!(view.classes[0].method_partial, 1);
        assert_eq!(view.classes[0].status, "Partial");
    }

    #[test]
    fn uncertainty_and_diagnostic_markers_anchor_only_real_lines() {
        let text = "class Foo {\n    int x; /* classveil: unresolved constant */\n}\n";
        let um = uncertainty_markers(text);
        assert_eq!(um.len(), 1);
        assert_eq!(um[0].line, 2);
        assert!(um[0].text.contains("unresolved constant"));

        let outlines = vec![ClassOutline {
            name: "Foo".into(),
            kind: "class".into(),
            package: String::new(),
            line: 1,
            methods: vec![crate::outline::OutlineEntry {
                name: "run".into(),
                signature: "void run()".into(),
                line: 42,
            }],
            fields: vec![],
        }];
        let diag = DiagnosticItem {
            id: "d-1".into(),
            severity: "Warning".into(),
            code: "CV-APP-M4-002".into(),
            title: "partial".into(),
            message: "method partially recovered".into(),
            task_id: None,
            class_id: Some("com.example.Foo".into()),
            method_id: Some("run".into()),
        };
        let marks = diagnostic_markers(std::slice::from_ref(&diag), &outlines);
        assert_eq!(marks.len(), 1);
        assert_eq!(
            marks[0].line, 42,
            "method diagnostic lands on its declaration"
        );
        // Without a method id it anchors on the class line.
        let class_only = DiagnosticItem {
            method_id: None,
            ..diag
        };
        let marks = diagnostic_markers(&[class_only], &outlines);
        assert_eq!(marks[0].line, 1);
        // An unrelated diagnostic anchors nowhere.
        let loose = DiagnosticItem {
            method_id: Some("ghost".into()),
            ..Default::default()
        };
        assert!(diagnostic_markers(&[loose], &outlines).is_empty());
    }

    #[test]
    fn search_is_case_insensitive_and_empty_query_matches_nothing() {
        let text = "public void Run()\nrun again\nother";
        assert_eq!(find_matches(text, "void run"), vec![1]);
        assert_eq!(find_matches(text, "RUN"), vec![1, 2]);
        assert!(find_matches(text, "").is_empty());
    }

    #[test]
    fn source_matching_binds_classes_to_their_artifacts() {
        assert!(source_matches_class("Foo.java", "com.example.Foo"));
        assert!(source_matches_class("Bar.java", "com.example.Foo$Bar"));
        assert!(!source_matches_class("Baz.java", "com.example.Foo"));
        assert!(!source_matches_class(".java", "com.example.Foo"));
    }

    #[test]
    fn view_error_uses_shared_user_facing_message() {
        // DT-020: the same ApplicationError projects to the same text the CLI
        // would show (both go through `to_user_facing`).
        let err = ViewError::from(&ApplicationError::NotFound {
            entity: "artifact",
            id: "a-1".into(),
        });
        assert!(err.message.contains("a-1"));
        assert!(err.display().starts_with("CV-APP"));
    }

    #[test]
    fn source_map_line_resolution_is_strict() {
        // DT-012: real byte offsets resolve; unknown positions never fabricate.
        let text = "line one\nline two\nline three\n";
        assert_eq!(line_of_byte_offset(text, 0), Some(1));
        assert_eq!(line_of_byte_offset(text, 9), Some(2)); // after first \n
        assert_eq!(line_of_byte_offset(text, text.len()), Some(4));
        assert_eq!(line_of_byte_offset(text, text.len() + 5), None);
    }

    #[test]
    fn source_map_resolution_refuses_a_mid_char_boundary() {
        // UTF-8 byte index that is not a char boundary must not resolve to a
        // fabricated line (§5.7: byte offset ≠ UI column).
        let text = "héllo\nworld";
        // The é occupies two bytes at offset 1..3; offset 2 is inside it.
        assert!(!text.is_char_boundary(2));
        assert_eq!(line_of_byte_offset(text, 2), None);
        assert_eq!(line_of_byte_offset(text, 3), Some(1));
    }
}
