//! Result domain model, mapping, aggregation and ports (JRX-M5-WF-106).
//!
//! This module is the *domain* half of Result Management: the structured
//! Task/Class/Method result model, the rules that map a [`PipelineResult`] onto
//! it, the aggregation that turns per-class/method outcomes into a task summary,
//! and the repository/query ports Infrastructure implements. It is pure and
//! dependency-free — it never touches SQLite, the engine internals or the UI
//! (§2.2) — so the quality, status and identity invariants are unit-testable in
//! isolation and shared by CLI and Desktop.
//!
//! Honesty invariants the subsystem must preserve:
//! - the result status is a *mapping* of the final Task/Pipeline status, never
//!   re-inferred by the Result layer (§3.5);
//! - `Unsupported` is never lost and `Partial` is never promoted to
//!   `Complete` (§6.4, §7.2);
//! - a `Failed` class or method must be reflected in the task result, never
//!   hidden by sibling successes (§7.2, §7.4);
//! - large content (source, AST, IR, source maps) is referenced by
//!   [`ArtifactReference`], never copied into the result (§2.2, §5.4).

use std::sync::Arc;

use classveil_engine::recovery::model::declarations::split_binary_name;
use serde::{Deserialize, Serialize};

use crate::common::{
    ArtifactId, ArtifactKind, DiagnosticId, InputId, Page, PageRequest, PublicationId, ResultId,
    ResultStatus, TaskId, Timestamp,
};
use crate::error::ApplicationError;
use crate::pipeline::{
    ClassPipelineResult, ClassPipelineStatus, MethodPipelineResult, PipelineResult, PipelineStatus,
    StageStatus,
};
use crate::ports::ClockPort;

/// Class result status (JRX-M5-WF-106 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClassResultStatus {
    /// Every method recovered completely.
    Complete,
    /// Complete with non-fatal warnings.
    CompleteWithWarnings,
    /// Some methods partial.
    Partial,
    /// Dominated by an unsupported construct.
    Unsupported,
    /// The class could not be processed.
    Failed,
    /// Not attempted to completion (cancellation, resource stop).
    Skipped,
}

impl ClassResultStatus {
    /// Whether the status counts as a successful recovery (§7.4: Skipped and
    /// Unsupported are never successes).
    pub fn is_success(self) -> bool {
        matches!(self, Self::Complete | Self::CompleteWithWarnings)
    }
}

/// Method result status (JRX-M5-WF-106 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MethodResultStatus {
    /// Recovered completely.
    Complete,
    /// Complete with non-fatal warnings.
    CompleteWithWarnings,
    /// Only partially recovered.
    Partial,
    /// Language construct unsupported.
    Unsupported,
    /// Recovery failed.
    Failed,
    /// Not attempted to completion.
    Skipped,
}

impl MethodResultStatus {
    /// Whether the status counts as a successful recovery (§7.4).
    pub fn is_success(self) -> bool {
        matches!(self, Self::Complete | Self::CompleteWithWarnings)
    }
}

/// Result ownership granularity for association tables (§9.4–§9.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResultOwnerType {
    /// The task-level result.
    Task,
    /// A class-level result.
    Class,
    /// A method-level result.
    Method,
}

/// Artifact role within a result (§4.1, §13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtifactRole {
    /// Generated Java source.
    GeneratedSource,
    /// Bytecode-to-source map (provenance anchor, §13.2).
    SourceMap,
    /// Quality report.
    QualityReport,
    /// Class metadata.
    ClassMetadata,
    /// Aggregated diagnostics.
    Diagnostics,
    /// Task manifest.
    TaskManifest,
}

/// Maps a classification onto a result role; unknown kinds default to
/// [`ArtifactRole::ClassMetadata`] so an association is never dropped.
pub fn role_for_kind(kind: ArtifactKind) -> ArtifactRole {
    match kind {
        ArtifactKind::JavaSource => ArtifactRole::GeneratedSource,
        ArtifactKind::SourceMap => ArtifactRole::SourceMap,
        ArtifactKind::QualityReport => ArtifactRole::QualityReport,
        ArtifactKind::DiagnosticReport => ArtifactRole::Diagnostics,
        ArtifactKind::TaskManifest => ArtifactRole::TaskManifest,
        ArtifactKind::ClassMetadata => ArtifactRole::ClassMetadata,
    }
}

/// A stable method identity (§5.3): name plus the original JVM descriptor so
/// overloads keep distinct identities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodIdentity {
    /// Method name.
    pub method_name: String,
    /// JVM method descriptor (kept verbatim, §5.3).
    pub descriptor: String,
}

/// A reference to an Artifact owned by a result, never its content (§5.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactReference {
    /// Artifact identifier.
    pub artifact_id: ArtifactId,
    /// Classification.
    pub kind: ArtifactKind,
    /// Role in the result.
    pub role: ArtifactRole,
}

/// Diagnostic counts associated with a result (§12.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsSummary {
    /// Total diagnostics.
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

/// Quality summary carried by reference, never recomputed (§2.2, RES-013).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QualitySummary {
    /// Composite score, absent when not assessable (never a fabricated 0).
    pub score: Option<f32>,
    /// Optional letter grade.
    pub grade: Option<String>,
}

/// Per-method counts rolled up onto a class (§4.1 `method_summary`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodSummary {
    /// Total methods.
    pub total: u64,
    /// Successfully recovered.
    pub completed: u64,
    /// Partially recovered.
    pub partial: u64,
    /// Unsupported.
    pub unsupported: u64,
    /// Failed.
    pub failed: u64,
    /// Skipped.
    pub skipped: u64,
}

