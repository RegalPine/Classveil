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

use classveil_application::artifact::{Artifact, ArtifactQuery, ArtifactStatus, ArtifactType};
use classveil_application::assembly::ApplicationServices;
use classveil_application::common::{
    ArtifactId, InputId, MAX_PAGE_SIZE, PageRequest, ProjectId, TaskId, TaskStatus,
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
///
/// Only what `ProjectDto` actually reports is carried. The prototype's
/// `目标版本` / `Class 数量` columns have no project-level field behind them,
/// so the Desktop renders timestamps and the description instead of inventing
/// a number (§9.3: a missing fact stays missing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectItem {
    /// Project id text.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Creation time, UTC text (`YYYY-MM-DD HH:MM:SS`).
    pub created_at: String,
    /// Last update time, UTC text.
    pub updated_at: String,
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
    /// Current pipeline stage, when the runtime reported one.
    pub stage: Option<String>,
    /// Completed units, when known.
    pub completed_units: Option<u64>,
    /// Total units, when known.
    pub total_units: Option<u64>,
    /// Real percentage, only when both counts exist.
    pub percentage: Option<f32>,
    /// Submission time, UTC text.
    pub created_at: String,
    /// Start time, UTC text, once running.
    pub started_at: Option<String>,
    /// Completion time, UTC text, once terminal.
    pub completed_at: Option<String>,
    /// Wall-clock duration from submission to start/completion, when both ends
    /// are known. `None` while the task is still in flight.
    pub elapsed: Option<String>,
}

impl TaskItem {
    /// The badge label (`Running`, `CompletedWithWarnings`, …).
    #[must_use]
    pub fn status_text(&self) -> String {
        format!("{:?}", self.status)
    }

    /// Whether cancellation is still a meaningful action for this row.
    #[must_use]
    pub fn cancellable(&self) -> bool {
        self.status.is_cancellable()
    }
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
    /// Serialization format name (Java/Json/…), separate from the type.
    pub format: String,
    /// Full lowercase hex digest, once published.
    pub content_hash: Option<String>,
    /// The digest shortened for a table cell, or the empty marker.
    pub hash_text: String,
    /// Human-readable size (`48.2 KB`), or the empty marker.
    pub size_text: String,
    /// The class/file this artifact belongs to, read off `display_name`.
    pub owner: String,
    /// Registration time, UTC text.
    pub created_at: String,
    /// Publication time, UTC text, once Available.
    pub published_at: Option<String>,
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
    /// Domain area label, spaced for display (`Class Parsing`).
    pub category: String,
    /// Lifecycle status name (Active/Resolved/Suppressed).
    pub state: String,
    /// Producing pipeline stage, when the finding carries one.
    pub stage: Option<String>,
    /// Creation time, UTC text.
    pub created_at: String,
    /// Source/bytecode position, only when the location resolves one.
    pub position: Option<String>,
    /// Supporting evidence, in ingest order.
    pub evidence: Vec<EvidenceView>,
}

impl DiagnosticItem {
    /// `Class#method` for the relation column; a class-only finding shows the
    /// class, and one with no context shows nothing rather than a placeholder.
    #[must_use]
    pub fn relation(&self) -> String {
        match (&self.class_id, &self.method_id) {
            (Some(class), Some(method)) => format!("{class}#{method}"),
            (Some(class), None) => class.clone(),
            (None, Some(method)) => format!("#{method}"),
            (None, None) => String::new(),
        }
    }
}

/// One evidence line of a diagnostic (§5.9 detail pane).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceView {
    /// Evidence kind name (`BytecodeOffset`, …).
    pub kind: String,
    /// The observation, verbatim.
    pub description: String,
    /// Confidence label (`Certain`, …).
    pub confidence: String,
    /// Artifact / correlation reference, when the payload lives elsewhere.
    pub reference: Option<String>,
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
    /// Skipped classes, reported separately from failures.
    pub skipped_classes: u64,
    /// Rolled-up method counts, kept apart from the class counts (§7.4).
    pub methods: MethodCounts,
    /// Diagnostic counts of the result.
    pub diagnostics: DiagSummary,
    /// Publication time, UTC text.
    pub created_at: String,
    /// Terminal time, UTC text, once the result is complete.
    pub completed_at: Option<String>,
    /// Pipeline version stamp.
    pub pipeline_version: String,
    /// Engine version stamp.
    pub engine_version: String,
    /// Per-class views.
    pub classes: Vec<ClassView>,
}

/// The four recovery buckets of one scope, never collapsed into a percentage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MethodCounts {
    /// Total methods.
    pub total: u64,
    /// Completed methods.
    pub completed: u64,
    /// Partial methods.
    pub partial: u64,
    /// Unsupported methods.
    pub unsupported: u64,
    /// Failed methods.
    pub failed: u64,
}

/// Diagnostic totals of a result (§5.9). `unsupported` is its own bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiagSummary {
    /// Total findings.
    pub total: u64,
    /// Errors.
    pub errors: u64,
    /// Warnings.
    pub warnings: u64,
    /// Infos.
    pub infos: u64,
    /// Unsupported findings.
    pub unsupported: u64,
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
    /// Fully recovered methods.
    pub method_completed: u64,
    /// Unsupported methods (its own bucket, never merged with failed).
    pub method_unsupported: u64,
    /// Package, when the engine recovered one.
    pub package: Option<String>,
    /// Diagnostic counts of this class.
    pub diagnostics: DiagSummary,
    /// Engine-reported fidelity as a 0–100 integer, only when it assessed one.
    pub fidelity: Option<u32>,
    /// The engine's own quality label (`87.5 · B`), when produced.
    pub quality: Option<String>,
    /// Artifacts referenced by this class result.
    pub artifacts: usize,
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

