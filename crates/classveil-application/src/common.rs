//! Common application model (JRX-M5-WF-102 §4, SVC-T001…T003).
//!
//! Stable identifiers, the pagination model, the UTC time model and the shared
//! status enumerations used by every Application Service DTO. Presentation
//! (CLI/Desktop) and Agent Skill all speak these types; none of them depend on
//! engine internals.
//!
//! Time note: the specification sketches `DateTime<Utc>`. To honour the
//! dependency-minimisation policy the application models time as a
//! dependency-free UTC [`Timestamp`] (Unix epoch milliseconds); the semantics
//! (a UTC instant, presentation-local rendering) are unchanged.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Defines a stable application identifier newtype over `String`.
macro_rules! define_id {
    ($(#[$doc:meta])* $name:ident, $prefix:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            /// The identifier prefix used by the generator.
            pub const PREFIX: &'static str = $prefix;

            /// Borrows the identifier text.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_string())
            }
        }
    };
}

define_id!(
    /// Project identifier (§4.1).
    ProjectId,
    "prj"
);
define_id!(
    /// Input identifier (§4.1).
    InputId,
    "in"
);
define_id!(
    /// Task identifier (§4.1).
    TaskId,
    "task"
);
define_id!(
    /// Result identifier (§4.1).
    ResultId,
    "res"
);
define_id!(
    /// Artifact identifier (§4.1).
    ArtifactId,
    "art"
);
define_id!(
    /// Diagnostic identifier (§4.1).
    DiagnosticId,
    "diag"
);
define_id!(
    /// Class result identifier (JRX-M5-WF-106 §3.3); distinct from `ResultId`.
    ClassResultId,
    "cres"
);
define_id!(
    /// Method result identifier (JRX-M5-WF-106 §3.3).
    MethodResultId,
    "mres"
);
define_id!(
    /// Publication identifier (JRX-M5-WF-106 §15.3); identifies one result
    /// publication so a retry is idempotent.
    PublicationId,
    "pub"
);

/// A UTC instant as Unix epoch milliseconds (§4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Timestamp(i64);

impl Timestamp {
    /// The current UTC instant.
    pub fn now() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        Self(millis)
    }

    /// Builds a timestamp from Unix epoch milliseconds.
    pub const fn from_unix_millis(millis: i64) -> Self {
        Self(millis)
    }

    /// Unix epoch milliseconds.
    pub const fn as_unix_millis(self) -> i64 {
        self.0
    }
}

/// A pagination request (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageRequest {
    /// Zero-based item offset.
    pub offset: u64,
    /// Maximum items to return.
    pub limit: u32,
}

/// The maximum allowed page size (§4.2: bounded queries only).
pub const MAX_PAGE_SIZE: u32 = 500;

impl PageRequest {
    /// The first page of at most `limit` items.
    pub fn first(limit: u32) -> Self {
        Self { offset: 0, limit }
    }

    /// Clamps the limit into `1..=MAX_PAGE_SIZE` so no query is unbounded.
    pub fn clamped(self) -> Self {
        Self {
            offset: self.offset,
            limit: self.limit.clamp(1, MAX_PAGE_SIZE),
        }
    }
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: 50,
        }
    }
}

/// One page of a deterministically ordered collection (§4.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Page<T> {
    /// The page items.
    pub items: Vec<T>,
    /// Total matching items across all pages.
    pub total: u64,
    /// The offset this page started at.
    pub offset: u64,
    /// The limit this page used.
    pub limit: u32,
    /// Whether more items follow.
    pub has_more: bool,
}

impl<T> Page<T> {
    /// Builds a page from already-sliced items plus the total count.
    pub fn new(items: Vec<T>, total: u64, request: PageRequest) -> Self {
        let request = request.clamped();
        let has_more = request.offset.saturating_add(u64::from(items.len() as u32)) < total;
        Self {
            items,
            total,
            offset: request.offset,
            limit: request.limit,
            has_more,
        }
    }

    /// An empty page.
    pub fn empty(request: PageRequest) -> Self {
        Self::new(Vec::new(), 0, request)
    }
}