/// The task-level aggregation of class and method outcomes (§7.3). Class and
/// method counts are kept separate; a method never substitutes for a class
/// (§7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultSummary {
    /// Total classes.
    pub total_classes: u64,
    /// Classes completely or warning-completely recovered.
    pub completed_classes: u64,
    /// Partially recovered classes.
    pub partial_classes: u64,
    /// Unsupported classes.
    pub unsupported_classes: u64,
    /// Failed classes.
    pub failed_classes: u64,
    /// Skipped classes.
    pub skipped_classes: u64,
    /// Total methods.
    pub total_methods: u64,
    /// Successfully recovered methods.
    pub completed_methods: u64,
    /// Partially recovered methods.
    pub partial_methods: u64,
    /// Unsupported methods.
    pub unsupported_methods: u64,
    /// Failed methods.
    pub failed_methods: u64,
}

// --- Result entities -------------------------------------------------------

/// A single method's result (§5.1).
#[derive(Debug, Clone, PartialEq)]
pub struct MethodResult {
    /// Identifier.
    pub id: crate::common::MethodResultId,
    /// Owning class result.
    pub class_result_id: crate::common::ClassResultId,
    /// Engine-assigned stable method id.
    pub method_id: String,
    /// Structured identity (name + descriptor).
    pub identity: MethodIdentity,
    /// Status.
    pub status: MethodResultStatus,
    /// Artifact references (source, source map, quality, IR).
    pub artifact_refs: Vec<ArtifactReference>,
    /// Diagnostic association ids (§12.3: only references, not content).
    pub diagnostic_ids: Vec<DiagnosticId>,
    /// Diagnostic counts.
    pub diagnostics_summary: DiagnosticsSummary,
    /// Quality summary, if produced.
    pub quality_summary: Option<QualitySummary>,
}

/// A single class's result (§4.1).
#[derive(Debug, Clone, PartialEq)]
pub struct ClassResult {
    /// Identifier.
    pub id: crate::common::ClassResultId,
    /// Owning task result.
    pub task_result_id: ResultId,
    /// Binary class name / engine class id.
    pub class_id: String,
    /// Human-readable class name.
    pub class_name: Option<String>,
    /// Package.
    pub package_name: Option<String>,
    /// Status.
    pub status: ClassResultStatus,
    /// Rolled-up method counts.
    pub method_summary: MethodSummary,
    /// Method results.
    pub method_results: Vec<MethodResult>,
    /// Artifact references.
    pub artifact_refs: Vec<ArtifactReference>,
    /// Diagnostic association ids.
    pub diagnostic_ids: Vec<DiagnosticId>,
    /// Diagnostic counts.
    pub diagnostics_summary: DiagnosticsSummary,
    /// Quality summary, if produced.
    pub quality_summary: Option<QualitySummary>,
    /// Creation time.
    pub created_at: Timestamp,
}

/// A lightweight class view carried inside a [`TaskResult`] so the aggregate
/// does not load every method detail unconditionally (§3.4).
#[derive(Debug, Clone, PartialEq)]
pub struct ClassResultSummary {
    /// Identifier.
    pub id: crate::common::ClassResultId,
    /// Binary class name.
    pub class_id: String,
    /// Human-readable class name.
    pub class_name: Option<String>,
    /// Package.
    pub package_name: Option<String>,
    /// Status.
    pub status: ClassResultStatus,
    /// Rolled-up method counts.
    pub method_summary: MethodSummary,
    /// Artifact references.
    pub artifact_refs: Vec<ArtifactReference>,
    /// Diagnostic counts.
    pub diagnostics_summary: DiagnosticsSummary,
}

impl ClassResultSummary {
    /// Projects the summary from a full class result.
    pub fn from_class(class: &ClassResult) -> Self {
        Self {
            id: class.id.clone(),
            class_id: class.class_id.clone(),
            class_name: class.class_name.clone(),
            package_name: class.package_name.clone(),
            status: class.status,
            method_summary: class.method_summary,
            artifact_refs: class.artifact_refs.clone(),
            diagnostics_summary: class.diagnostics_summary,
        }
    }
}

/// The task-level result aggregate root (§3.4).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskResult {
    /// Identifier.
    pub id: ResultId,
    /// Producing task.
    pub task_id: TaskId,
    /// Input snapshot consumed.
    pub input_snapshot_id: InputId,
    /// Publication status.
    pub status: ResultStatus,
    /// Class + method aggregation.
    pub summary: ResultSummary,
    /// Per-class summaries.
    pub class_results: Vec<ClassResultSummary>,
    /// Aggregate diagnostic counts.
    pub diagnostics_summary: DiagnosticsSummary,
    /// Pipeline version preserved (§6.4).
    pub pipeline_version: String,
    /// Engine version preserved (§6.4).
    pub engine_version: String,
    /// Creation time.
    pub created_at: Timestamp,
    /// Completion time, once terminal.
    pub completed_at: Option<Timestamp>,
    /// Optimistic-lock version (§9.1).
    pub version: u64,
}

/// The persistable aggregate: the task result plus its fully-loaded class
/// results (which in turn carry their method results). This is what a
/// [`ResultRepository::save`] writes in one transaction (§16.2).
#[derive(Debug, Clone, PartialEq)]
pub struct TaskResultSnapshot {
    /// The task-level result.
    pub result: TaskResult,
    /// Fully-loaded class results with method detail.
    pub class_results: Vec<ClassResult>,
}

impl TaskResultSnapshot {
    /// Projects the class summaries onto the task result so both views agree.
    pub fn project(&mut self) {
        self.result.class_results = self
            .class_results
            .iter()
            .map(ClassResultSummary::from_class)
            .collect();
        self.result.summary = aggregate_summary(&self.class_results);
    }
}

// --- Aggregation (§7) ------------------------------------------------------

