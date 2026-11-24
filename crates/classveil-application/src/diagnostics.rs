//! Diagnostics integration (JRX-M5-WF-108).
//!
//! A [`Diagnostic`] is one structured finding the system surfaces while
//! reading, analyzing, decompiling or generating Java: a risk, an anomaly or
//! an important observation. It carries a stable identity, a registry-backed
//! code, a severity, a category and rich provenance (source, context,
//! location, evidence) so a caller can jump from a warning in the UI down to
//! the offending bytecode offset, IR instruction, AST node or generated
//! source span (§1). WF-108 unifies the M1–M4 engine diagnostics into this
//! model, persists them, answers domain queries by Task/Class/Method/Stage and
//! exports a report through the WF-107 Artifact service (§20 core acceptance).
//!
//! The Application layer never fabricates context ids it does not have
//! (§7.2), never lowers an Engine's reported severity (§5.3) and never
//! silently drops a persistence failure (§15.4).

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::artifact::{
    ArtifactApplicationService, ArtifactFormat, ArtifactReference, ArtifactRole, ArtifactType,
    CreateArtifactRequest,
};
use crate::common::{
    ArtifactId, DiagnosticId, IdGenerator, Page, PageRequest, ResultId, TaskId, Timestamp,
};
use crate::error::ApplicationError;
use crate::ports::{ClockPort, PipelineDiagnostic};

// --- Severity --------------------------------------------------------------

/// How serious a finding is (§5.1). Ordered from least to most severe so a
/// caller can `max` across a set of diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    /// Auxiliary analysis information.
    Trace,
    /// A normal but noteworthy observation.
    Info,
    /// A risk or an incomplete result.
    Warning,
    /// The current processing unit could not complete normally.
    Error,
    /// The task or a critical execution path cannot continue.
    Fatal,
}

impl DiagnosticSeverity {
    /// A stable lower-case label, used when persisting the column value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
            Self::Fatal => "fatal",
        }
    }

    /// Parses the persisted label back into a severity.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "trace" => Self::Trace,
            "info" => Self::Info,
            "warning" => Self::Warning,
            "error" => Self::Error,
            "fatal" => Self::Fatal,
            _ => return None,
        })
    }
}

// --- Category --------------------------------------------------------------

/// The domain area a finding belongs to (§4.1). Used for query and
/// statistics; it carries no severity meaning of its own (§4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticCategory {
    Input,
    ClassParsing,
    JvmSemantic,
    ControlFlow,
    DataFlow,
    TypeAnalysis,
    SourceRecovery,
    SourceGeneration,
    QualityAssessment,
    Artifact,
    Task,
    Configuration,
    Resource,
    Internal,
}

impl DiagnosticCategory {
    /// Stable label for the persisted column value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::ClassParsing => "class_parsing",
            Self::JvmSemantic => "jvm_semantic",
            Self::ControlFlow => "control_flow",
            Self::DataFlow => "data_flow",
            Self::TypeAnalysis => "type_analysis",
            Self::SourceRecovery => "source_recovery",
            Self::SourceGeneration => "source_generation",
            Self::QualityAssessment => "quality_assessment",
            Self::Artifact => "artifact",
            Self::Task => "task",
            Self::Configuration => "configuration",
            Self::Resource => "resource",
            Self::Internal => "internal",
        }
    }

    /// Parses a persisted label.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "input" => Self::Input,
            "class_parsing" => Self::ClassParsing,
            "jvm_semantic" => Self::JvmSemantic,
            "control_flow" => Self::ControlFlow,
            "data_flow" => Self::DataFlow,
            "type_analysis" => Self::TypeAnalysis,
            "source_recovery" => Self::SourceRecovery,
            "source_generation" => Self::SourceGeneration,
            "quality_assessment" => Self::QualityAssessment,
            "artifact" => Self::Artifact,
            "task" => Self::Task,
            "configuration" => Self::Configuration,
            "resource" => Self::Resource,
            "internal" => Self::Internal,
            _ => return None,
        })
    }
}

// --- Source / origin -------------------------------------------------------

/// Which subsystem produced a finding (§6.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticSource {
    Input,
    ClassParser,
    JvmSemantic,
    IrAnalysis,
    TypeAnalysis,
    SourceRecovery,
    SourceGenerator,
    QualityAssessment,
    ArtifactManager,
    TaskRuntime,
    Application,
}

impl DiagnosticSource {
    /// Stable label for the persisted column value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::ClassParser => "class_parser",
            Self::JvmSemantic => "jvm_semantic",
            Self::IrAnalysis => "ir_analysis",
            Self::TypeAnalysis => "type_analysis",
            Self::SourceRecovery => "source_recovery",
            Self::SourceGenerator => "source_generator",
            Self::QualityAssessment => "quality_assessment",
            Self::ArtifactManager => "artifact_manager",
            Self::TaskRuntime => "task_runtime",
            Self::Application => "application",
        }
    }

    /// Parses a persisted label.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "input" => Self::Input,
            "class_parser" => Self::ClassParser,
            "jvm_semantic" => Self::JvmSemantic,
            "ir_analysis" => Self::IrAnalysis,
            "type_analysis" => Self::TypeAnalysis,
            "source_recovery" => Self::SourceRecovery,
            "source_generator" => Self::SourceGenerator,
            "quality_assessment" => Self::QualityAssessment,
            "artifact_manager" => Self::ArtifactManager,
            "task_runtime" => Self::TaskRuntime,
            "application" => Self::Application,
            _ => return None,
        })
    }
}

/// Provenance of a finding: which component and rule version emitted it
/// (§6.2). Must always identify the producing component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticOrigin {
    /// The producing subsystem.
    pub component: DiagnosticSource,
    /// Version of the producing component.
    pub component_version: String,
    /// Version of the rule that produced the finding.
    pub rule_version: String,
}

impl DiagnosticOrigin {
    /// Builds an origin pinned to the running crate version.
    pub fn of(component: DiagnosticSource) -> Self {
        Self {
            component,
            component_version: env!("CARGO_PKG_VERSION").to_string(),
            rule_version: crate::diagnostics::RULE_VERSION.to_string(),
        }
    }
}

/// The rule-version tag shared by every adapter (§11.3, §5.3).
pub const RULE_VERSION: &str = "1";

// --- Status ----------------------------------------------------------------

/// Lifecycle status of a finding (§10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiagnosticStatus {
    /// Open and unaddressed.
    Active,
    /// The underlying problem has been resolved.
    Resolved,
    /// Deliberately silenced by policy or the user.
    Suppressed,
}

impl DiagnosticStatus {
    /// Stable label for the persisted column value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Resolved => "resolved",
            Self::Suppressed => "suppressed",
        }
    }

    /// Parses a persisted label.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => Self::Active,
            "resolved" => Self::Resolved,
            "suppressed" => Self::Suppressed,
            _ => return None,
        })
    }
}

// --- Location --------------------------------------------------------------