// --- Dashboard aggregates --------------------------------------------------

/// The task roll-up the Dashboard metric rail and the Task Center tabs show.
///
/// It is derived from the task list the shell already loaded, so the Dashboard
/// needs no query of its own and can never show a number the list does not
/// support. Buckets stay separate: a `Partial` is not counted as completed and a
/// `Cancelled` is not counted as failed (§9.3, DT-007).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TaskTotals {
    /// Rows in the list.
    pub total: usize,
    /// Created / queued / dispatching / running — work that can still change.
    pub in_flight: usize,
    /// Cancellation requested but not yet terminal.
    pub cancelling: usize,
    /// Completed without warnings.
    pub completed: usize,
    /// Completed with warnings — its own band, never folded into `completed`.
    pub with_warnings: usize,
    /// Partially recovered.
    pub partial: usize,
    /// Failed.
    pub failed: usize,
    /// Cancelled by the user.
    pub cancelled: usize,
    /// Stopped by a resource limit.
    pub resource_limited: usize,
    /// Sum of reported completed units.
    pub units_done: u64,
    /// Sum of reported total units; only meaningful with [`TaskTotals::units_known`].
    pub units_total: u64,
    /// Whether every task that reported progress gave a real denominator.
    pub units_known: bool,
}

/// Rolls one task list up into Dashboard counts (pure, Presenter Test §13.1).
#[must_use]
pub fn summarize_tasks(tasks: &[TaskItem]) -> TaskTotals {
    let mut totals = TaskTotals {
        total: tasks.len(),
        units_known: true,
        ..Default::default()
    };
    for task in tasks {
        match task.status {
            TaskStatus::Created
            | TaskStatus::Queued
            | TaskStatus::Dispatching
            | TaskStatus::Running => totals.in_flight += 1,
            TaskStatus::Cancelling => totals.cancelling += 1,
            TaskStatus::Completed => totals.completed += 1,
            TaskStatus::CompletedWithWarnings => totals.with_warnings += 1,
            TaskStatus::Partial => totals.partial += 1,
            TaskStatus::Failed => totals.failed += 1,
            TaskStatus::Cancelled => totals.cancelled += 1,
            TaskStatus::ResourceLimited => totals.resource_limited += 1,
        }
        totals.units_done = totals
            .units_done
            .saturating_add(task.completed_units.unwrap_or(0));
        match task.total_units {
            Some(total) => totals.units_total = totals.units_total.saturating_add(total),
            // A running task that reports units without a total makes the
            // denominator unknown; the rail then shows `N / —` (§7.4).
            None if task.completed_units.is_some() => totals.units_known = false,
            _ => {}
        }
    }
    totals
}

/// The artifact roll-up the Dashboard card and the Artifact Browser header show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArtifactTotals {
    /// Rows in the list.
    pub total: usize,
    /// Readable (`Available`) artifacts.
    pub available: usize,
    /// Artifacts whose content is not readable right now.
    pub unavailable: usize,
    /// Published bytes.
    pub bytes: u64,
    /// Whether every row reported a size (`false` → the total is a floor).
    pub complete: bool,
}

/// Rolls one artifact list up (pure). A size that was never published is
/// skipped and flagged through [`ArtifactTotals::complete`] instead of being
/// counted as zero bytes (§5.8).
#[must_use]
pub fn summarize_artifacts(items: &[ArtifactItem]) -> ArtifactTotals {
    let mut totals = ArtifactTotals {
        total: items.len(),
        complete: true,
        ..Default::default()
    };
    for item in items {
        if item.readable {
            totals.available += 1;
        } else {
            totals.unavailable += 1;
        }
        match item.size_bytes {
            Some(size) => totals.bytes = totals.bytes.saturating_add(size),
            None => totals.complete = false,
        }
    }
    totals
}

// --- Formatting primitives -------------------------------------------------
//
// The crate carries no date/number-formatting dependency (dependency policy), so
// the handful of formats the prototype's tables need are implemented here as
// pure functions and unit-tested. Every one of them is *total*: an absent value
// becomes [`EMPTY_CELL`] rather than a fabricated zero, and a real value is
// never rounded into a claim the DTO did not make.

/// The prototype's marker for "this row has no such value".
pub const EMPTY_CELL: &str = "—";

/// Days since 1970-01-01 → UTC (year, month, day). Howard Hinnant's
/// `civil_from_days`: exact for the whole proleptic Gregorian range a
/// [`classveil_application::common::Timestamp`] can hold, leap years included.
#[must_use]
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // day of era, [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // year of era
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // day of year
    let mp = (5 * doy + 2) / 153; // [0, 11], March-based
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

/// Splits epoch millis into UTC `(year, month, day, hour, minute, second)`.
/// Pre-1970 stamps use Euclid arithmetic, so the clock part never goes negative.
#[must_use]
pub fn utc_parts(millis: i64) -> (i64, u32, u32, u32, u32, u32) {
    let secs = millis.div_euclid(1_000);
    let day = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(day);
    (
        year,
        month,
        day,
        (tod / 3_600) as u32,
        (tod % 3_600 / 60) as u32,
        (tod % 60) as u32,
    )
}