/// Aggregates class and method outcomes into a [`ResultSummary`] (§7.2). Class
/// and method statistics are computed independently (§7.4).
pub fn aggregate_summary(classes: &[ClassResult]) -> ResultSummary {
    let mut summary = ResultSummary::default();
    for class in classes {
        summary.total_classes += 1;
        match class.status {
            ClassResultStatus::Complete | ClassResultStatus::CompleteWithWarnings => {
                summary.completed_classes += 1
            }
            ClassResultStatus::Partial => summary.partial_classes += 1,
            ClassResultStatus::Unsupported => summary.unsupported_classes += 1,
            ClassResultStatus::Failed => summary.failed_classes += 1,
            ClassResultStatus::Skipped => summary.skipped_classes += 1,
        }
        for method in &class.method_results {
            summary.total_methods += 1;
            match method.status {
                MethodResultStatus::Complete | MethodResultStatus::CompleteWithWarnings => {
                    summary.completed_methods += 1
                }
                MethodResultStatus::Partial => summary.partial_methods += 1,
                MethodResultStatus::Unsupported => summary.unsupported_methods += 1,
                MethodResultStatus::Failed => summary.failed_methods += 1,
                MethodResultStatus::Skipped => {}
            }
        }
    }
    summary
}

/// Rolls class statuses into the aggregate class summary of a class (§4.1).
pub fn method_summary_of(methods: &[MethodResult]) -> MethodSummary {
    let mut summary = MethodSummary::default();
    for method in methods {
        summary.total += 1;
        match method.status {
            MethodResultStatus::Complete | MethodResultStatus::CompleteWithWarnings => {
                summary.completed += 1
            }
            MethodResultStatus::Partial => summary.partial += 1,
            MethodResultStatus::Unsupported => summary.unsupported += 1,
            MethodResultStatus::Failed => summary.failed += 1,
            MethodResultStatus::Skipped => summary.skipped += 1,
        }
    }
    summary
}

/// Computes the task result status from the final pipeline status *and* the
/// aggregated class outcomes (§7.2). The mapping is honest: it never promotes a
/// `Partial`/`Failed` outcome to `Complete` and never hides a failure. A
/// pipeline-reported terminal status dominates, but a `Complete` claim is
/// downgraded to `Partial` whenever any class failed (failures are never
/// hidden).
pub fn roll_up_result_status(
    pipeline: PipelineStatus,
    task_status: crate::common::TaskStatus,
    classes: &[ClassResult],
) -> ResultStatus {
    let base = match pipeline {
        PipelineStatus::Cancelled => ResultStatus::Cancelled,
        PipelineStatus::ResourceLimited => ResultStatus::ResourceLimited,
        PipelineStatus::Failed => ResultStatus::Failed,
        _ => ResultStatus::from_task_status(task_status),
    };
    let any_failed = classes
        .iter()
        .any(|c| c.status == ClassResultStatus::Failed);
    match base {
        // A completed result that still contains a failed class is Partial.
        ResultStatus::Complete | ResultStatus::CompleteWithWarnings if any_failed => {
            ResultStatus::Partial
        }
        other => other,
    }
}

// --- Mapping (§6) ----------------------------------------------------------

/// Mapping failures (§6.5).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ResultMappingError {
    /// A pipeline unit carried no recoverable identity.
    #[error("pipeline result for task {task_id} could not be mapped: {reason}")]
    Invalid {
        /// Task whose result failed to map.
        task_id: String,
        /// Human-readable reason.
        reason: String,
    },
}

impl ResultMappingError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        "CV-APP-RSLT-001"
    }
}

/// Maps a [`PipelineResult`] onto a [`TaskResultSnapshot`] (§6.2).
pub trait ResultMapper: Send + Sync {
    /// Produces the persistable snapshot; never fabricates a complete result.
    fn map(
        &self,
        pipeline_result: &PipelineResult,
    ) -> Result<TaskResultSnapshot, ResultMappingError>;
}

/// Rolls a class pipeline status onto the class result status (§4.2).
pub fn class_status_from_pipeline(status: ClassPipelineStatus) -> ClassResultStatus {
    match status {
        ClassPipelineStatus::Completed => ClassResultStatus::Complete,
        ClassPipelineStatus::CompletedWithWarnings => ClassResultStatus::CompleteWithWarnings,
        ClassPipelineStatus::Partial => ClassResultStatus::Partial,
        ClassPipelineStatus::Unsupported => ClassResultStatus::Unsupported,
        ClassPipelineStatus::Failed => ClassResultStatus::Failed,
        // Cancellation and resource stops are "not attempted to completion";
        // the task status already records the cancellation cause (§3.5).
        ClassPipelineStatus::Cancelled => ClassResultStatus::Skipped,
        ClassPipelineStatus::ResourceLimited => ClassResultStatus::Failed,
    }
}

/// Rolls a stage status onto the method result status (§5.2).
pub fn method_status_from_stage(status: StageStatus) -> MethodResultStatus {
    match status {
        StageStatus::Completed => MethodResultStatus::Complete,
        StageStatus::CompletedWithWarnings => MethodResultStatus::CompleteWithWarnings,
        StageStatus::Partial => MethodResultStatus::Partial,
        StageStatus::Unsupported => MethodResultStatus::Unsupported,
        StageStatus::Failed => MethodResultStatus::Failed,
        StageStatus::Cancelled | StageStatus::Skipped => MethodResultStatus::Skipped,
        StageStatus::ResourceLimited => MethodResultStatus::Failed,
        StageStatus::Pending | StageStatus::Ready | StageStatus::Running => {
            MethodResultStatus::Skipped
        }
    }
}

/// Splits an engine method id (`Class.name:descriptor`) into a name and the
/// original JVM descriptor (§5.3). Falls back to the raw id when it is not in
/// the descriptor form so no identity is lost.
fn split_method_id(method_id: &str) -> MethodIdentity {
    match method_id.split_once(':') {
        Some((name, descriptor)) => MethodIdentity {
            method_name: name.rsplit('.').next().unwrap_or(name).to_string(),
            descriptor: descriptor.to_string(),
        },
        None => MethodIdentity {
            method_name: method_id.to_string(),
            descriptor: String::new(),
        },
    }
}