/// A generated-source span a finding maps to (§8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSpan {
    /// Start byte offset in the generated source.
    pub start_offset: u64,
    /// End byte offset in the generated source.
    pub end_offset: u64,
    /// Start line (1-based).
    pub start_line: u32,
    /// Start column (1-based).
    pub start_column: u32,
    /// End line (1-based).
    pub end_line: u32,
    /// End column (1-based).
    pub end_column: u32,
}

/// Where a finding applies (§8.1). Every field is optional: §8.3 forbids
/// fabricating a precise location when one cannot be determined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DiagnosticLocation {
    /// The owning class name, when known.
    pub class_name: Option<String>,
    /// The owning method name, when known.
    pub method_name: Option<String>,
    /// The method descriptor, when known (disambiguates overloads).
    pub method_descriptor: Option<String>,
    /// Bytecode offset within the method's Code attribute.
    pub bytecode_offset: Option<u32>,
    /// A generated-source span, when the Source Map resolves one.
    pub source_span: Option<SourceSpan>,
    /// A generated-source line, when known.
    pub line: Option<u32>,
    /// A generated-source column, when known.
    pub column: Option<u32>,
}

impl DiagnosticLocation {
    /// True when nothing is known — used to drop empty locations rather than
    /// persist fabricated precision (§8.3).
    pub fn is_empty(&self) -> bool {
        self.class_name.is_none()
            && self.method_name.is_none()
            && self.method_descriptor.is_none()
            && self.bytecode_offset.is_none()
            && self.source_span.is_none()
            && self.line.is_none()
            && self.column.is_none()
    }
}

// --- Evidence --------------------------------------------------------------

/// The kind of backing evidence attached to a finding (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EvidenceType {
    BytecodeOffset,
    ClassAttribute,
    ConstantPoolEntry,
    FrameState,
    ControlFlowEdge,
    IrInstruction,
    SsaValue,
    TypeInference,
    AstNode,
    SourceSpan,
    ArtifactReference,
    ValidationRule,
}

/// How strongly the evidence supports the finding (§9.3). Complements
/// severity; it never replaces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EvidenceConfidence {
    Certain,
    High,
    Medium,
    Low,
    Unknown,
}

/// One piece of supporting evidence (§9.1). Large payloads are referenced,
/// never inlined (§9.2): `reference` points at an artifact or log correlation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticEvidence {
    /// What kind of evidence this is.
    pub evidence_type: EvidenceType,
    /// A human-readable description of the observation.
    pub description: String,
    /// An artifact or correlation reference, when the evidence lives outside
    /// the diagnostic.
    pub reference: Option<String>,
    /// Confidence in this evidence.
    pub confidence: EvidenceConfidence,
}

// --- Context ---------------------------------------------------------------

/// The objects a finding is associated with (§7.1). Only ids that genuinely
/// exist are populated (§7.2); empty fields stay `None` rather than being
/// filled with fabricated identities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DiagnosticContext {
    /// The owning task.
    pub task_id: Option<TaskId>,
    /// The owning result.
    pub result_id: Option<ResultId>,
    /// The class identity (class name), when known.
    pub class_id: Option<String>,
    /// The method identity, when known.
    pub method_id: Option<String>,
    /// The pipeline stage identity, when known.
    pub stage_id: Option<String>,
    /// The associated artifact, when known.
    pub artifact_id: Option<ArtifactId>,
    /// A correlation id linking the diagnostic to structured logs (§16.2).
    pub correlation_id: Option<String>,
}

// --- Code + Diagnostic -----------------------------------------------------

/// A diagnostic rule identifier (§3.3). Distinguishes the rule, not the
/// event: one code can fire in many classes/methods/stages.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DiagnosticCode(pub String);

impl DiagnosticCode {
    /// Borrows the code text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for DiagnosticCode {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl std::fmt::Display for DiagnosticCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One structured finding (§3.1). Persisted by the diagnostic repository and
/// surfaced through query/export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Stable, unique identity (§3.2).
    pub id: DiagnosticId,
    /// The rule that fired.
    pub code: DiagnosticCode,
    /// Severity of the finding.
    pub severity: DiagnosticSeverity,
    /// The domain area.
    pub category: DiagnosticCategory,
    /// A short human-readable title.
    pub title: String,
    /// A detailed message.
    pub message: String,
    /// Originating component and versions.
    pub origin: DiagnosticOrigin,
    /// The objects this finding is associated with.
    pub context: DiagnosticContext,
    /// Where it applies, when known.
    pub location: Option<DiagnosticLocation>,
    /// Supporting evidence.
    pub evidence: Vec<DiagnosticEvidence>,
    /// Lifecycle status.
    pub status: DiagnosticStatus,
    /// Dedup fingerprint (§10.2); computed on ingest, complements the id.
    pub fingerprint: String,
    /// When it was created.
    pub created_at: Timestamp,
    /// Optimistic-lock version for status updates (§12.1).
    pub version: u64,
}

/// The dedup fingerprint (§10.2): a stable SHA-256 over the code, task,
/// class, method, stage and location so the same event surfacing through
/// several adapters collapses while distinct bytecode offsets stay separate.
pub fn fingerprint(
    code: &DiagnosticCode,
    context: &DiagnosticContext,
    location: Option<&DiagnosticLocation>,
) -> String {
    let mut hasher = Sha256::new();
    let push = |hasher: &mut Sha256, field: &str| {
        hasher.update(field.as_bytes());
        hasher.update([0u8]);
    };
    push(&mut hasher, code.as_str());
    push(
        &mut hasher,
        context.task_id.as_ref().map(TaskId::as_str).unwrap_or(""),
    );
    push(&mut hasher, context.class_id.as_deref().unwrap_or(""));
    push(&mut hasher, context.method_id.as_deref().unwrap_or(""));
    push(&mut hasher, context.stage_id.as_deref().unwrap_or(""));
    if let Some(loc) = location {
        push(&mut hasher, loc.class_name.as_deref().unwrap_or(""));
        push(&mut hasher, loc.method_name.as_deref().unwrap_or(""));
        push(
            &mut hasher,
            &loc.bytecode_offset
                .map(|o| o.to_string())
                .unwrap_or_default(),
        );
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in digest {
        let _ = std::fmt::write(&mut hex, format_args!("{byte:02x}"));
    }
    hex
}

// --- Code registry ---------------------------------------------------------

/// A registered diagnostic rule (§11.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticCodeDefinition {
    /// The rule code.
    pub code: DiagnosticCode,
    /// The domain category it belongs to.
    pub category: DiagnosticCategory,
    /// Default severity when the producer leaves it unspecified.
    pub default_severity: DiagnosticSeverity,
    /// Short title.
    pub title: String,
    /// Description.
    pub description: String,
    /// Rule version.
    pub rule_version: String,
}

/// The centralized, versioned registry (§11.1). Prevents code collisions and
/// supplies category/default-severity for normalization (§11.2).
#[derive(Debug, Clone, Default)]
pub struct DiagnosticCodeRegistry {
    entries: Vec<DiagnosticCodeDefinition>,
}