/// `YYYY-MM-DD HH:MM:SS` — the detail-pane timestamp.
#[must_use]
pub fn utc_text(millis: i64) -> String {
    let (y, m, d, h, mi, s) = utc_parts(millis);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// `MM-DD HH:MM` — the compact form a table cell uses.
#[must_use]
pub fn utc_compact(millis: i64) -> String {
    let (_, m, d, h, mi, _) = utc_parts(millis);
    format!("{m:02}-{d:02} {h:02}:{mi:02}")
}

/// `YYYY-MM-DD` — a date-only cell (project list).
#[must_use]
pub fn utc_date(millis: i64) -> String {
    let (y, m, d, ..) = utc_parts(millis);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A wall-clock duration as the prototype writes it: `850 ms`, `42s`,
/// `3m 12s`, `1h 04m`. A negative span is reported as `0 ms` rather than
/// pretending a clock ran backwards.
#[must_use]
pub fn elapsed_text(from: i64, to: i64) -> String {
    let ms = to.saturating_sub(from).max(0);
    if ms < 1_000 {
        return format!("{ms} ms");
    }
    let secs = ms / 1_000;
    if secs < 60 {
        return format!("{secs}s");
    }
    if secs < 3_600 {
        return format!("{}m {:02}s", secs / 60, secs % 60);
    }
    format!("{}h {:02}m", secs / 3_600, secs % 3_600 / 60)
}

/// Byte length → `48.2 KB`. `None` (an unpublished artifact has no size) is the
/// empty marker, never `0 B`.
#[must_use]
pub fn bytes_text(bytes: Option<u64>) -> String {
    let Some(value) = bytes else {
        return EMPTY_CELL.to_owned();
    };
    if value < 1024 {
        return format!("{value} B");
    }
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    let mut scaled = value as f64 / 1024.0;
    let mut unit = 0usize;
    while scaled >= 1024.0 && unit + 1 < UNITS.len() {
        scaled /= 1024.0;
        unit += 1;
    }
    format!("{scaled:.1} {}", UNITS[unit])
}

/// A hex digest shortened to `first8…last6`, the prototype's SHA-256 cell. A
/// stored `algorithm:hex` prefix is dropped; a short value is kept whole.
#[must_use]
pub fn short_hash(hash: Option<&str>) -> String {
    let Some(raw) = hash else {
        return EMPTY_CELL.to_owned();
    };
    let hex = raw.rsplit(':').next().unwrap_or(raw);
    let chars: Vec<char> = hex.chars().collect();
    if chars.len() <= 14 {
        return hex.to_owned();
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    format!("{head}…{tail}")
}

/// The owner a display name stands for: `Foo.java` → `Foo`,
/// `org/springframework/Foo.class` → `Foo`. The stem is what the prototype
/// shows in the artifact table's 归属对象 column.
#[must_use]
pub fn class_stem(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match last.rsplit_once('.') {
        Some((head, _)) if !head.is_empty() => head.to_owned(),
        _ => last.to_owned(),
    }
}

/// `class_parsing` → `Class Parsing`. Used for the diagnostic category, whose
/// persisted label is a snake-case identifier (§5.9).
#[must_use]
pub fn pretty_label(raw: &str) -> String {
    raw.split(['_', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A fidelity label from the engine's own 0–100 score, `87.5 · B` when the
/// report also carries a grade. `None` score → `None`: an unassessed result is
/// shown as absent, never as `0`.
#[must_use]
pub fn quality_label(score: Option<f32>, grade: Option<&str>) -> Option<String> {
    let score = score?;
    let value = format!("{score:.1}");
    Some(match grade {
        Some(grade) if !grade.is_empty() => format!("{value} · {grade}"),
        _ => value,
    })
}

/// The same score as a 0–100 integer for a progress rail; out-of-range scores
/// clamp into the band instead of drawing a rail that overshoots.
#[must_use]
pub fn fidelity_percent(score: Option<f32>) -> Option<u32> {
    score.map(|value| value.clamp(0.0, 100.0).round() as u32)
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
        created_at: utc_text(dto.created_at.as_unix_millis()),
        updated_at: utc_text(dto.updated_at.as_unix_millis()),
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
            created_at: utc_text(p.created_at.as_unix_millis()),
            updated_at: utc_text(p.updated_at.as_unix_millis()),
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
    let created = dto.created_at.as_unix_millis();
    // The end of the span is the completion time when there is one; a task that
    // is still running has no duration yet, so the row shows none (§7.4).
    let elapsed = dto
        .completed_at
        .or(dto.started_at)
        .map(|end| elapsed_text(created, end.as_unix_millis()));
    TaskItem {
        id: dto.id.to_string(),
        status: dto.status,
        input_id: dto.input_id.to_string(),
        progress: dto.progress.clone(),
        stage: dto.progress.current_stage.clone(),
        completed_units: dto.progress.completed_units,
        total_units: dto.progress.total_units,
        percentage: dto.progress.percentage,
        created_at: utc_text(created),
        started_at: dto.started_at.map(|stamp| utc_text(stamp.as_unix_millis())),
        completed_at: dto
            .completed_at
            .map(|stamp| utc_text(stamp.as_unix_millis())),
        elapsed,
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
        skipped_classes: dto.summary.skipped_classes,
        methods: MethodCounts {
            total: dto.summary.total_methods,
            completed: dto.summary.completed_methods,
            partial: dto.summary.partial_methods,
            unsupported: dto.summary.unsupported_methods,
            failed: dto.summary.failed_methods,
        },
        diagnostics: to_diag_summary(&dto.diagnostics),
        created_at: utc_text(dto.created_at.as_unix_millis()),
        completed_at: dto
            .completed_at
            .map(|stamp| utc_text(stamp.as_unix_millis())),
        pipeline_version: dto.pipeline_version.clone(),
        engine_version: dto.engine_version.clone(),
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
                method_completed: class.method_summary.completed,
                method_unsupported: class.method_summary.unsupported,
                // Stored first, derived second: a result written after the pipeline
                // began carrying its package keeps that value, and an older database
                // (where the column is NULL for every row) still groups by the package
                // its own binary names state.
                package: class
                    .package_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .or_else(|| package_of_binary_name(&class.class_id)),
                diagnostics: to_diag_summary(&class.diagnostics),
                fidelity: fidelity_percent(class.quality.as_ref().and_then(|q| q.score)),
                quality: class
                    .quality
                    .as_ref()
                    .and_then(|q| quality_label(q.score, q.grade.as_deref())),
                artifacts: class.artifacts.len(),
            })
            .collect(),
    }
}

/// Diagnostic totals of one scope, buckets preserved (§5.9).
#[must_use]
fn to_diag_summary(dto: &classveil_application::result::DiagnosticsSummaryDto) -> DiagSummary {
    DiagSummary {
        total: dto.total,
        errors: dto.errors,
        warnings: dto.warnings,
        infos: dto.infos,
        unsupported: dto.unsupported,
    }
}

// --- Artifact listing ------------------------------------------------------

/// Every artifact row a task owns, walking the service's bounded pages.
///
/// The Artifact Service answers with at most [`MAX_PAGE_SIZE`] rows and a real jar
/// publishes far more than one page: reading a single page made a 233-file task open
/// as 50 files, silently dropping the explorer rows, the source tabs, the package
/// folders and the exported sources that came after the page boundary. The listing is
/// ordered `created_at, id`, so following `has_more` reaches every row exactly once.
fn list_all_artifacts(
    services: &ApplicationServices,
    task_id: &TaskId,
    mut query: ArtifactQuery,
) -> ViewResult<Vec<Artifact>> {
    let mut all = Vec::new();
    let mut offset = 0u64;
    loop {
        query.page = PageRequest {
            offset,
            limit: MAX_PAGE_SIZE,
        };
        let page = services.artifact_application.list(task_id, query.clone())?;
        let has_more = page.has_more;
        let fetched = page.items.len();
        all.extend(page.items);
        offset += fetched as u64;
        // Either stop condition is enough on its own: an empty page can never be
        // followed by more rows, and a full page only continues when the service
        // says rows remain.
        if fetched == 0 || !has_more {
            return Ok(all);
        }
    }
}

/// The listing every source-facing feature reads: generated sources that still have
/// readable bytes.
fn source_query() -> ArtifactQuery {
    ArtifactQuery {
        artifact_type: Some(ArtifactType::SourceCode),
        status: Some(ArtifactStatus::Available),
        ..ArtifactQuery::default()
    }
}

/// Lists a task's artifacts, exposing no internal storage path (§5.8).
pub fn present_artifacts(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<Vec<ArtifactItem>> {
    let artifacts = list_all_artifacts(services, task_id, ArtifactQuery::default())?;
    Ok(artifacts
        .iter()
        .map(|a| ArtifactItem {
            id: a.id.to_string(),
            artifact_type: format!("{:?}", a.artifact_type),
            role: format!("{:?}", a.role),
            display_name: a.display_name.as_str().to_string(),
            status: format!("{:?}", a.status),
            size_bytes: a.size_bytes,
            readable: a.status == ArtifactStatus::Available,
            format: format!("{:?}", a.format),
            content_hash: a.content_hash.as_ref().map(|h| h.value.clone()),
            hash_text: short_hash(a.content_hash.as_ref().map(|h| h.value.as_str())),
            size_text: bytes_text(a.size_bytes),
            owner: class_stem(a.display_name.as_str()),
            created_at: utc_compact(a.created_at.as_unix_millis()),
            published_at: a
                .published_at
                .map(|stamp| utc_compact(stamp.as_unix_millis())),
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
    let artifacts = list_all_artifacts(services, task_id, source_query())?;
    Ok(artifacts
        .iter()
        .map(|a| (a.id.clone(), a.display_name.as_str().to_string()))
        .collect())
}

// --- Source-declared packages ---------------------------------------------

/// How much of a generated source the package scan reads.
///
/// A compilation unit may put only whitespace and comments ahead of its `package`
/// declaration (JVLS 7.3), and the longest header this project's corpus carries is a
/// short licence block, so 16 KiB is headroom rather than a guess — while reading
/// every file whole would cost the shell the bytes it re-reads the moment a tab
/// opens (§7.1).
const SOURCE_HEAD: u64 = 16 * 1024;

/// How many leading lines the scan is willing to look at before concluding that a
/// file states no package.
const PACKAGE_SCAN_LINES: usize = 256;

/// What a source file's own bytes say about where it belongs.
///
/// This, and not a stored class row, is the explorer's authority for grouping: the
/// generated `.java` states its package whether or not a structured result was ever
/// published for it, which is what lets a task whose result rows were lost still
/// open as a package tree instead of a flat list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageClaim {
    /// The file opens with `package a.b.c;`.
    Declared(String),
    /// The file was read and states no package, so it *is* default-package.
    Default,
    /// Its bytes could not be read, so nothing is known about it (§9.3).
    Unreadable,
}

/// Drops `//` and `/* … */` comments from one line, carrying the open-block state
/// across lines so a declaration inside a comment is never mistaken for the file's
/// own.
fn strip_comments(line: &str, in_block: &mut bool) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.char_indices().peekable();
    while let Some((_, ch)) = chars.next() {
        // The neighbour is read as a *character*, never as the next byte: a licence
        // header full of `©` would otherwise panic the scan that runs on every task
        // load.
        let next = chars.peek().map(|(_, c)| *c);
        if *in_block {
            if ch == '*' && next == Some('/') {
                *in_block = false;
                let _ = chars.next();
            }
            continue;
        }
        if ch == '/' {
            if next == Some('*') {
                *in_block = true;
                let _ = chars.next();
                continue;
            }
            if next == Some('/') {
                break;
            }
        }
        out.push(ch);
    }
    out
}

/// Whether `word` can stand as one Java package segment.
fn is_package_segment(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) if first.is_alphabetic() || first == '_' || first == '$' => {
            chars.all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        }
        _ => false,
    }
}

/// The package a generated source declares for itself, `None` for a file that
/// declares none or whose first statement is not a package declaration.
///
/// Nothing is inferred: an unparseable declaration yields `None` rather than a
/// plausible-looking package, so a file lands at the tree's root instead of under a
/// folder the text never named (§9.3).
#[must_use]
pub fn package_of_source(text: &str) -> Option<String> {
    let mut head = String::new();
    let mut in_block = false;
    for line in text.lines().take(PACKAGE_SCAN_LINES) {
        head.push_str(strip_comments(line, &mut in_block).trim());
        head.push(' ');
        let code = head.trim();
        if code.is_empty() {
            continue;
        }
        // The first real token decides: it is either the declaration or the file
        // has none, and a header longer than the scan cap reads as "none" — the
        // honest root-level answer, since nothing here may invent a folder.
        if !code.starts_with("package") {
            return None;
        }
        // `package` has to be its own word: `packageInfo` is an identifier that
        // happens to begin with the keyword.
        if code
            .chars()
            .nth("package".len())
            .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
        {
            return None;
        }
        let rest = code["package".len()..].trim();
        let Some(declared) = rest.split_once(';').map(|(name, _)| name.trim()) else {
            head = format!("package {rest}");
            continue;
        };
        if declared.is_empty() || !declared.split('.').all(is_package_segment) {
            return None;
        }
        return Some(declared.to_owned());
    }
    None
}

/// Reads the head of every available source of a task and asks it where it lives.
///
/// One call per task load, run off the UI thread by the shell: the artifact index
/// reports no path by design (§5.8), so the file's own bytes are the only thing left
/// that knows its package.
pub fn scan_source_packages(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> ViewResult<Vec<(ArtifactId, PackageClaim)>> {
    let artifacts = list_all_artifacts(services, task_id, source_query())?;
    Ok(artifacts
        .iter()
        .map(|a| {
            let claim = match services.artifact_application.open(&a.id) {
                Err(_) => PackageClaim::Unreadable,
                Ok(mut reader) => {
                    let mut bytes = Vec::new();
                    if reader
                        .by_ref()
                        .take(SOURCE_HEAD)
                        .read_to_end(&mut bytes)
                        .is_err()
                    {
                        PackageClaim::Unreadable
                    } else {
                        let text = String::from_utf8_lossy(&bytes);
                        match package_of_source(&text) {
                            Some(package) => PackageClaim::Declared(package),
                            None => PackageClaim::Default,
                        }
                    }
                }
            };
            (a.id.clone(), claim)
        })
        .collect())
}

/// The basename of an artifact's display name, rejected when it could escape the
/// export directory (`..`, an absolute path, an empty segment).
fn export_file_name(display_name: &str) -> Option<String> {
    let base = display_name.rsplit(['/', '\\']).next().unwrap_or("");
    let leaf = base.trim();
    if leaf.is_empty() || leaf == "." || leaf == ".." {
        return None;
    }
    Some(leaf.to_owned())
}

/// What exporting a whole task wrote to disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskExport {
    /// Files written.
    pub files: usize,
    /// Bytes those files hold.
    pub bytes: u64,
    /// One entry per source that was *not* written, naming it and saying why.
    pub skipped: Vec<String>,
}

/// Writes every available source of a task under `dir`, one folder per package
/// segment (§5.8, DT-031).
///
/// The layout comes from each file's own declaration, which is what makes an export
/// compile: `javac` and every IDE expect `io/github/x/Foo.java`, not a flat pile of
/// names. Two artifacts resolving to the same path is a real clash rather than a
/// re-export, so the second one is reported instead of silently clobbering the first.
pub fn export_task_sources(
    services: &ApplicationServices,
    task_id: &TaskId,
    dir: &Path,
) -> ViewResult<TaskExport> {
    let artifacts = list_all_artifacts(services, task_id, source_query())?;
    std::fs::create_dir_all(dir).map_err(|source| {
        ViewError::new(
            "CV-APP-STO-001",
            format!("failed to create '{}': {source}", dir.display()),
        )
    })?;
    let mut summary = TaskExport::default();
    let mut written = std::collections::HashSet::new();
    for artifact in &artifacts {
        let Some(name) = export_file_name(artifact.display_name.as_str()) else {
            summary.skipped.push(format!(
                "{}: 文件名无法落到目录里",
                artifact.display_name.as_str()
            ));
            continue;
        };
        let mut path = dir.to_path_buf();
        let mut reader = match services.artifact_application.open(&artifact.id) {
            Ok(reader) => reader,
            Err(_) => {
                summary.skipped.push(format!("{name}: 产物内容读不出来"));
                continue;
            }
        };
        let mut bytes = Vec::new();
        if let Err(source) = reader.read_to_end(&mut bytes) {
            summary.skipped.push(format!("{name}: 读失败（{source}）"));
            continue;
        }
        let package = package_of_source(&String::from_utf8_lossy(&bytes)).unwrap_or_default();
        for segment in package.split('.') {
            if !segment.is_empty() {
                path.push(segment);
            }
        }
        path.push(&name);
        if !written.insert(path.clone()) {
            summary
                .skipped
                .push(format!("{name}: 与已导出的文件同名，未覆盖它"));
            continue;
        }
        let outcome = std::fs::create_dir_all(path.parent().unwrap_or(dir))
            .and_then(|()| std::fs::write(&path, &bytes));
        match outcome {
            Ok(()) => {
                summary.files += 1;
                summary.bytes += bytes.len() as u64;
            }
            Err(source) => summary
                .skipped
                .push(format!("{}: 写失败（{source}）", path.display())),
        }
    }
    Ok(summary)
}

/// The package a fully-qualified binary name carries, `None` for a default-package
/// class.
///
/// This is the JVM's own binary-name grammar — the same split the engine applies in
/// `recovery::declarations::split_binary_name` when it derives a class's package from
/// its internal name — re-expressed here because the desktop may not depend on the
/// engine crate (TECH-003). Nothing is invented: `io.github.x.Foo` states its own
/// package, and a name with no dot (`Foo`, or the pipeline's synthetic
/// `entry-7` fallback for an unreadable class) states that it has none, so it
/// belongs at the tree's root rather than under a folder no one reported (§9.3).
///
/// It exists because the persisted `package_name` column was written as `NULL` for
/// every class result until the pipeline carried the field, so a view built from an
/// older database would otherwise list every file flat.
#[must_use]
pub fn package_of_binary_name(binary: &str) -> Option<String> {
    // The last separator is what delimits the type's own name, and a `$` introduces
    // a member, local or anonymous type rather than a package (JVMS 4.2.1, 4.7) —
    // which is why `com.demo.Alpha$Nested` still reports `com.demo`. Both separator
    // spellings are accepted because a binary name reaches this crate either dotted
    // (`io.github.x.Foo`) or, for an entry read straight out of a jar, slashed.
    let index = binary.rfind(['.', '/'])?;
    let package = &binary[..index];
    (!package.is_empty()).then(|| package.to_owned())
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
    let page = services.artifact_application.list(
        task_id,
        ArtifactQuery {
            page: PageRequest::first(1),
            ..source_query()
        },
    )?;
    Ok(page.items.first().map(|a| a.id.clone()))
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
            category: pretty_label(d.category.as_str()),
            state: format!("{:?}", d.status),
            stage: d
                .context
                .stage_id
                .clone()
                .or_else(|| Some(pretty_label(d.origin.component.as_str()))),
            created_at: utc_compact(d.created_at.as_unix_millis()),
            position: location_text(d.location.as_ref()),
            evidence: d
                .evidence
                .iter()
                .map(|e| EvidenceView {
                    kind: format!("{:?}", e.evidence_type),
                    description: e.description.clone(),
                    confidence: format!("{:?}", e.confidence),
                    reference: e.reference.clone(),
                })
                .collect(),
        })
        .collect())
}

/// The most precise position a finding actually reports: a generated-source
/// line wins over a bytecode offset, and a location that resolves nothing stays
/// `None` so the row shows 无源码位置 instead of a guessed line (§5.9).
#[must_use]
pub fn location_text(
    location: Option<&classveil_application::diagnostics::DiagnosticLocation>,
) -> Option<String> {
    let location = location?;
    if let Some(line) = location
        .line
        .or(location.source_span.map(|span| span.start_line))
    {
        return Some(match location.column {
            Some(column) => format!("L{line}:{column}"),
            None => format!("L{line}"),
        });
    }
    location
        .bytecode_offset
        .map(|offset| format!("@0x{offset:02x}"))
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
    fn a_class_result_without_a_package_still_reports_one() {
        // The database this workbench reads was persisted while the pipeline wrote
        // `package_name: NULL` for every class, so the projection is the only thing
        // standing between the explorer and 233 files listed flat. The fixture above
        // carries `class_id: "com.example.Foo"` with no package — exactly that shape.
        let dto = class(classveil_application::result::ClassResultStatus::Partial, 1);
        let view = summarize_result(&dto);
        assert_eq!(view.classes[0].package.as_deref(), Some("com.example"));
    }

    #[test]
    fn a_reported_package_is_not_overwritten_by_the_derived_one() {
        let mut dto = class(classveil_application::result::ClassResultStatus::Partial, 1);
        dto.class_results[0].package_name = Some("p".into());
        let view = summarize_result(&dto);
        assert_eq!(view.classes[0].package.as_deref(), Some("p"));
        // An empty stored value claims nothing, so the name is read again rather than
        // the file being filed under a package whose label is blank (§9.3).
        dto.class_results[0].package_name = Some(String::new());
        let view = summarize_result(&dto);
        assert_eq!(view.classes[0].package.as_deref(), Some("com.example"));
    }

    #[test]
    fn a_binary_name_states_its_own_package() {
        // The JVM's rule: the last separator delimits the type, and `$` introduces a
        // member type rather than a package hop.
        assert_eq!(
            package_of_binary_name("com.demo.Alpha").as_deref(),
            Some("com.demo")
        );
        assert_eq!(
            package_of_binary_name("com.demo.Alpha$Nested").as_deref(),
            Some("com.demo")
        );
        assert_eq!(
            package_of_binary_name("io/github/x/Foo").as_deref(),
            Some("io/github/x")
        );
        // A default-package class, and the pipeline's synthetic id for an entry whose
        // bytes could not be read, report no package rather than inventing one.
        assert_eq!(package_of_binary_name("Foo"), None);
        assert_eq!(package_of_binary_name("entry-7"), None);
        assert_eq!(package_of_binary_name(""), None);
        assert_eq!(package_of_binary_name(".Foo"), None);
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
            ..Default::default()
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
    fn a_source_states_its_own_package_and_only_that_is_believed() {
        // The explorer groups on these bytes, so this parser is where a careless read
        // would file a hundred files under a folder none of them named.
        assert_eq!(
            package_of_source("package com.example;\n\npublic class A {}\n").as_deref(),
            Some("com.example")
        );
        // Comments and whitespace are all a compilation unit may put ahead of the
        // declaration (JVLS 7.3), so a licence header must not hide it.
        assert_eq!(
            package_of_source(
                "/**\n * Copyright © 2026 somebody.\n */\n// noqa\npackage a.b.c;\nimport x.Y;\n"
            )
            .as_deref(),
            Some("a.b.c")
        );
        // The default package declares nothing, which is an answer rather than a
        // failure: the file belongs at the root.
        assert_eq!(package_of_source("public class A {}\n"), None);
        assert_eq!(package_of_source(""), None);
        // A commented-out declaration is not a declaration.
        assert_eq!(
            package_of_source("// package com.example;\npublic class A {}"),
            None
        );
        // `packageInfo` is an identifier that happens to begin with the keyword.
        assert_eq!(package_of_source("String packageInfo = \"x\";"), None);
        // A declaration that cannot be parsed is refused, not tidied up.
        assert_eq!(package_of_source("package com..example;"), None);
        assert_eq!(package_of_source("package 1bad;"), None);
        assert_eq!(package_of_source("package com.example"), None);
        // One split across lines still resolves, because the declaration ends at the
        // semicolon rather than at the newline.
        assert_eq!(
            package_of_source("package com.\n    example;\n\npublic class A {}").as_deref(),
            Some("com.example")
        );
    }

    #[test]
    fn an_export_name_cannot_escape_the_directory_it_was_given() {
        assert_eq!(export_file_name("Foo.java").as_deref(), Some("Foo.java"));
        // A display name carrying a path is reduced to its file, so the export writes
        // where the reader chose and not next to it.
        assert_eq!(
            export_file_name("io/github/Foo.java").as_deref(),
            Some("Foo.java")
        );
        assert_eq!(
            export_file_name("C:\\..\\Foo.java").as_deref(),
            Some("Foo.java")
        );
        assert_eq!(export_file_name(".."), None);
        assert_eq!(export_file_name(""), None);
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

    #[test]
    fn utc_timestamps_span_the_epoch_and_both_leap_rules() {
        assert_eq!(utc_text(0), "1970-01-01 00:00:00");
        assert_eq!(utc_text(-86_400_000), "1969-12-31 00:00:00");
        assert_eq!(utc_text(1_700_000_000_000), "2023-11-14 22:13:20");
        // 2024 is a leap year, so its 60th day is still February 29.
        assert_eq!(utc_text(1_709_164_800_000), "2024-02-29 00:00:00");
        // 2100 is divisible by 100 but not 400 → not a leap year.
        assert_eq!(utc_text(4_107_542_400_000), "2100-03-01 00:00:00");
        // Pre-epoch stamps use Euclid arithmetic, so no field goes negative.
        assert_eq!(utc_text(-2_208_988_800_000), "1900-01-01 00:00:00");
        assert_eq!(utc_compact(1_731_559_999_000), "11-14 04:53");
        assert_eq!(utc_date(1_731_559_999_000), "2024-11-14");
    }

    #[test]
    fn durations_use_the_prototype_bands_and_never_run_backwards() {
        assert_eq!(elapsed_text(0, 850), "850 ms");
        assert_eq!(elapsed_text(0, 999), "999 ms");
        assert_eq!(elapsed_text(0, 42_000), "42s");
        assert_eq!(elapsed_text(0, 192_000), "3m 12s");
        assert_eq!(elapsed_text(0, 3_840_000), "1h 04m");
        assert_eq!(elapsed_text(10, 5), "0 ms");
    }

    #[test]
    fn a_missing_size_or_hash_is_a_dash_never_a_zero() {
        assert_eq!(bytes_text(None), EMPTY_CELL);
        assert_eq!(bytes_text(Some(0)), "0 B");
        assert_eq!(bytes_text(Some(1_023)), "1023 B");
        assert_eq!(bytes_text(Some(49_357)), "48.2 KB");
        assert_eq!(bytes_text(Some(1_572_864)), "1.5 MB");
        assert_eq!(short_hash(None), EMPTY_CELL);
        let digest = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(short_hash(Some(digest)), "e3b0c442…52b855");
        // The stored form may carry an algorithm prefix; a short digest is kept
        // whole rather than shortened into nonsense.
        assert_eq!(short_hash(Some("sha256:1234")), "1234");
        assert_eq!(
            short_hash(Some("sha256:abcdef0123456789")),
            "abcdef01…456789"
        );
    }

    #[test]
    fn owner_and_category_read_off_the_raw_identifier() {
        assert_eq!(class_stem("Foo.java"), "Foo");
        assert_eq!(class_stem("org/springframework/Foo.class"), "Foo");
        assert_eq!(class_stem("reports\\Bar.txt"), "Bar");
        assert_eq!(class_stem("README"), "README");
        assert_eq!(pretty_label("class_parsing"), "Class Parsing");
        assert_eq!(pretty_label("  source__recovery "), "Source Recovery");
        assert_eq!(pretty_label(""), "");
    }

    #[test]
    fn quality_only_speaks_when_the_engine_scored() {
        assert_eq!(quality_label(None, Some("D")), None);
        assert_eq!(
            quality_label(Some(87.5), Some("B")).as_deref(),
            Some("87.5 · B")
        );
        assert_eq!(quality_label(Some(87.5), Some("")).as_deref(), Some("87.5"));
        assert_eq!(quality_label(Some(87.44), None).as_deref(), Some("87.4"));
        assert_eq!(fidelity_percent(None), None);
        assert_eq!(fidelity_percent(Some(87.5)), Some(88));
        assert_eq!(fidelity_percent(Some(-4.0)), Some(0));
        assert_eq!(fidelity_percent(Some(140.0)), Some(100));
    }

    #[test]
    fn positions_prefer_a_source_line_over_a_bytecode_offset() {
        use classveil_application::diagnostics::{DiagnosticLocation, SourceSpan};
        let span = SourceSpan {
            start_offset: 100,
            end_offset: 140,
            start_line: 7,
            start_column: 3,
            end_line: 9,
            end_column: 1,
        };
        let line_and_column = DiagnosticLocation {
            line: Some(42),
            column: Some(7),
            ..Default::default()
        };
        assert_eq!(
            location_text(Some(&line_and_column)).as_deref(),
            Some("L42:7")
        );
        let line_only = DiagnosticLocation {
            column: None,
            ..line_and_column
        };
        assert_eq!(location_text(Some(&line_only)).as_deref(), Some("L42"));
        let span_only = DiagnosticLocation {
            source_span: Some(span),
            ..Default::default()
        };
        assert_eq!(location_text(Some(&span_only)).as_deref(), Some("L7"));
        let offset_only = DiagnosticLocation {
            bytecode_offset: Some(31),
            ..Default::default()
        };
        assert_eq!(
            location_text(Some(&offset_only)).as_deref(),
            Some("@0x1f"),
            "a bytecode-only finding is honest about being bytecode-only"
        );
        assert_eq!(location_text(None), None);
        assert_eq!(location_text(Some(&DiagnosticLocation::default())), None);
    }

    #[test]
    fn dashboard_buckets_never_merge_into_each_other() {
        let rows = vec![
            task(TaskStatus::Running, Some(12), Some(40)),
            task(TaskStatus::Created, Some(8), None),
            task(TaskStatus::Cancelling, None, None),
            task(TaskStatus::CompletedWithWarnings, Some(60), Some(60)),
            task(TaskStatus::Partial, Some(10), Some(12)),
        ];
        let totals = summarize_tasks(&rows);
        assert_eq!(totals.total, 5);
        assert_eq!(totals.in_flight, 2);
        assert_eq!(totals.cancelling, 1);
        assert_eq!(totals.with_warnings, 1);
        assert_eq!(totals.partial, 1);
        assert_eq!(
            totals.completed, 0,
            "a warning completion is not a clean one"
        );
        assert_eq!(totals.failed, 0, "a partial is not a failure");
        assert_eq!(totals.units_done, 90);
        assert_eq!(totals.units_total, 112);
        assert!(
            !totals.units_known,
            "units reported without a denominator make the total unknown (§7.4)"
        );
    }

    #[test]
    fn an_empty_task_list_has_no_missing_denominator() {
        let totals = summarize_tasks(&[]);
        assert_eq!(totals.total, 0);
        assert_eq!(totals.in_flight, 0);
        assert_eq!(totals.units_done, 0);
        assert!(totals.units_known);
    }

    #[test]
    fn only_pre_terminal_tasks_offer_cancellation() {
        assert!(task(TaskStatus::Created, None, None).cancellable());
        assert!(task(TaskStatus::Running, None, None).cancellable());
        assert!(
            !task(TaskStatus::Cancelling, None, None).cancellable(),
            "cancellation already in flight is not a second action"
        );
        assert!(!task(TaskStatus::Completed, None, None).cancellable());
        assert!(!task(TaskStatus::Failed, None, None).cancellable());
        assert_eq!(
            task(TaskStatus::CompletedWithWarnings, None, None).status_text(),
            "CompletedWithWarnings"
        );
    }

    #[test]
    fn artifact_bytes_are_a_floor_when_a_size_is_missing() {
        let published = ArtifactItem {
            id: "a-1".into(),
            artifact_type: "JavaSource".into(),
            role: "PrimaryOutput".into(),
            display_name: "Foo.java".into(),
            status: "Available".into(),
            size_bytes: Some(49_357),
            readable: true,
            format: "Java".into(),
            content_hash: None,
            hash_text: EMPTY_CELL.into(),
            size_text: "48.2 KB".into(),
            owner: "Foo".into(),
            created_at: String::new(),
            published_at: None,
        };
        let pending = ArtifactItem {
            size_bytes: None,
            readable: false,
            ..published.clone()
        };
        let totals = summarize_artifacts(&[published.clone(), pending]);
        assert_eq!(totals.total, 2);
        assert_eq!(totals.available, 1);
        assert_eq!(totals.unavailable, 1);
        assert_eq!(totals.bytes, 49_357);
        assert!(
            !totals.complete,
            "an unpublished size keeps the sum a floor"
        );
        assert!(summarize_artifacts(&[published]).complete);
        let empty = summarize_artifacts(&[]);
        assert_eq!(empty.total, 0);
        assert_eq!(empty.bytes, 0);
        assert!(empty.complete, "no rows means nothing is missing");
    }

    #[test]
    fn the_relation_column_only_names_what_the_finding_knows() {
        let full = DiagnosticItem {
            class_id: Some("com.example.Foo".into()),
            method_id: Some("run()V".into()),
            ..Default::default()
        };
        assert_eq!(full.relation(), "com.example.Foo#run()V");
        let class_only = DiagnosticItem {
            method_id: None,
            ..full.clone()
        };
        assert_eq!(class_only.relation(), "com.example.Foo");
        let method_only = DiagnosticItem {
            class_id: None,
            ..full
        };
        assert_eq!(method_only.relation(), "#run()V");
        assert_eq!(DiagnosticItem::default().relation(), "");
    }

    /// One task row with only the fields the aggregators read.
    fn task(status: TaskStatus, done: Option<u64>, total: Option<u64>) -> TaskItem {
        TaskItem {
            id: "t-1".into(),
            status,
            input_id: "i-1".into(),
            progress: TaskProgress::default(),
            stage: None,
            completed_units: done,
            total_units: total,
            percentage: None,
            created_at: String::new(),
            started_at: None,
            completed_at: None,
            elapsed: None,
        }
    }
}