/// The default mapper over a [`PipelineResult`] (§6).
#[derive(Debug, Default, Clone, Copy)]
pub struct DefaultResultMapper {
    /// Pipeline version stamped onto results (frozen default if empty).
    pub pipeline_version: &'static str,
    /// Engine version preserved on results (§6.4).
    pub engine_version: &'static str,
}

impl DefaultResultMapper {
    /// Builds a mapper with the shared frozen version labels.
    pub fn new() -> Self {
        Self {
            pipeline_version: crate::pipeline::DECOMPILE_PIPELINE_VERSION,
            engine_version: classveil_engine_version(),
        }
    }

    fn method_of(
        &self,
        class_result_id: &crate::common::ClassResultId,
        method: &MethodPipelineResult,
    ) -> MethodResult {
        MethodResult {
            // Scoped by the class result, because a method id is content-derived:
            // two tasks that decompile the same jar declare the same method, and
            // one primary key between them makes the second publication abort its
            // whole transaction and lose every row of its result (§16.2).
            id: crate::common::MethodResultId::from(
                format!("{class_result_id}#{}", method.method_id).as_str(),
            ),
            class_result_id: class_result_id.clone(),
            method_id: method.method_id.clone(),
            identity: split_method_id(&method.method_id),
            status: method_status_from_stage(method.status),
            artifact_refs: Vec::new(),
            diagnostic_ids: Vec::new(),
            diagnostics_summary: DiagnosticsSummary::default(),
            quality_summary: None,
        }
    }

    fn class_of(&self, task_result_id: &ResultId, class: &ClassPipelineResult) -> ClassResult {
        // Same rule one level up: the class id states *which class*, not *which
        // run reported it*, so the task result has to carry the difference.
        let id = crate::common::ClassResultId::from(
            format!("{task_result_id}#{}", class.class_id).as_str(),
        );
        let method_results: Vec<MethodResult> = class
            .method_results
            .iter()
            .map(|m| self.method_of(&id, m))
            .collect();
        let artifact_refs = class
            .artifacts
            .iter()
            .map(|key| ArtifactReference {
                artifact_id: ArtifactId::from(key.as_str()),
                kind: ArtifactKind::JavaSource,
                role: ArtifactRole::GeneratedSource,
            })
            .collect();
        ClassResult {
            id,
            task_result_id: task_result_id.clone(),
            class_id: class.class_id.clone(),
            class_name: Some(class.class_id.clone()),
            // The pipeline reports the package, and a class's binary name states it
            // either way — the fallback keeps a caller that left the field unset from
            // persisting a class result no consumer can group (§5.6).
            package_name: class
                .package_name
                .clone()
                .or_else(|| split_binary_name(&class.class_id).0),
            status: class_status_from_pipeline(class.status),
            method_summary: method_summary_of(&method_results),
            method_results,
            artifact_refs,
            diagnostic_ids: Vec::new(),
            diagnostics_summary: DiagnosticsSummary {
                total: class.diagnostic_count as u64,
                ..Default::default()
            },
            quality_summary: None,
            created_at: Timestamp::now(),
        }
    }
}

impl ResultMapper for DefaultResultMapper {
    fn map(
        &self,
        pipeline_result: &PipelineResult,
    ) -> Result<TaskResultSnapshot, ResultMappingError> {
        // §6.5: an empty class set with a non-failure status is not a real
        // result — refuse rather than fabricate a complete one.
        if pipeline_result.class_results.is_empty()
            && pipeline_result.status != PipelineStatus::Failed
            && pipeline_result.status != PipelineStatus::Cancelled
        {
            return Err(ResultMappingError::Invalid {
                task_id: pipeline_result.task_id.to_string(),
                reason: "pipeline produced no class results".into(),
            });
        }

        let id = ResultId::from(pipeline_result.task_id.as_str());
        let class_results: Vec<ClassResult> = pipeline_result
            .class_results
            .iter()
            .map(|c| self.class_of(&id, c))
            .collect();

        let task_status = task_status_from_pipeline_status(pipeline_result.status);
        let status = roll_up_result_status(pipeline_result.status, task_status, &class_results);
        let diagnostics_summary =
            class_results
                .iter()
                .fold(DiagnosticsSummary::default(), |mut acc, c| {
                    acc.total += c.diagnostics_summary.total;
                    acc.errors += c.diagnostics_summary.errors;
                    acc.warnings += c.diagnostics_summary.warnings;
                    acc.infos += c.diagnostics_summary.infos;
                    acc.unsupported += c.diagnostics_summary.unsupported;
                    acc
                });

        let mut snapshot = TaskResultSnapshot {
            result: TaskResult {
                id,
                task_id: pipeline_result.task_id.clone(),
                input_snapshot_id: pipeline_result.input_id.clone(),
                status,
                summary: ResultSummary::default(),
                class_results: Vec::new(),
                diagnostics_summary,
                pipeline_version: self.pipeline_version.to_string(),
                engine_version: self.engine_version.to_string(),
                created_at: Timestamp::now(),
                completed_at: Some(Timestamp::now()),
                version: 0,
            },
            class_results,
        };
        snapshot.project();
        Ok(snapshot)
    }
}