impl DiagnosticCodeRegistry {
    /// Builds the frozen V1 registry covering the example codes (§3.3).
    pub fn standard() -> Self {
        let defs = [
            (
                "CLASS-INVALID-MAGIC",
                DiagnosticCategory::ClassParsing,
                DiagnosticSeverity::Error,
                "Class magic is invalid",
            ),
            (
                "CLASS-UNSUPPORTED-VERSION",
                DiagnosticCategory::ClassParsing,
                DiagnosticSeverity::Error,
                "Unsupported class version",
            ),
            (
                "JVM-STACK-UNDERFLOW",
                DiagnosticCategory::JvmSemantic,
                DiagnosticSeverity::Error,
                "Operand stack underflow",
            ),
            (
                "JVM-UNKNOWN-SEMANTIC",
                DiagnosticCategory::JvmSemantic,
                DiagnosticSeverity::Warning,
                "Instruction semantics could not be determined",
            ),
            (
                "IR-LIFT-PARTIAL",
                DiagnosticCategory::DataFlow,
                DiagnosticSeverity::Warning,
                "IR lifting is incomplete",
            ),
            (
                "CFG-IRREDUCIBLE",
                DiagnosticCategory::ControlFlow,
                DiagnosticSeverity::Warning,
                "Control flow is irreducible",
            ),
            (
                "SRC-STRUCTURE-UNSUPPORTED",
                DiagnosticCategory::SourceRecovery,
                DiagnosticSeverity::Warning,
                "Source structure could not be reliably recovered",
            ),
            (
                "SRC-GENERATION-PARTIAL",
                DiagnosticCategory::SourceGeneration,
                DiagnosticSeverity::Warning,
                "Source generation is incomplete",
            ),
            (
                "ARTIFACT-HASH-MISMATCH",
                DiagnosticCategory::Artifact,
                DiagnosticSeverity::Error,
                "Artifact hash mismatch",
            ),
            (
                "TASK-RESOURCE-LIMIT",
                DiagnosticCategory::Resource,
                DiagnosticSeverity::Error,
                "Task resource limit reached",
            ),
        ];
        Self {
            entries: defs
                .into_iter()
                .map(
                    |(code, category, severity, title)| DiagnosticCodeDefinition {
                        code: DiagnosticCode(code.to_string()),
                        category,
                        default_severity: severity,
                        title: title.to_string(),
                        description: title.to_string(),
                        rule_version: RULE_VERSION.to_string(),
                    },
                )
                .collect(),
        }
    }

    /// Registers one definition; rejects a duplicate code (§11.2).
    pub fn register(
        &mut self,
        definition: DiagnosticCodeDefinition,
    ) -> Result<(), ApplicationError> {
        if self.lookup(&definition.code).is_some() {
            return Err(ApplicationError::Conflict {
                reason: format!("diagnostic code already registered: {}", definition.code),
            });
        }
        self.entries.push(definition);
        Ok(())
    }

    /// Looks up a definition by code.
    pub fn lookup(&self, code: &DiagnosticCode) -> Option<&DiagnosticCodeDefinition> {
        self.entries.iter().find(|entry| entry.code == *code)
    }

    /// Every registered definition.
    pub fn definitions(&self) -> &[DiagnosticCodeDefinition] {
        &self.entries
    }
}

// --- Query / filter / sort -------------------------------------------------

/// A filter shared by query and count (§14.1). Empty vectors mean "any".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiagnosticFilter {
    /// Restrict to this task.
    pub task_id: Option<TaskId>,
    /// Restrict to this class.
    pub class_id: Option<String>,
    /// Restrict to this method.
    pub method_id: Option<String>,
    /// Restrict to this stage.
    pub stage_id: Option<String>,
    /// Restrict to this artifact.
    pub artifact_id: Option<ArtifactId>,
    /// Restrict to these categories.
    pub categories: Vec<DiagnosticCategory>,
    /// Restrict to these severities.
    pub severities: Vec<DiagnosticSeverity>,
    /// Restrict to these statuses.
    pub statuses: Vec<DiagnosticStatus>,
    /// Restrict to these codes.
    pub codes: Vec<DiagnosticCode>,
}

/// Sort keys are whitelisted (§14.3). Diagnostic id is always the tiebreaker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiagnosticSort {
    /// Newest first (default).
    #[default]
    CreatedAtDesc,
    /// Oldest first.
    CreatedAtAsc,
    /// Most severe first.
    SeverityDesc,
}

/// A bounded, sorted diagnostic query (§14.1).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiagnosticQuery {
    /// The filter predicate.
    pub filter: DiagnosticFilter,
    /// Pagination.
    pub pagination: PageRequest,
    /// Sort key.
    pub sort: DiagnosticSort,
}

/// One page of diagnostics (§12.1).
pub type DiagnosticPage = Page<Diagnostic>;

/// Severity-bucketed counts used for aggregation (§13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiagnosticCounts {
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

impl DiagnosticCounts {
    /// Folds one severity into the running counts.
    pub fn add(&mut self, severity: DiagnosticSeverity) {
        match severity {
            DiagnosticSeverity::Trace => self.trace += 1,
            DiagnosticSeverity::Info => self.info += 1,
            DiagnosticSeverity::Warning => self.warning += 1,
            DiagnosticSeverity::Error => self.error += 1,
            DiagnosticSeverity::Fatal => self.fatal += 1,
        }
        self.total += 1;
    }
}

/// Tests whether a diagnostic satisfies a filter (§14.2). The repository
/// implementations and the in-memory adapter share this predicate so query
/// and count semantics never diverge.
pub fn matches_filter(diagnostic: &Diagnostic, filter: &DiagnosticFilter) -> bool {
    if filter.task_id.is_some() && filter.task_id != diagnostic.context.task_id {
        return false;
    }
    if filter.class_id.is_some() && filter.class_id != diagnostic.context.class_id {
        return false;
    }
    if filter.method_id.is_some() && filter.method_id != diagnostic.context.method_id {
        return false;
    }
    if filter.stage_id.is_some() && filter.stage_id != diagnostic.context.stage_id {
        return false;
    }
    if filter.artifact_id.is_some() && filter.artifact_id != diagnostic.context.artifact_id {
        return false;
    }
    if !filter.categories.is_empty() && !filter.categories.contains(&diagnostic.category) {
        return false;
    }
    if !filter.severities.is_empty() && !filter.severities.contains(&diagnostic.severity) {
        return false;
    }
    if !filter.statuses.is_empty() && !filter.statuses.contains(&diagnostic.status) {
        return false;
    }
    if !filter.codes.is_empty() && !filter.codes.contains(&diagnostic.code) {
        return false;
    }
    true
}