/// Task lifecycle status (JRX-M5-WF-105 §8.2, surfaced by WF-102 DTOs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    /// Created but not yet queued.
    Created,
    /// Waiting for a worker.
    Queued,
    /// Claimed by the dispatcher, not yet running (JRX-M5-WF-105 §4.1).
    Dispatching,
    /// Executing.
    Running,
    /// Cancellation requested, not yet terminal.
    Cancelling,
    /// Finished successfully.
    Completed,
    /// Finished with non-fatal diagnostics.
    CompletedWithWarnings,
    /// Finished with partial results.
    Partial,
    /// Failed without a usable result.
    Failed,
    /// Cancelled by the user (never a failure).
    Cancelled,
    /// Stopped by a resource limit.
    ResourceLimited,
}

impl TaskStatus {
    /// Whether this is a terminal state.
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed
                | Self::CompletedWithWarnings
                | Self::Partial
                | Self::Failed
                | Self::Cancelled
                | Self::ResourceLimited
        )
    }

    /// Whether the task can still accept a cancellation request.
    pub fn is_cancellable(self) -> bool {
        matches!(
            self,
            Self::Created | Self::Queued | Self::Dispatching | Self::Running
        )
    }
}

/// Result publication status (JRX-M5-WF-106 §3.5, §9.4), managed separately
/// from `TaskStatus`. The status comes from the final Task/Pipeline outcome;
/// the Result layer never re-infers it (§3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResultStatus {
    /// All units recovered completely.
    Complete,
    /// Complete with non-fatal warnings.
    CompleteWithWarnings,
    /// Some units partial or unsupported.
    Partial,
    /// No publishable result.
    Failed,
    /// Cancelled by the user (never a failure, §7.2).
    Cancelled,
    /// Stopped by a global resource limit (§7.2).
    ResourceLimited,
}

impl ResultStatus {
    /// Maps a terminal task status onto the honest result status (§3.5): a
    /// cancellation is `Cancelled` and a resource stop is `ResourceLimited`,
    /// never a disguised `Failed`.
    pub fn from_task_status(status: TaskStatus) -> Self {
        match status {
            TaskStatus::Completed => Self::Complete,
            TaskStatus::CompletedWithWarnings => Self::CompleteWithWarnings,
            TaskStatus::Partial => Self::Partial,
            TaskStatus::Failed => Self::Failed,
            TaskStatus::ResourceLimited => Self::ResourceLimited,
            TaskStatus::Cancelled => Self::Cancelled,
            TaskStatus::Created
            | TaskStatus::Queued
            | TaskStatus::Dispatching
            | TaskStatus::Running
            | TaskStatus::Cancelling => Self::Partial,
        }
    }
}

/// Input source classification (JRX-M5-WF-103 §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputSourceKind {
    /// A single `.class` file.
    ClassFile,
    /// A `.jar` archive (ZIP container with a manifest convention).
    JarArchive,
    /// A plain `.zip` archive.
    ZipArchive,
    /// A directory of class files.
    Directory,
}

/// Input registration/scan status (JRX-M5-WF-103 §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputStatus {
    /// Registered but not yet scanned.
    Registered,
    /// Scan in progress.
    Inspecting,
    /// Scanned and ready for decompilation.
    Ready,
    /// Usable, but the scan produced warnings.
    ReadyWithWarnings,
    /// The input is invalid.
    Invalid,
    /// The original input is no longer accessible.
    Unavailable,
    /// The content changed since registration.
    Changed,
}

/// Artifact classification (§10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtifactKind {
    /// Generated Java source.
    JavaSource,
    /// Bytecode-to-source mapping.
    SourceMap,
    /// Quality assessment report.
    QualityReport,
    /// Aggregated diagnostics report.
    DiagnosticReport,
    /// Task manifest.
    TaskManifest,
    /// Class-level metadata.
    ClassMetadata,
}

/// Diagnostic severity (§11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiagnosticSeverity {
    /// Informational.
    Info,
    /// Non-fatal warning.
    Warning,
    /// Fatal error.
    Error,
}

impl DiagnosticSeverity {
    /// Ordering rank; higher is more severe.
    pub fn rank(self) -> u8 {
        match self {
            Self::Info => 0,
            Self::Warning => 1,
            Self::Error => 2,
        }
    }
}

/// How a partial recovery is treated at generation time (§7.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartialGenerationPolicy {
    /// Publish whatever recovered, marking partial units.
    #[default]
    AllowPartial,
    /// Fail the task unless every unit recovers completely.
    RequireComplete,
}

/// A monotonic, process-unique identifier generator (SVC-T001: one mechanism,
/// never per-entry ad-hoc formats).
#[derive(Debug)]
pub struct IdGenerator {
    nonce: u64,
    counter: AtomicU64,
}