/// Maps a pipeline status onto the terminal task status used for the result
/// roll-up (mirrors the adapter so this module stays engine-independent).
fn task_status_from_pipeline_status(status: PipelineStatus) -> crate::common::TaskStatus {
    match status {
        PipelineStatus::Completed => crate::common::TaskStatus::Completed,
        PipelineStatus::CompletedWithWarnings => crate::common::TaskStatus::CompletedWithWarnings,
        PipelineStatus::Partial => crate::common::TaskStatus::Partial,
        PipelineStatus::Failed => crate::common::TaskStatus::Failed,
        PipelineStatus::Cancelled => crate::common::TaskStatus::Cancelled,
        PipelineStatus::ResourceLimited => crate::common::TaskStatus::ResourceLimited,
        PipelineStatus::Pending | PipelineStatus::Running => crate::common::TaskStatus::Running,
    }
}

/// The engine version label preserved onto results (§6.4). Kept here so the
/// Result domain never depends on the engine crate.
fn classveil_engine_version() -> &'static str {
    // The frozen pipeline version doubles as the result engine label until
    // WF-107 surfaces the engine build stamp through an artifact.
    crate::pipeline::DECOMPILE_PIPELINE_VERSION
}

// --- Queries (§10) ---------------------------------------------------------

/// Task result search criteria (§10.2).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResultQuery {
    /// Filter by task.
    pub task_id: Option<TaskId>,
    /// Filter by status.
    pub status: Option<ResultStatus>,
    /// Created at or after.
    pub created_after: Option<Timestamp>,
    /// Created at or before.
    pub created_before: Option<Timestamp>,
    /// Pagination.
    pub page: PageRequest,
}

/// Class result search criteria (§10.3).
#[derive(Debug, Clone, PartialEq)]
pub struct ClassResultQuery {
    /// Parent task result (required so a scan is bounded).
    pub task_result_id: ResultId,
    /// Exact class name filter.
    pub class_name: Option<String>,
    /// Exact package filter.
    pub package_name: Option<String>,
    /// Status filter.
    pub status: Option<ClassResultStatus>,
    /// Pagination.
    pub page: PageRequest,
}

/// Method result search criteria (§10.4).
#[derive(Debug, Clone, PartialEq)]
pub struct MethodResultQuery {
    /// Parent class result (required so a scan is bounded).
    pub class_result_id: crate::common::ClassResultId,
    /// Method name filter.
    pub method_name: Option<String>,
    /// Descriptor filter.
    pub descriptor: Option<String>,
    /// Status filter.
    pub status: Option<MethodResultStatus>,
    /// Pagination.
    pub page: PageRequest,
}

// --- Ports (§8, §15) -------------------------------------------------------

/// Structured result persistence (§8.1). Adapters store metadata and
/// associations only, never large artifact content (§8.3).
pub trait ResultRepository: Send + Sync {
    /// Persists one snapshot atomically (task + classes + methods + refs).
    fn save(&self, snapshot: &TaskResultSnapshot) -> Result<(), ApplicationError>;
    /// Finds a task result by its producing task id.
    fn find_task_result(&self, task_id: &TaskId) -> Result<Option<TaskResult>, ApplicationError>;
    /// Finds a fully-loaded class result.
    fn find_class_result(
        &self,
        id: &crate::common::ClassResultId,
    ) -> Result<Option<ClassResult>, ApplicationError>;
    /// Finds a method result.
    fn find_method_result(
        &self,
        id: &crate::common::MethodResultId,
    ) -> Result<Option<MethodResult>, ApplicationError>;
}

/// Paged, filtered result queries (§8.2).
pub trait ResultQueryRepository: Send + Sync {
    /// Searches task results.
    fn search(&self, query: ResultQuery) -> Result<Page<TaskResult>, ApplicationError>;
    /// Lists class summaries within one task result.
    fn list_classes(
        &self,
        query: ClassResultQuery,
    ) -> Result<Page<ClassResultSummary>, ApplicationError>;
    /// Lists method results within one class result.
    fn list_methods(
        &self,
        query: MethodResultQuery,
    ) -> Result<Page<MethodResult>, ApplicationError>;
}

/// Request to persist a pipeline result (§15.3). The `publication_id` makes a
/// retry idempotent so a re-publish never duplicates or overwrites history.
#[derive(Debug, Clone, PartialEq)]
pub struct PersistPipelineResultRequest {
    /// Producing task.
    pub task_id: TaskId,
    /// Structured pipeline result to map and store.
    pub pipeline_result: PipelineResult,
    /// Publication identity for idempotent retries (§15.3).
    pub publication_id: PublicationId,
}

/// The Result application service (§15.2).
pub trait ResultApplicationService: Send + Sync {
    /// Maps and persists one pipeline result; returns the result id.
    fn persist_pipeline_result(
        &self,
        request: PersistPipelineResultRequest,
    ) -> Result<ResultId, ApplicationError>;
    /// Reads a task result by task id.
    fn get_task_result(&self, task_id: &TaskId) -> Result<Option<TaskResult>, ApplicationError>;
    /// Reads a class result.
    fn get_class_result(
        &self,
        id: &crate::common::ClassResultId,
    ) -> Result<Option<ClassResult>, ApplicationError>;
    /// Reads a method result.
    fn get_method_result(
        &self,
        id: &crate::common::MethodResultId,
    ) -> Result<Option<MethodResult>, ApplicationError>;
    /// Searches task results.
    fn search(&self, query: ResultQuery) -> Result<Page<TaskResult>, ApplicationError>;
}

/// Concrete result service wiring the mapper to the repositories (§15).
pub struct ResultApplicationServiceImpl {
    mapper: Arc<dyn ResultMapper>,
    results: Arc<dyn ResultRepository>,
    queries: Arc<dyn ResultQueryRepository>,
    clock: Arc<dyn ClockPort>,
}

impl ResultApplicationServiceImpl {
    /// Assembles the service from its ports.
    pub fn new(
        mapper: Arc<dyn ResultMapper>,
        results: Arc<dyn ResultRepository>,
        queries: Arc<dyn ResultQueryRepository>,
        clock: Arc<dyn ClockPort>,
    ) -> Self {
        Self {
            mapper,
            results,
            queries,
            clock,
        }
    }
}