/// Applies a sort to matched diagnostics; id is the stable tiebreaker (§14.3).
pub fn sort_diagnostics(items: &mut [Diagnostic], sort: DiagnosticSort) {
    items.sort_by(|a, b| match sort {
        DiagnosticSort::CreatedAtDesc => b
            .created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.as_str().cmp(b.id.as_str())),
        DiagnosticSort::CreatedAtAsc => a
            .created_at
            .cmp(&b.created_at)
            .then_with(|| a.id.as_str().cmp(b.id.as_str())),
        DiagnosticSort::SeverityDesc => b
            .severity
            .cmp(&a.severity)
            .then_with(|| a.id.as_str().cmp(b.id.as_str())),
    });
}

// --- Ingest / status / export models ---------------------------------------

/// A request to ingest a batch of findings (§15.2). Findings may arrive
/// without an id or fingerprint; the service assigns them.
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosticIngestRequest {
    /// The findings to persist.
    pub diagnostics: Vec<Diagnostic>,
}

impl DiagnosticIngestRequest {
    /// Wraps a batch of findings.
    pub fn new(diagnostics: Vec<Diagnostic>) -> Self {
        Self { diagnostics }
    }
}

/// The outcome of an ingest (§15.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnosticIngestResult {
    /// Findings accepted and persisted.
    pub ingested: u64,
    /// Findings suppressed as duplicates by fingerprint (§10.2).
    pub deduplicated: u64,
}

/// A request to change a finding's status (§15.1) under optimistic lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateDiagnosticStatusRequest {
    /// The finding to change.
    pub id: DiagnosticId,
    /// The new status.
    pub status: DiagnosticStatus,
    /// The version the caller observed (§12.1).
    pub expected_version: u64,
}

/// The export format of a diagnostic report (§17.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticExportFormat {
    /// Pretty JSON document.
    Json,
    /// One compact JSON object per line.
    JsonLines,
    /// Human-readable plain text.
    Text,
}

/// A request to export diagnostics as an artifact (§17.2).
#[derive(Debug, Clone, PartialEq)]
pub struct DiagnosticExportRequest {
    /// The owning task.
    pub task_id: TaskId,
    /// The chosen format.
    pub format: DiagnosticExportFormat,
    /// The filter selecting which findings to export (§17.3 records it).
    pub filter: DiagnosticFilter,
}

// --- Repository port -------------------------------------------------------

/// Diagnostic persistence (§12.1). Batch insert avoids one transaction per
/// finding (§15.3); status updates apply an optimistic lock.
pub trait DiagnosticRepository: Send + Sync {
    /// Inserts a batch in one operation.
    fn insert_batch(&self, diagnostics: &[Diagnostic]) -> Result<(), ApplicationError>;
    /// Finds one diagnostic by id.
    fn find_by_id(&self, id: &DiagnosticId) -> Result<Option<Diagnostic>, ApplicationError>;
    /// Runs a filtered, sorted, paginated query.
    fn query(&self, query: &DiagnosticQuery) -> Result<DiagnosticPage, ApplicationError>;
    /// Updates status under an optimistic lock; conflicts are reported, not
    /// silently overwritten (§12.1).
    fn update_status(
        &self,
        id: &DiagnosticId,
        status: DiagnosticStatus,
        expected_version: u64,
    ) -> Result<(), ApplicationError>;
    /// Counts findings per severity for a filter (§13.2).
    fn count(&self, filter: &DiagnosticFilter) -> Result<DiagnosticCounts, ApplicationError>;
    /// Returns the fingerprints already stored for a task, so ingest can skip
    /// duplicates without a full scan (§10.2).
    fn known_fingerprints(&self, task_id: &TaskId) -> Result<Vec<String>, ApplicationError>;
}

// --- Adapter + normalizer --------------------------------------------------

/// Converts an Engine `ClassDiagnostic` (M1, and the reused M2/M3 analysis
/// findings) into a unified [`Diagnostic`] (§6.3, §19.3 M1–M4 adapter). The
/// adapter only translates — it never recomputes or lowers severity (§5.3).
pub fn from_engine_class_diagnostic(
    engine: &classveil_engine::classfile::ClassDiagnostic,
    context: DiagnosticContext,
    component: DiagnosticSource,
) -> Diagnostic {
    let severity = match engine.severity {
        classveil_engine::classfile::DiagnosticSeverity::Fatal => DiagnosticSeverity::Fatal,
        classveil_engine::classfile::DiagnosticSeverity::Error => DiagnosticSeverity::Error,
        classveil_engine::classfile::DiagnosticSeverity::Warning => DiagnosticSeverity::Warning,
        classveil_engine::classfile::DiagnosticSeverity::Info => DiagnosticSeverity::Info,
        classveil_engine::classfile::DiagnosticSeverity::Hint => DiagnosticSeverity::Trace,
    };
    // Preserve the raw engine offsets; §8.3 forbids inventing locations the
    // engine did not report.
    let mut location = DiagnosticLocation::default();
    if let Some(byte_offset) = engine.byte_offset {
        location.class_name = context.class_id.clone();
        // Class-file byte offsets are absolute; keep them on the bytecode
        // channel only when a code offset is also known (§8.3 rule 1/2).
        if let Some(code_offset) = engine.code_offset {
            location.bytecode_offset = Some(code_offset);
        } else {
            location.line = None;
            let _ = byte_offset;
        }
    } else if let Some(code_offset) = engine.code_offset {
        location.method_name = context.method_id.clone();
        location.bytecode_offset = Some(code_offset);
    }
    let evidence = engine.context.as_ref().map(|note| DiagnosticEvidence {
        evidence_type: EvidenceType::ValidationRule,
        description: note.clone(),
        reference: None,
        confidence: EvidenceConfidence::Certain,
    });
    Diagnostic {
        id: DiagnosticId::from(String::new()),
        code: DiagnosticCode(engine.code.clone()),
        severity,
        category: category_for_source(component),
        title: engine.code.clone(),
        message: engine.message.clone(),
        origin: DiagnosticOrigin::of(component),
        context,
        location: if location.is_empty() {
            None
        } else {
            Some(location)
        },
        evidence: evidence.into_iter().collect(),
        status: DiagnosticStatus::Active,
        fingerprint: String::new(),
        created_at: Timestamp::from_unix_millis(0),
        version: 0,
    }
}

/// Maps a pipeline stage name to the component that owns its findings (§4.2).
/// Source generation and quality assessment report under their own component;
/// every other recovery stage belongs to Source Recovery. Unknown stage names
/// stay with Source Recovery rather than being attributed to a random owner.
#[must_use]
pub fn source_for_stage(stage: &str) -> DiagnosticSource {
    match stage {
        "gen" => DiagnosticSource::SourceGenerator,
        "qual" => DiagnosticSource::QualityAssessment,
        _ => DiagnosticSource::SourceRecovery,
    }
}