impl IdGenerator {
    /// Creates a generator with a start-up nonce so identifiers from distinct
    /// processes never collide.
    pub fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as u64)
            .unwrap_or(0);
        Self {
            nonce,
            counter: AtomicU64::new(0),
        }
    }

    /// Creates a generator with a fixed nonce (deterministic tests).
    pub fn with_nonce(nonce: u64) -> Self {
        Self {
            nonce,
            counter: AtomicU64::new(0),
        }
    }

    /// Next identifier for a kind, e.g. `task-<nonce>-<n>`.
    pub fn next(&self, prefix: &str) -> String {
        let index = self.counter.fetch_add(1, Ordering::Relaxed);
        format!("{prefix}-{:x}-{index}", self.nonce)
    }

    /// Next task identifier.
    pub fn task_id(&self) -> TaskId {
        TaskId(self.next(TaskId::PREFIX))
    }

    /// Next project identifier.
    pub fn project_id(&self) -> ProjectId {
        ProjectId(self.next(ProjectId::PREFIX))
    }

    /// Next input identifier.
    pub fn input_id(&self) -> InputId {
        InputId(self.next(InputId::PREFIX))
    }

    /// Next result identifier.
    pub fn result_id(&self) -> ResultId {
        ResultId(self.next(ResultId::PREFIX))
    }

    /// Next artifact identifier.
    pub fn artifact_id(&self) -> ArtifactId {
        ArtifactId(self.next(ArtifactId::PREFIX))
    }

    /// Next diagnostic identifier.
    pub fn diagnostic_id(&self) -> DiagnosticId {
        DiagnosticId(self.next(DiagnosticId::PREFIX))
    }
}

impl Default for IdGenerator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_carry_prefix_and_roundtrip() {
        let id = TaskId::from("task-abc-0");
        assert_eq!(id.as_str(), "task-abc-0");
        assert_eq!(id.to_string(), "task-abc-0");
        assert_eq!(TaskId::PREFIX, "task");
    }

    #[test]
    fn timestamp_is_utc_epoch_millis() {
        let ts = Timestamp::from_unix_millis(1_700_000_000_000);
        assert_eq!(ts.as_unix_millis(), 1_700_000_000_000);
        assert!(Timestamp::now().as_unix_millis() > 0);
    }

    #[test]
    fn page_request_is_bounded() {
        assert_eq!(PageRequest::first(10_000).clamped().limit, MAX_PAGE_SIZE);
        assert_eq!(PageRequest::first(0).clamped().limit, 1);
        assert_eq!(PageRequest::default().limit, 50);
    }

    #[test]
    fn page_reports_has_more_from_total() {
        let request = PageRequest {
            offset: 0,
            limit: 2,
        };
        let page = Page::new(vec![1, 2], 5, request);
        assert!(page.has_more);
        assert_eq!(page.total, 5);

        let last = Page::new(
            vec![5],
            5,
            PageRequest {
                offset: 4,
                limit: 2,
            },
        );
        assert!(!last.has_more);
    }

    #[test]
    fn task_status_terminal_and_cancellable() {
        assert!(TaskStatus::Running.is_cancellable());
        assert!(!TaskStatus::Running.is_terminal());
        assert!(TaskStatus::Completed.is_terminal());
        assert!(!TaskStatus::Completed.is_cancellable());
        // Cancelled is terminal but never a failure variant.
        assert!(TaskStatus::Cancelled.is_terminal());
    }

    #[test]
    fn severity_rank_orders_error_highest() {
        assert!(DiagnosticSeverity::Error.rank() > DiagnosticSeverity::Warning.rank());
        assert!(DiagnosticSeverity::Warning.rank() > DiagnosticSeverity::Info.rank());
    }

    #[test]
    fn id_generator_is_unique_and_prefixed() {
        let generator = IdGenerator::with_nonce(0x1234);
        let a = generator.task_id();
        let b = generator.task_id();
        assert_ne!(a, b);
        assert!(a.as_str().starts_with("task-1234-"));
        assert!(generator.project_id().as_str().starts_with("prj-"));
    }

    #[test]
    fn default_partial_policy_allows_partial() {
        assert_eq!(
            PartialGenerationPolicy::default(),
            PartialGenerationPolicy::AllowPartial
        );
    }
}