impl ResultApplicationService for ResultApplicationServiceImpl {
    fn persist_pipeline_result(
        &self,
        request: PersistPipelineResultRequest,
    ) -> Result<ResultId, ApplicationError> {
        let mut snapshot = self.mapper.map(&request.pipeline_result).map_err(|error| {
            // §6.5: a mapping failure is surfaced, never a fabricated result.
            ApplicationError::Validation {
                reason: error.to_string(),
            }
        })?;
        // A re-publish keeps the original creation time only when the task
        // already has a result (idempotency is enforced by the repository's
        // task-id uniqueness); here we stamp the observed clock.
        snapshot.result.created_at = self.clock.now();
        snapshot.result.completed_at = Some(self.clock.now());
        let id = snapshot.result.id.clone();
        self.results.save(&snapshot)?;
        Ok(id)
    }

    fn get_task_result(&self, task_id: &TaskId) -> Result<Option<TaskResult>, ApplicationError> {
        self.results.find_task_result(task_id)
    }

    fn get_class_result(
        &self,
        id: &crate::common::ClassResultId,
    ) -> Result<Option<ClassResult>, ApplicationError> {
        self.results.find_class_result(id)
    }

    fn get_method_result(
        &self,
        id: &crate::common::MethodResultId,
    ) -> Result<Option<MethodResult>, ApplicationError> {
        self.results.find_method_result(id)
    }

    fn search(&self, query: ResultQuery) -> Result<Page<TaskResult>, ApplicationError> {
        self.queries.search(query)
    }
}

// --- DTOs (§17) ------------------------------------------------------------
//
// CLI and Desktop consume these views, never the persistence entities. They
// carry status, summaries and Artifact *references* only; large content stays
// behind the Artifact Service (§17.2).

/// Presentation view of an [`ArtifactReference`] (§17.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactReferenceDto {
    /// Artifact identifier.
    pub artifact_id: String,
    /// Classification name.
    pub kind: String,
    /// Role name.
    pub role: String,
}

/// Presentation view of a [`DiagnosticsSummary`] (§17.1).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsSummaryDto {
    /// Total diagnostics.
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

/// Presentation view of a [`QualitySummary`] (§17.1); `None` stays absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QualitySummaryDto {
    /// Composite score when assessable.
    pub score: Option<f32>,
    /// Optional grade.
    pub grade: Option<String>,
}

/// Presentation view of a [`ResultSummary`] (§17.1). [`ResultSummary`] is
/// already a plain, database-free aggregate, so the DTO is an alias.
pub type ResultSummaryDto = ResultSummary;

/// Presentation view of a [`MethodResult`] (§17.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MethodResultDto {
    /// Identifier text.
    pub id: String,
    /// Owning class result id text.
    pub class_result_id: String,
    /// Method name.
    pub method_name: String,
    /// JVM descriptor.
    pub descriptor: String,
    /// Status name.
    pub status: MethodResultStatus,
    /// Artifact references.
    pub artifacts: Vec<ArtifactReferenceDto>,
    /// Diagnostic counts.
    pub diagnostics: DiagnosticsSummaryDto,
    /// Quality, when produced.
    pub quality: Option<QualitySummaryDto>,
}

/// Presentation view of a [`ClassResult`] summary (§17.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClassResultDto {
    /// Identifier text.
    pub id: String,
    /// Binary class name.
    pub class_id: String,
    /// Human-readable class name.
    pub class_name: Option<String>,
    /// Package.
    pub package_name: Option<String>,
    /// Status name.
    pub status: ClassResultStatus,
    /// Rolled-up method counts.
    pub method_summary: MethodSummary,
    /// Artifact references.
    pub artifacts: Vec<ArtifactReferenceDto>,
    /// Diagnostic counts.
    pub diagnostics: DiagnosticsSummaryDto,
    /// Quality, when produced.
    pub quality: Option<QualitySummaryDto>,
    /// Method results, present only on a fully-loaded class view.
    pub methods: Vec<MethodResultDto>,
}

/// Presentation view of a [`TaskResult`] (§17.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskResultDto {
    /// Identifier text.
    pub id: String,
    /// Producing task id text.
    pub task_id: String,
    /// Status name.
    pub status: ResultStatus,
    /// Aggregated class/method counts.
    pub summary: ResultSummary,
    /// Diagnostic counts.
    pub diagnostics: DiagnosticsSummaryDto,
    /// Per-class summaries.
    pub class_results: Vec<ClassResultDto>,
    /// Pipeline version.
    pub pipeline_version: String,
    /// Engine version.
    pub engine_version: String,
    /// Creation time.
    pub created_at: Timestamp,
    /// Completion time, once terminal.
    pub completed_at: Option<Timestamp>,
}

fn artifact_ref_to_dto(reference: &ArtifactReference) -> ArtifactReferenceDto {
    ArtifactReferenceDto {
        artifact_id: reference.artifact_id.to_string(),
        // Fieldless enums format as their variant name; no serde_json needed
        // because the application crate carries no JSON dependency.
        kind: format!("{:?}", reference.kind),
        role: format!("{:?}", reference.role),
    }
}

fn diagnostics_to_dto(summary: &DiagnosticsSummary) -> DiagnosticsSummaryDto {
    DiagnosticsSummaryDto {
        total: summary.total,
        errors: summary.errors,
        warnings: summary.warnings,
        infos: summary.infos,
        unsupported: summary.unsupported,
    }
}

fn quality_to_dto(quality: &Option<QualitySummary>) -> Option<QualitySummaryDto> {
    quality.as_ref().map(|q| QualitySummaryDto {
        score: q.score,
        grade: q.grade.clone(),
    })
}