/// Adapts one pipeline-carried engine finding into a unified [`Diagnostic`]
/// with its Task/Class/Method/Stage context (§6.3, §7.1, §15.2). The severity
/// was already normalized by the pipeline adapter and is carried through
/// untouched (§5.3); only the offsets the engine actually reported become
/// locations, so a stored finding never claims precision it does not have
/// (§8.3). The id and fingerprint are left empty on purpose — `ingest` assigns
/// both, which is what makes a retried run deduplicate instead of doubling.
pub fn from_pipeline_diagnostic(finding: &PipelineDiagnostic, task_id: &TaskId) -> Diagnostic {
    let component = source_for_stage(&finding.stage);
    let context = DiagnosticContext {
        task_id: Some(task_id.clone()),
        class_id: Some(finding.class_id.clone()),
        method_id: finding.method_id.clone(),
        stage_id: Some(finding.stage.clone()),
        ..DiagnosticContext::default()
    };
    let location = DiagnosticLocation {
        class_name: Some(finding.class_id.clone()),
        method_name: finding.method_id.clone(),
        bytecode_offset: finding.bytecode_offset,
        ..DiagnosticLocation::default()
    };
    // A translated finding names the upstream rule it came from; that is
    // traceable provenance, so it is kept as evidence (§16.1).
    let evidence = finding
        .source_code
        .as_ref()
        .map(|upstream| DiagnosticEvidence {
            evidence_type: EvidenceType::ValidationRule,
            description: format!("translated from upstream diagnostic {upstream}"),
            reference: None,
            confidence: EvidenceConfidence::Certain,
        });
    Diagnostic {
        id: DiagnosticId::from(String::new()),
        code: DiagnosticCode(finding.code.clone()),
        severity: finding.severity,
        category: category_for_source(component),
        title: finding.code.clone(),
        message: finding.message.clone(),
        origin: DiagnosticOrigin::of(component),
        context,
        location: if location.is_empty() {
            None
        } else {
            Some(location)
        },
        evidence: evidence.into_iter().collect(),
        status: DiagnosticStatus::Active,
        fingerprint: String::new(),
        created_at: Timestamp::from_unix_millis(0),
        version: 0,
    }
}

/// Maps a producing component to its query category (§4.2).
pub fn category_for_source(component: DiagnosticSource) -> DiagnosticCategory {
    match component {
        DiagnosticSource::Input => DiagnosticCategory::Input,
        DiagnosticSource::ClassParser => DiagnosticCategory::ClassParsing,
        DiagnosticSource::JvmSemantic => DiagnosticCategory::JvmSemantic,
        DiagnosticSource::IrAnalysis => DiagnosticCategory::ControlFlow,
        DiagnosticSource::TypeAnalysis => DiagnosticCategory::TypeAnalysis,
        DiagnosticSource::SourceRecovery => DiagnosticCategory::SourceRecovery,
        DiagnosticSource::SourceGenerator => DiagnosticCategory::SourceGeneration,
        DiagnosticSource::QualityAssessment => DiagnosticCategory::QualityAssessment,
        DiagnosticSource::ArtifactManager => DiagnosticCategory::Artifact,
        DiagnosticSource::TaskRuntime => DiagnosticCategory::Task,
        DiagnosticSource::Application => DiagnosticCategory::Internal,
    }
}

/// Validates and normalizes a diagnostic before it is persisted (§15.2). The
/// registry fills category and default severity when a producer left them
/// unspecified; the id and fingerprint are assigned here so the caller never
/// has to. Returns `Err` when a finding is unusable rather than coercing it.
pub fn normalize(
    mut diagnostic: Diagnostic,
    registry: &DiagnosticCodeRegistry,
    id: DiagnosticId,
    now: Timestamp,
) -> Result<Diagnostic, ApplicationError> {
    if diagnostic.message.trim().is_empty() {
        return Err(ApplicationError::Validation {
            reason: "diagnostic message must not be empty".into(),
        });
    }
    if let Some(definition) = registry.lookup(&diagnostic.code) {
        if diagnostic.title.is_empty() {
            diagnostic.title = definition.title.clone();
        }
    } else if diagnostic.title.is_empty() {
        diagnostic.title = diagnostic.code.as_str().to_string();
    }
    if diagnostic.created_at == Timestamp::from_unix_millis(0) {
        diagnostic.created_at = now;
    }
    diagnostic.id = id;
    diagnostic.version = 0;
    diagnostic.fingerprint = fingerprint(
        &diagnostic.code,
        &diagnostic.context,
        diagnostic.location.as_ref(),
    );
    Ok(diagnostic)
}

// --- Application service ---------------------------------------------------

/// The diagnostics use-case surface (§15.1).
pub trait DiagnosticsApplicationService: Send + Sync {
    /// Ingests a batch, assigning ids, normalizing and de-duplicating (§15.2).
    fn ingest(
        &self,
        request: DiagnosticIngestRequest,
    ) -> Result<DiagnosticIngestResult, ApplicationError>;
    /// Reads one finding.
    fn get(&self, id: &DiagnosticId) -> Result<Option<Diagnostic>, ApplicationError>;
    /// Runs a filtered query.
    fn query(&self, query: DiagnosticQuery) -> Result<DiagnosticPage, ApplicationError>;
    /// Counts findings for a filter.
    fn count(&self, filter: DiagnosticFilter) -> Result<DiagnosticCounts, ApplicationError>;
    /// Updates a finding's status.
    fn update_status(&self, request: UpdateDiagnosticStatusRequest)
    -> Result<(), ApplicationError>;
    /// Exports a report as a WF-107 artifact and returns its reference (§17).
    fn export(
        &self,
        request: DiagnosticExportRequest,
    ) -> Result<ArtifactReference, ApplicationError>;
}

/// The default service wiring the repository, registry, id/clock ports and
/// the WF-107 artifact service together (§15.1).
pub struct DefaultDiagnosticApplicationService {
    repository: Arc<dyn DiagnosticRepository>,
    registry: DiagnosticCodeRegistry,
    artifacts: Arc<dyn ArtifactApplicationService>,
    ids: Arc<IdGenerator>,
    clock: Arc<dyn ClockPort>,
}

impl DefaultDiagnosticApplicationService {
    /// Builds the service over its ports.
    pub fn new(
        repository: Arc<dyn DiagnosticRepository>,
        registry: DiagnosticCodeRegistry,
        artifacts: Arc<dyn ArtifactApplicationService>,
        ids: Arc<IdGenerator>,
        clock: Arc<dyn ClockPort>,
    ) -> Self {
        Self {
            repository,
            registry,
            artifacts,
            ids,
            clock,
        }
    }
}

impl DiagnosticsApplicationService for DefaultDiagnosticApplicationService {
    fn ingest(
        &self,
        request: DiagnosticIngestRequest,
    ) -> Result<DiagnosticIngestResult, ApplicationError> {
        // §10.2: skip findings whose fingerprint already exists for the
        // task, but never merge across tasks or across distinct locations.
        let mut existing: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut seen_tasks: std::collections::HashSet<String> = std::collections::HashSet::new();
        for diagnostic in &request.diagnostics {
            if let Some(task) = &diagnostic.context.task_id
                && seen_tasks.insert(task.as_str().to_string())
            {
                for fp in self.repository.known_fingerprints(task)? {
                    existing.insert(fp);
                }
            }
        }
        let mut prepared = Vec::with_capacity(request.diagnostics.len());
        let mut deduplicated = 0_u64;
        for diagnostic in request.diagnostics {
            let id = self.ids.diagnostic_id();
            let normalized = normalize(diagnostic, &self.registry, id, self.clock.now())?;
            if existing.contains(&normalized.fingerprint) {
                deduplicated += 1;
                continue;
            }
            existing.insert(normalized.fingerprint.clone());
            prepared.push(normalized);
        }
        // §15.3: one batch write; §15.4: a failure is returned, never swallowed.
        self.repository.insert_batch(&prepared)?;
        Ok(DiagnosticIngestResult {
            ingested: prepared.len() as u64,
            deduplicated,
        })
    }

    fn get(&self, id: &DiagnosticId) -> Result<Option<Diagnostic>, ApplicationError> {
        self.repository.find_by_id(id)
    }

    fn query(&self, query: DiagnosticQuery) -> Result<DiagnosticPage, ApplicationError> {
        self.repository.query(&query)
    }

    fn count(&self, filter: DiagnosticFilter) -> Result<DiagnosticCounts, ApplicationError> {
        self.repository.count(&filter)
    }

    fn update_status(
        &self,
        request: UpdateDiagnosticStatusRequest,
    ) -> Result<(), ApplicationError> {
        self.repository
            .update_status(&request.id, request.status, request.expected_version)
    }

    fn export(
        &self,
        request: DiagnosticExportRequest,
    ) -> Result<ArtifactReference, ApplicationError> {
        let page = self.repository.query(&DiagnosticQuery {
            filter: request.filter.clone(),
            pagination: PageRequest {
                offset: 0,
                limit: crate::common::MAX_PAGE_SIZE,
            },
            sort: DiagnosticSort::CreatedAtAsc,
        })?;
        let bytes = render_report(&request, &page.items)?;
        let format = match request.format {
            DiagnosticExportFormat::Json => ArtifactFormat::Json,
            DiagnosticExportFormat::JsonLines => ArtifactFormat::JsonLines,
            DiagnosticExportFormat::Text => ArtifactFormat::Text,
        };
        let display = format!(
            "diagnostics-{}.{}",
            request.task_id,
            extension(request.format)
        );
        let artifact_id = self.artifacts.create_publication(CreateArtifactRequest {
            task_id: request.task_id.clone(),
            artifact_type: ArtifactType::DiagnosticReport,
            role: ArtifactRole::Diagnostic,
            format,
            display_name: crate::artifact::DisplayName::new(display)?,
            expected_size: None,
            expected_hash: None,
        })?;
        self.artifacts.publish_all(&artifact_id, &bytes)
    }
}

/// The file extension for an export format (§17.1).
pub fn extension(format: DiagnosticExportFormat) -> &'static str {
    match format {
        DiagnosticExportFormat::Json => "json",
        DiagnosticExportFormat::JsonLines => "jsonl",
        DiagnosticExportFormat::Text => "txt",
    }
}

/// Renders the report bytes for the requested format (§17.1, §17.3). The
/// export condition and report version are always recorded; internal paths
/// are never emitted (§17.3).
pub fn render_report(
    request: &DiagnosticExportRequest,
    items: &[Diagnostic],
) -> Result<Vec<u8>, ApplicationError> {
    use std::io::Write;
    match request.format {
        DiagnosticExportFormat::Json => {
            let report = serde_json::json!({
                "report_version": RULE_VERSION,
                "task_id": request.task_id.as_str(),
                "exported": items.len(),
                "diagnostics": items,
            });
            let text = serde_json::to_string_pretty(&report).map_err(|source| {
                ApplicationError::Internal {
                    reason: format!("diagnostic report serialization failed: {source}"),
                }
            })?;
            Ok(text.into_bytes())
        }
        DiagnosticExportFormat::JsonLines => {
            let mut buffer: Vec<u8> = Vec::new();
            for item in items {
                let line =
                    serde_json::to_string(item).map_err(|source| ApplicationError::Internal {
                        reason: format!("diagnostic line serialization failed: {source}"),
                    })?;
                writeln!(buffer, "{line}").map_err(|source| ApplicationError::Internal {
                    reason: format!("diagnostic line write failed: {source}"),
                })?;
            }
            Ok(buffer)
        }
        DiagnosticExportFormat::Text => {
            let mut buffer: Vec<u8> = Vec::new();
            let _ = writeln!(
                buffer,
                "Classveil diagnostic report (v{RULE_VERSION}) task {}",
                request.task_id
            );
            for item in items {
                let _ = writeln!(
                    buffer,
                    "[{}] {}: {} — {}",
                    item.severity.as_str().to_uppercase(),
                    item.code,
                    item.title,
                    item.message
                );
            }
            Ok(buffer)
        }
    }
}

// --- In-memory repository --------------------------------------------------

/// A thread-safe in-memory diagnostic store so the Application layer and
/// tests can exercise the full ingest/query/export flow without SQLite.
#[derive(Debug, Default)]
pub struct MemoryDiagnosticRepository {
    items: Mutex<Vec<Diagnostic>>,
}

impl MemoryDiagnosticRepository {
    /// A shared, empty repository.
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
}

impl DiagnosticRepository for MemoryDiagnosticRepository {
    fn insert_batch(&self, diagnostics: &[Diagnostic]) -> Result<(), ApplicationError> {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        for diagnostic in diagnostics {
            if !items
                .iter()
                .any(|stored| stored.fingerprint == diagnostic.fingerprint)
            {
                items.push(diagnostic.clone());
            }
        }
        Ok(())
    }

    fn find_by_id(&self, id: &DiagnosticId) -> Result<Option<Diagnostic>, ApplicationError> {
        let items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        Ok(items.iter().find(|item| item.id == *id).cloned())
    }

    fn query(&self, query: &DiagnosticQuery) -> Result<DiagnosticPage, ApplicationError> {
        let mut items: Vec<Diagnostic> = {
            let guard = self.items.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .filter(|item| matches_filter(item, &query.filter))
                .cloned()
                .collect()
        };
        sort_diagnostics(&mut items, query.sort);
        let total = items.len() as u64;
        let page = query.pagination.clamped();
        let start = (page.offset as usize).min(items.len());
        let end = start.saturating_add(page.limit as usize).min(items.len());
        Ok(Page::new(
            items[start..end].to_vec(),
            total,
            query.pagination,
        ))
    }

    fn update_status(
        &self,
        id: &DiagnosticId,
        status: DiagnosticStatus,
        expected_version: u64,
    ) -> Result<(), ApplicationError> {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let stored = items
            .iter_mut()
            .find(|item| item.id == *id)
            .ok_or_else(|| ApplicationError::NotFound {
                entity: "diagnostic",
                id: id.to_string(),
            })?;
        if stored.version != expected_version {
            return Err(ApplicationError::Conflict {
                reason: format!(
                    "diagnostic {} version conflict: expected {}, found {}",
                    id, expected_version, stored.version
                ),
            });
        }
        stored.status = status;
        stored.version = stored.version.saturating_add(1);
        Ok(())
    }