impl From<&MethodResult> for MethodResultDto {
    fn from(method: &MethodResult) -> Self {
        Self {
            id: method.id.to_string(),
            class_result_id: method.class_result_id.to_string(),
            method_name: method.identity.method_name.clone(),
            descriptor: method.identity.descriptor.clone(),
            status: method.status,
            artifacts: method
                .artifact_refs
                .iter()
                .map(artifact_ref_to_dto)
                .collect(),
            diagnostics: diagnostics_to_dto(&method.diagnostics_summary),
            quality: quality_to_dto(&method.quality_summary),
        }
    }
}

impl From<&ClassResult> for ClassResultDto {
    fn from(class: &ClassResult) -> Self {
        Self {
            id: class.id.to_string(),
            class_id: class.class_id.clone(),
            class_name: class.class_name.clone(),
            package_name: class.package_name.clone(),
            status: class.status,
            method_summary: class.method_summary,
            artifacts: class
                .artifact_refs
                .iter()
                .map(artifact_ref_to_dto)
                .collect(),
            diagnostics: diagnostics_to_dto(&class.diagnostics_summary),
            quality: quality_to_dto(&class.quality_summary),
            methods: class
                .method_results
                .iter()
                .map(MethodResultDto::from)
                .collect(),
        }
    }
}

impl From<&ClassResultSummary> for ClassResultDto {
    fn from(summary: &ClassResultSummary) -> Self {
        Self {
            id: summary.id.to_string(),
            class_id: summary.class_id.clone(),
            class_name: summary.class_name.clone(),
            package_name: summary.package_name.clone(),
            status: summary.status,
            method_summary: summary.method_summary,
            artifacts: summary
                .artifact_refs
                .iter()
                .map(artifact_ref_to_dto)
                .collect(),
            diagnostics: diagnostics_to_dto(&summary.diagnostics_summary),
            quality: None,
            methods: Vec::new(),
        }
    }
}