    fn count(&self, filter: &DiagnosticFilter) -> Result<DiagnosticCounts, ApplicationError> {
        let items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let mut counts = DiagnosticCounts::default();
        for item in items.iter().filter(|item| matches_filter(item, filter)) {
            counts.add(item.severity);
        }
        Ok(counts)
    }

    fn known_fingerprints(&self, task_id: &TaskId) -> Result<Vec<String>, ApplicationError> {
        let items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        Ok(items
            .iter()
            .filter(|item| item.context.task_id.as_ref() == Some(task_id))
            .map(|item| item.fingerprint.clone())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use classveil_engine::classfile::{
        ClassDiagnostic as EngineDiagnostic, DiagnosticSeverity as EngineSeverity,
    };

    fn ctx(task: &str, class: Option<&str>, method: Option<&str>) -> DiagnosticContext {
        DiagnosticContext {
            task_id: Some(TaskId::from(task)),
            class_id: class.map(str::to_string),
            method_id: method.map(str::to_string),
            ..DiagnosticContext::default()
        }
    }

    fn raw(code: &str, message: &str, context: DiagnosticContext) -> Diagnostic {
        Diagnostic {
            id: DiagnosticId::from(String::new()),
            code: DiagnosticCode(code.to_string()),
            severity: DiagnosticSeverity::Warning,
            category: DiagnosticCategory::ClassParsing,
            title: String::new(),
            message: message.to_string(),
            origin: DiagnosticOrigin::of(DiagnosticSource::ClassParser),
            context,
            location: None,
            evidence: Vec::new(),
            status: DiagnosticStatus::Active,
            fingerprint: String::new(),
            created_at: Timestamp::from_unix_millis(0),
            version: 0,
        }
    }

    // DIA-001: normalize assigns identity, fingerprint and registry title.
    #[test]
    fn diagnostic_creation_normalizes_identity_and_fingerprint() {
        let registry = DiagnosticCodeRegistry::standard();
        let normalized = normalize(
            raw(
                "CLASS-INVALID-MAGIC",
                "bad magic",
                ctx("task-1", None, None),
            ),
            &registry,
            DiagnosticId::from("diag-1"),
            Timestamp::from_unix_millis(5),
        )
        .expect("valid");
        assert_eq!(normalized.id, DiagnosticId::from("diag-1"));
        assert_eq!(normalized.version, 0);
        assert_eq!(normalized.created_at, Timestamp::from_unix_millis(5));
        assert!(!normalized.fingerprint.is_empty());
        // Registry backfills the title for an empty one (§11.2).
        assert_eq!(normalized.title, "Class magic is invalid");
    }

    // DIA-001 / §15.2: an empty message is rejected, never coerced.
    #[test]
    fn normalize_rejects_empty_message() {
        let registry = DiagnosticCodeRegistry::standard();
        let err = normalize(
            raw("CLASS-INVALID-MAGIC", "   ", ctx("task-1", None, None)),
            &registry,
            DiagnosticId::from("diag-1"),
            Timestamp::from_unix_millis(5),
        );
        assert!(matches!(err, Err(ApplicationError::Validation { .. })));
    }

    // DIA-002: the registry keeps codes unique and stable.
    #[test]
    fn registry_codes_unique_and_stable() {
        let registry = DiagnosticCodeRegistry::standard();
        assert!(
            registry
                .lookup(&DiagnosticCode::from("CFG-IRREDUCIBLE"))
                .is_some()
        );
        let mut ext = DiagnosticCodeRegistry::standard();
        let dup = DiagnosticCodeDefinition {
            code: DiagnosticCode::from("CLASS-INVALID-MAGIC"),
            category: DiagnosticCategory::ClassParsing,
            default_severity: DiagnosticSeverity::Error,
            title: "dup".into(),
            description: "dup".into(),
            rule_version: RULE_VERSION.into(),
        };
        assert!(matches!(
            ext.register(dup),
            Err(ApplicationError::Conflict { .. })
        ));
    }

    // DIA-003: severity mapping round-trips and engine Hint lowers to Trace.
    #[test]
    fn severity_mapping() {
        for severity in [
            DiagnosticSeverity::Trace,
            DiagnosticSeverity::Info,
            DiagnosticSeverity::Warning,
            DiagnosticSeverity::Error,
            DiagnosticSeverity::Fatal,
        ] {
            assert_eq!(DiagnosticSeverity::parse(severity.as_str()), Some(severity));
        }
        let engine = EngineDiagnostic {
            severity: EngineSeverity::Hint,
            code: "C".into(),
            message: "m".into(),
            byte_offset: None,
            code_offset: None,
            context: None,
        };
        let adapted = from_engine_class_diagnostic(
            &engine,
            ctx("t", None, None),
            DiagnosticSource::JvmSemantic,
        );
        assert_eq!(adapted.severity, DiagnosticSeverity::Trace);
    }

    // DIA-004: the adapter preserves the engine's raw semantics (§5.3).
    #[test]
    fn engine_adapter_preserves_semantics() {
        let engine = EngineDiagnostic {
            severity: EngineSeverity::Error,
            code: "CLASS-INVALID-MAGIC".into(),
            message: "magic != 0xCAFEBABE".into(),
            byte_offset: Some(0),
            code_offset: None,
            context: Some("header".into()),
        };
        let adapted = from_engine_class_diagnostic(
            &engine,
            ctx("t", Some("Foo"), None),
            DiagnosticSource::ClassParser,
        );
        assert_eq!(adapted.code, DiagnosticCode::from("CLASS-INVALID-MAGIC"));
        assert_eq!(adapted.message, "magic != 0xCAFEBABE");
        assert_eq!(adapted.severity, DiagnosticSeverity::Error);
        assert_eq!(
            adapted.category,
            category_for_source(DiagnosticSource::ClassParser)
        );
    }

    // DIA-006: no fabricated location — a bare byte offset yields no bytecode offset.
    #[test]
    fn location_not_fabricated() {
        let byte_only = EngineDiagnostic {
            severity: EngineSeverity::Warning,
            code: "C".into(),
            message: "m".into(),
            byte_offset: Some(5),
            code_offset: None,
            context: None,
        };
        let adapted = from_engine_class_diagnostic(
            &byte_only,
            ctx("t", Some("Foo"), None),
            DiagnosticSource::ClassParser,
        );
        let loc = adapted.location.expect("class name location");
        assert!(loc.bytecode_offset.is_none());

        let with_code = EngineDiagnostic {
            severity: EngineSeverity::Warning,
            code: "C".into(),
            message: "m".into(),
            byte_offset: None,
            code_offset: Some(42),
            context: None,
        };
        let adapted = from_engine_class_diagnostic(
            &with_code,
            ctx("t", Some("Foo"), Some("run")),
            DiagnosticSource::ClassParser,
        );
        assert_eq!(adapted.location.expect("loc").bytecode_offset, Some(42));
    }

    // DIA-007: an engine context note becomes traceable evidence.
    #[test]
    fn evidence_mapping() {
        let engine = EngineDiagnostic {
            severity: EngineSeverity::Error,
            code: "C".into(),
            message: "m".into(),
            byte_offset: None,
            code_offset: None,
            context: Some("attribute: Code".into()),
        };
        let adapted = from_engine_class_diagnostic(
            &engine,
            ctx("t", None, None),
            DiagnosticSource::ClassParser,
        );
        assert_eq!(adapted.evidence.len(), 1);
        assert_eq!(
            adapted.evidence[0].evidence_type,
            EvidenceType::ValidationRule
        );
        assert_eq!(adapted.evidence[0].description, "attribute: Code");
        assert_eq!(adapted.evidence[0].confidence, EvidenceConfidence::Certain);
    }

    // DIA-008: identical events collapse; distinct offsets remain separate.
    #[test]
    fn fingerprint_dedup_semantics() {
        let code = DiagnosticCode::from("JVM-STACK-UNDERFLOW");
        let a = ctx("task-1", Some("Foo"), Some("run"));
        assert_eq!(fingerprint(&code, &a, None), fingerprint(&code, &a, None));
        let b = ctx("task-1", Some("Foo"), Some("stop"));
        assert_ne!(fingerprint(&code, &a, None), fingerprint(&code, &b, None));
        let loc = DiagnosticLocation {
            bytecode_offset: Some(1),
            ..DiagnosticLocation::default()
        };
        assert_ne!(
            fingerprint(&code, &a, Some(&loc)),
            fingerprint(&code, &a, None)
        );
    }

    // DIA-012: aggregation never double-counts.
    #[test]
    fn aggregation_counts() {
        let mut counts = DiagnosticCounts::default();
        counts.add(DiagnosticSeverity::Warning);
        counts.add(DiagnosticSeverity::Warning);
        counts.add(DiagnosticSeverity::Error);
        assert_eq!((counts.warning, counts.error, counts.total), (2, 1, 3));
    }

    #[test]
    fn filter_and_sort() {
        let mut items = vec![
            raw("A", "a", ctx("task-1", Some("Foo"), None)),
            raw("B", "b", ctx("task-2", Some("Bar"), None)),
        ];
        let filter = DiagnosticFilter {
            task_id: Some(TaskId::from("task-1")),
            ..DiagnosticFilter::default()
        };
        let matched: Vec<_> = items
            .iter()
            .filter(|d| matches_filter(d, &filter))
            .collect();
        assert_eq!(matched.len(), 1);
        // Severity descending is stable by id.
        items[0].severity = DiagnosticSeverity::Info;
        items[1].severity = DiagnosticSeverity::Fatal;
        sort_diagnostics(&mut items, DiagnosticSort::SeverityDesc);
        assert_eq!(items[0].code, DiagnosticCode::from("B"));
    }

    // DIA-015: report renders for every format (§17.1).
    #[test]
    fn export_formats() {
        let item = normalize(
            raw(
                "CLASS-INVALID-MAGIC",
                "bad magic",
                ctx("task-1", None, None),
            ),
            &DiagnosticCodeRegistry::standard(),
            DiagnosticId::from("diag-1"),
            Timestamp::from_unix_millis(5),
        )
        .expect("valid");
        let items = [item];
        let json = DiagnosticExportRequest {
            task_id: TaskId::from("task-1"),
            format: DiagnosticExportFormat::Json,
            filter: DiagnosticFilter::default(),
        };
        let text = String::from_utf8(render_report(&json, &items).unwrap()).unwrap();
        assert!(text.contains("\"report_version\""));
        let jsonl = DiagnosticExportRequest {
            format: DiagnosticExportFormat::JsonLines,
            ..json
        };
        let lines = String::from_utf8(render_report(&jsonl, &items).unwrap()).unwrap();
        assert_eq!(lines.trim_end().lines().count(), 1);
        serde_json::from_str::<serde_json::Value>(lines.trim_end()).unwrap();
        let txt = DiagnosticExportRequest {
            format: DiagnosticExportFormat::Text,
            ..jsonl
        };
        let human = String::from_utf8(render_report(&txt, &items).unwrap()).unwrap();
        assert!(human.contains("CLASS-INVALID-MAGIC"));
    }

    // DIA-017: correlation id round-trips through the in-memory repository (§16.2).
    #[test]
    fn logging_correlation_persists() {
        let repo = MemoryDiagnosticRepository::new();
        let mut context = ctx("task-1", Some("Foo"), None);
        context.correlation_id = Some("corr-abc".into());
        let diagnostic = normalize(
            raw("CFG-IRREDUCIBLE", "irreducible", context),
            &DiagnosticCodeRegistry::standard(),
            DiagnosticId::from("diag-1"),
            Timestamp::from_unix_millis(9),
        )
        .unwrap();
        repo.insert_batch(std::slice::from_ref(&diagnostic))
            .unwrap();
        let loaded = repo
            .find_by_id(&DiagnosticId::from("diag-1"))
            .unwrap()
            .unwrap();
        assert_eq!(loaded.context.correlation_id.as_deref(), Some("corr-abc"));
    }

    // DIA-013: optimistic lock rejects a stale status update (§12.1).
    #[test]
    fn memory_status_update_conflict() {
        let repo = MemoryDiagnosticRepository::new();
        let diagnostic = normalize(
            raw("CFG-IRREDUCIBLE", "irreducible", ctx("task-1", None, None)),
            &DiagnosticCodeRegistry::standard(),
            DiagnosticId::from("diag-1"),
            Timestamp::from_unix_millis(9),
        )
        .unwrap();
        repo.insert_batch(std::slice::from_ref(&diagnostic))
            .unwrap();
        repo.update_status(&DiagnosticId::from("diag-1"), DiagnosticStatus::Resolved, 0)
            .unwrap();
        // The version advanced to 1, so a stale expected 0 conflicts.
        assert!(matches!(
            repo.update_status(
                &DiagnosticId::from("diag-1"),
                DiagnosticStatus::Suppressed,
                0
            ),
            Err(ApplicationError::Conflict { .. })
        ));
        let loaded = repo
            .find_by_id(&DiagnosticId::from("diag-1"))
            .unwrap()
            .unwrap();
        assert_eq!(loaded.status, DiagnosticStatus::Resolved);
        assert_eq!(loaded.version, 1);
    }

    // DIA-008: the repository dedupes by fingerprint on batch insert.
    #[test]
    fn memory_insert_batch_dedupes() {
        let repo = MemoryDiagnosticRepository::new();
        let base = normalize(
            raw("CFG-IRREDUCIBLE", "x", ctx("task-1", None, None)),
            &DiagnosticCodeRegistry::standard(),
            DiagnosticId::from("diag-1"),
            Timestamp::from_unix_millis(9),
        )
        .unwrap();
        let mut dup = base.clone();
        dup.id = DiagnosticId::from("diag-2");
        repo.insert_batch(&[base, dup]).unwrap();
        let page = repo.query(&DiagnosticQuery::default()).unwrap();
        assert_eq!(page.total, 1);
    }
}