impl From<&TaskResult> for TaskResultDto {
    fn from(result: &TaskResult) -> Self {
        Self {
            id: result.id.to_string(),
            task_id: result.task_id.to_string(),
            status: result.status,
            summary: result.summary,
            diagnostics: diagnostics_to_dto(&result.diagnostics_summary),
            class_results: result
                .class_results
                .iter()
                .map(ClassResultDto::from)
                .collect(),
            pipeline_version: result.pipeline_version.clone(),
            engine_version: result.engine_version.clone(),
            created_at: result.created_at,
            completed_at: result.completed_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{ClassPipelineResult, MethodPipelineResult};

    fn method(id: &str, status: StageStatus) -> MethodPipelineResult {
        MethodPipelineResult {
            method_id: id.into(),
            status,
            has_body: status == StageStatus::Completed,
        }
    }

    fn class(
        id: &str,
        status: ClassPipelineStatus,
        methods: Vec<MethodPipelineResult>,
    ) -> ClassPipelineResult {
        ClassPipelineResult {
            class_id: id.into(),
            // Left unset on purpose: `class_of` still has to report a package for the
            // id it is given, which is the half of the chain a fixture like this tests.
            package_name: None,
            status,
            method_results: methods,
            artifacts: vec![format!("tasks/t/{id}.java")],
            diagnostic_count: 2,
        }
    }

    fn pipeline_result(
        status: PipelineStatus,
        classes: Vec<ClassPipelineResult>,
    ) -> PipelineResult {
        PipelineResult {
            task_id: TaskId::from("task-1"),
            input_id: InputId::from("task-1"),
            status,
            class_results: classes,
            metrics: Default::default(),
        }
    }

    #[test]
    fn mapper_preserves_unsupported_without_promoting() {
        // RES-014: an Unsupported class stays Unsupported, never Complete.
        let mapper = DefaultResultMapper::new();
        let snapshot = mapper
            .map(&pipeline_result(
                PipelineStatus::Partial,
                vec![class(
                    "A",
                    ClassPipelineStatus::Unsupported,
                    vec![method("A.run:()V", StageStatus::Unsupported)],
                )],
            ))
            .expect("map");
        assert_eq!(
            snapshot.class_results[0].status,
            ClassResultStatus::Unsupported
        );
        assert_eq!(
            snapshot.class_results[0].method_results[0].status,
            MethodResultStatus::Unsupported
        );
        assert_ne!(snapshot.result.status, ResultStatus::Complete);
    }

    #[test]
    fn the_package_a_class_carries_is_persisted_with_the_class() {
        // The desktop's package tree groups on this column. Until the pipeline carried
        // the field the mapper wrote `None` for every class — 176 of 176 rows in a real
        // database — so nothing downstream could group a class by package at all.
        let mapper = DefaultResultMapper::new();
        let mut reported = class(
            "com.demo.Alpha",
            ClassPipelineStatus::Completed,
            vec![method("com.demo.Alpha.run:()V", StageStatus::Completed)],
        );
        reported.package_name = Some("com.demo".into());
        let snapshot = mapper
            .map(&pipeline_result(PipelineStatus::Completed, vec![reported]))
            .expect("map");
        assert_eq!(
            snapshot.class_results[0].package_name.as_deref(),
            Some("com.demo"),
            "the value the pipeline reported has to survive the mapping"
        );

        // A caller that leaves it unset still gets the package its own binary name
        // states, rather than a row no tree can place.
        let unset = class(
            "io.x.Y",
            ClassPipelineStatus::Completed,
            vec![method("io.x.Y.run:()V", StageStatus::Completed)],
        );
        let snapshot = mapper
            .map(&pipeline_result(PipelineStatus::Completed, vec![unset]))
            .expect("map");
        assert_eq!(
            snapshot.class_results[0].package_name.as_deref(),
            Some("io.x")
        );

        // A default-package class reports no package rather than an empty label.
        let root = class(
            "Foo",
            ClassPipelineStatus::Completed,
            vec![method("Foo.run:()V", StageStatus::Completed)],
        );
        let snapshot = mapper
            .map(&pipeline_result(PipelineStatus::Completed, vec![root]))
            .expect("map");
        assert_eq!(snapshot.class_results[0].package_name, None);
    }

    #[test]
    fn two_tasks_naming_the_same_class_do_not_claim_one_class_result_id() {
        // Both ids used to be content-derived, so a second run over the same jar
        // inserted a primary key a first run already owned and SQLite aborted the
        // whole publication transaction. In a real database that is how 56 of 61
        // tasks ended up with artifacts and no result rows: only the first run of
        // any input could keep a result at all.
        let mapper = DefaultResultMapper::new();
        let classes = || {
            vec![class(
                "com.demo.Alpha",
                ClassPipelineStatus::Completed,
                vec![method("com.demo.Alpha.run:()V", StageStatus::Completed)],
            )]
        };
        let first = mapper
            .map(&pipeline_result(PipelineStatus::Completed, classes()))
            .expect("first run maps");
        let mut rerun = pipeline_result(PipelineStatus::Completed, classes());
        rerun.task_id = TaskId::from("task-2");
        let second = mapper
            .map(&rerun)
            .expect("a re-run of the same input maps too");
        assert_ne!(first.result.id, second.result.id, "a result is per task");
        assert_ne!(
            first.class_results[0].id, second.class_results[0].id,
            "the same class reported by two tasks is two rows, not one key fought over"
        );
        assert_ne!(
            first.class_results[0].method_results[0].id,
            second.class_results[0].method_results[0].id,
            "and the same method one level down"
        );

        // The other half: the same task mapped twice must keep the same ids, which
        // is what lets a re-publish replace its own rows instead of duplicating
        // them (§15.3).
        let again = mapper
            .map(&pipeline_result(PipelineStatus::Completed, classes()))
            .expect("republish maps");
        assert_eq!(first.class_results[0].id, again.class_results[0].id);
        assert_eq!(
            first.class_results[0].method_results[0].id,
            again.class_results[0].method_results[0].id
        );
    }

    fn method_result(id: &str, status: MethodResultStatus) -> MethodResult {
        MethodResult {
            id: crate::common::MethodResultId::from(id),
            class_result_id: crate::common::ClassResultId::from(id),
            method_id: id.into(),
            identity: MethodIdentity {
                method_name: id.into(),
                descriptor: String::new(),
            },
            status,
            artifact_refs: vec![],
            diagnostic_ids: vec![],
            diagnostics_summary: DiagnosticsSummary::default(),
            quality_summary: None,
        }
    }

    fn class_result(
        id: &str,
        status: ClassResultStatus,
        methods: Vec<MethodResult>,
    ) -> ClassResult {
        ClassResult {
            id: crate::common::ClassResultId::from(id),
            task_result_id: ResultId::from("res"),
            class_id: id.into(),
            class_name: None,
            package_name: None,
            status,
            method_summary: method_summary_of(&methods),
            method_results: methods,
            artifact_refs: vec![],
            diagnostic_ids: vec![],
            diagnostics_summary: DiagnosticsSummary::default(),
            quality_summary: None,
            created_at: Timestamp::from_unix_millis(0),
        }
    }

    #[test]
    fn aggregation_counts_classes_and_methods_separately() {
        // RES-005: a failure is never hidden by sibling successes.
        let classes = vec![
            class_result(
                "A",
                ClassResultStatus::Complete,
                vec![method_result("a", MethodResultStatus::Complete)],
            ),
            class_result("B", ClassResultStatus::Failed, Vec::new()),
        ];
        let summary = aggregate_summary(&classes);
        assert_eq!(summary.total_classes, 2);
        assert_eq!(summary.completed_classes, 1);
        assert_eq!(summary.failed_classes, 1);
        assert_eq!(summary.total_methods, 1);
    }

    #[test]
    fn completed_status_with_a_failed_class_downgrades_to_partial() {
        // RES-005: failures must be reflected, never hidden (§7.2).
        let classes = vec![class_result("B", ClassResultStatus::Failed, Vec::new())];
        let status = roll_up_result_status(
            PipelineStatus::Completed,
            crate::common::TaskStatus::Completed,
            &classes,
        );
        assert_eq!(status, ResultStatus::Partial);
    }

    #[test]
    fn method_identity_keeps_descriptor_for_overloads() {
        // RES-003: overloads keep distinct identities via the descriptor.
        assert_eq!(
            split_method_id("com.Foo.run:(IL)V").descriptor,
            "(IL)V".to_string()
        );
        assert_eq!(split_method_id("com.Foo.run:(IL)V").method_name, "run");
    }

    #[test]
    fn mapper_refuses_to_fabricate_an_empty_complete_result() {
        let mapper = DefaultResultMapper::new();
        let error = mapper
            .map(&pipeline_result(PipelineStatus::Completed, Vec::new()))
            .expect_err("must not fabricate");
        assert!(matches!(error, ResultMappingError::Invalid { .. }));
        assert_eq!(error.code(), "CV-APP-RSLT-001");
    }

    #[test]
    fn cancelled_pipeline_is_cancelled_not_failed() {
        let mapper = DefaultResultMapper::new();
        let snapshot = mapper
            .map(&pipeline_result(
                PipelineStatus::Cancelled,
                vec![class(
                    "A",
                    ClassPipelineStatus::Cancelled,
                    vec![method("A.run", StageStatus::Cancelled)],
                )],
            ))
            .expect("cancelled maps");
        assert_eq!(snapshot.result.status, ResultStatus::Cancelled);
        assert_eq!(snapshot.class_results[0].status, ClassResultStatus::Skipped);
    }
}
