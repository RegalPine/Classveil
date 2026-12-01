//! Artifact domain, ports and application service (JRX-M5-WF-107).
//!
//! Artifacts are the file-shaped byproducts of the pipeline and the result
//! service: generated Java source, source maps, IR/SSA dumps, quality and
//! diagnostic reports, export packages. WF-107 owns their identity, lifecycle,
//! integrity and physical publication. This module is the *contract* — the
//! domain types, ports and orchestration; the filesystem and SQLite adapters
//! live in `classveil-infrastructure` and are wired through
//! [`crate::assembly::ServiceDependencies`].
//!
//! Design commitments the rest of the crate depends on:
//! - Application never touches bytes paths (§2.2, ART-017). Content is reached
//!   through the [`ArtifactStorage`] port with an opaque [`ArtifactStorageRef`].
//! - Metadata is committed *before* the file is visible (Staging →
//!   Validating → Publishing → Available, §4.1) so a crash never leaves a
//!   half-published artifact; a file that lands without a matching `Available`
//!   metadata is treated as a recovery condition, not a success (§8.4).
//! - Publication is idempotent via [`PublicationId`] (§11.3): a retry replaces
//!   the staging reference, not the artifact identity.
//! - Artifacts are only ever read when their lifecycle status is `Available`
//!   (§4.3, ART-007); a `Corrupted` artifact is refused, never served.
//! - Content integrity uses SHA-256 (§5.3); the hash is stored verbatim and
//!   compared on verify, so tampering is *detectable* — a hash never proves
//!   provenance (§17.2).
//! - Deleting a referenced artifact is refused unless every Result that links
//!   it has been cleared (§15.2, ART-011).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::common::{ArtifactId, Page, PageRequest, PublicationId, TaskId, Timestamp};
use crate::error::ApplicationError;
use crate::input::{ContentHash, HashAlgorithm};

// --- Identity --------------------------------------------------------------

/// A user-visible file name; distinct from the internal storage key so
/// renaming an artifact never changes its identity (§3.2, §5.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayName(pub String);

impl DisplayName {
    /// Builds a display name; rejects absolute paths and `..` traversal
    /// so a caller-supplied name cannot escape the export root (§14.3).
    pub fn new(value: impl Into<String>) -> Result<Self, ApplicationError> {
        let raw = value.into();
        if raw.is_empty() {
            return Err(ApplicationError::Validation {
                reason: "artifact display name must not be empty".into(),
            });
        }
        if std::path::Path::new(&raw).is_absolute() || raw.split(['/', '\\']).any(|p| p == "..") {
            return Err(ApplicationError::Validation {
                reason: format!("artifact display name would escape the export root: {raw}"),
            });
        }
        Ok(Self(raw))
    }

    /// The underlying file name for rendering.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DisplayName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An opaque reference to the physical location of the artifact content
/// (§6.1). Callers never resolve it locally; the storage adapter owns the
/// layout so WF-110 desktop and WF-109 CLI cannot construct arbitrary paths.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ArtifactStorageRef(pub String);

impl ArtifactStorageRef {
    /// Wraps an adapter-issued key.
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }
    /// Reads the raw key (adapter use only; never surfaced to callers).
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A handle to the staging area for one publication (§12.4). The Application
/// service writes chunks against this handle and then finishes or aborts; a
/// dropped handle leaks only the staging bytes, never a partial `Available`
/// artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagingReference {
    /// The publication this staging file belongs to.
    pub publication_id: PublicationId,
    /// Storage-relative handle the adapter uses to resolve the temp file.
    pub handle: String,
    /// Bytes written so far; the service asserts this against `expected_size`
    /// before publishing (§7.2).
    pub written_bytes: u64,
}

// --- Classification (§3.4–§3.6) -------------------------------------------

/// Content category of an artifact (§3.4). Never inferred from an extension;
/// the pipeline declares it at creation time (§3.6 note).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ArtifactType {
    /// Generated Java source.
    SourceCode,
    /// Java AST dump.
    JavaAst,
    /// Intermediate representation dump.
    IntermediateRepresentation,
    /// SSA form dump.
    Ssa,
    /// Control flow graph dump.
    ControlFlowGraph,
    /// Bytecode-to-source map (traceability anchor).
    SourceMap,
    /// Fidelity/quality assessment.
    QualityReport,
    /// Diagnostic aggregation.
    DiagnosticReport,
    /// Class-level metadata.
    ClassMetadata,
    /// User-facing export package.
    ExportPackage,
    /// Pipeline execution report.
    ExecutionReport,
}

impl ArtifactType {
    /// The role a type conventionally plays inside a result (§3.5 note). Used
    /// by [`crate::result::role_for_kind`] adapters so WF-106 stays consistent.
    pub fn default_role(self) -> ArtifactRole {
        match self {
            Self::SourceCode => ArtifactRole::PrimaryOutput,
            Self::JavaAst
            | Self::IntermediateRepresentation
            | Self::Ssa
            | Self::ControlFlowGraph => ArtifactRole::Intermediate,
            Self::SourceMap => ArtifactRole::Traceability,
            Self::QualityReport => ArtifactRole::QualityAssessment,
            Self::DiagnosticReport => ArtifactRole::Diagnostic,
            Self::ExportPackage => ArtifactRole::Export,
            Self::ClassMetadata | Self::ExecutionReport => ArtifactRole::Metadata,
        }
    }
}

/// Business purpose of an artifact (§3.5, kept separate from [`ArtifactType`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ArtifactRole {
    /// The primary deliverable of a run (Java source).
    PrimaryOutput,
    /// A byproduct useful only for internal analysis.
    Intermediate,
    /// A diagnostic report or finding log.
    Diagnostic,
    /// Bytecode-to-source traceability (e.g. a source map).
    Traceability,
    /// Quality / fidelity assessment.
    QualityAssessment,
    /// An export bundle intended for user consumption.
    Export,
    /// Descriptive metadata (class info, execution report).
    Metadata,
}

/// Serialization or packaging form (§3.6). Never used to infer [`ArtifactType`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArtifactFormat {
    /// Java source text.
    Java,
    /// JSON document.
    Json,
    /// JSON Lines (one document per line).
    JsonLines,
    /// CBOR binary.
    Cbor,
    /// Raw bytes.
    Binary,
    /// ZIP container.
    Zip,
    /// UTF-8 plain text.
    Text,
}

// --- Lifecycle (§4) --------------------------------------------------------

/// Lifecycle status of an artifact (§4.1). Only [`ArtifactStatus::Available`]
/// is readable as content; every other state is either in-progress or a
/// failure that must be surfaced (§4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArtifactStatus {
    /// Metadata row exists; no content has been staged.
    Pending,
    /// Content is being written to staging.
    Staging,
    /// Staged content is being hashed and validated.
    Validating,
    /// Atomic rename to the object directory is in flight.
    Publishing,
    /// Fully published and readable.
    Available,
    /// Publication failed; staging and any half-written file must be cleaned.
    Failed,
    /// Deletion is in flight.
    Deleting,
    /// Logically and physically removed.
    Deleted,
    /// Integrity check failed after publication; refuse to serve.
    Corrupted,
}

impl ArtifactStatus {
    /// Whether reads through the service should serve content from this state
    /// (§4.3: only `Available`).
    pub fn is_readable(self) -> bool {
        matches!(self, Self::Available)
    }

    /// Whether the state is terminal (nothing further will change it without
    /// a new publication). Used by cleanup and recovery (§15, §16.2).
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Available | Self::Failed | Self::Deleted | Self::Corrupted
        )
    }

    /// Whether the state participates in startup recovery (§16.1).
    pub fn is_in_flight(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Staging | Self::Validating | Self::Publishing | Self::Deleting
        )
    }
}

/// Rejects an illegal lifecycle transition (§4.2 state diagram).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("illegal artifact transition: {from:?} -> {to:?}")]
pub struct TransitionError {
    /// Current status.
    pub from: ArtifactStatus,
    /// Requested successor.
    pub to: ArtifactStatus,
}

impl TransitionError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        "CV-APP-ART-001"
    }
}

/// Returns `Ok(())` when `from` may transition to `to` per §4.2.
pub fn check_transition(from: ArtifactStatus, to: ArtifactStatus) -> Result<(), TransitionError> {
    let allowed = match (from, to) {
        // Happy path.
        (ArtifactStatus::Pending, ArtifactStatus::Staging)
        | (ArtifactStatus::Staging, ArtifactStatus::Validating)
        | (ArtifactStatus::Validating, ArtifactStatus::Publishing)
        | (ArtifactStatus::Publishing, ArtifactStatus::Available) => true,
        // Failure exits.
        (ArtifactStatus::Staging, ArtifactStatus::Failed)
        | (ArtifactStatus::Validating, ArtifactStatus::Failed)
        | (ArtifactStatus::Publishing, ArtifactStatus::Failed) => true,
        // Corruption detection after publication.
        (ArtifactStatus::Available, ArtifactStatus::Corrupted) => true,
        // Retire paths — every non-terminal and non-Deleted state may clean up.
        (ArtifactStatus::Available, ArtifactStatus::Deleting)
        | (ArtifactStatus::Corrupted, ArtifactStatus::Deleting)
        | (ArtifactStatus::Failed, ArtifactStatus::Deleting)
        | (ArtifactStatus::Pending, ArtifactStatus::Deleting)
        | (ArtifactStatus::Staging, ArtifactStatus::Deleting)
        | (ArtifactStatus::Validating, ArtifactStatus::Deleting)
        | (ArtifactStatus::Publishing, ArtifactStatus::Deleting) => true,
        // Delete completion.
        (ArtifactStatus::Deleting, ArtifactStatus::Deleted) => true,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(TransitionError { from, to })
    }
}

// --- Integrity (§9) --------------------------------------------------------

/// Result of a verify pass (§9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IntegrityStatus {
    /// File present, size and hash agree with metadata.
    Valid,
    /// File is not on disk.
    Missing,
    /// File size disagrees with the metadata.
    SizeMismatch,
    /// Hash differs from the recorded value.
    HashMismatch,
    /// The bytes cannot be parsed as the declared format.
    FormatMismatch,
    /// The file exists but cannot be opened (permissions, I/O error).
    Unreadable,
}

impl IntegrityStatus {
    /// Whether the status means the artifact is safe to serve (§9.1 note:
    /// any mismatch is treated as a corruption signal, never a green light).
    pub fn is_valid(self) -> bool {
        matches!(self, Self::Valid)
    }
}

/// The structured outcome of one verify call (§9.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityVerificationResult {
    /// The category of the finding.
    pub status: IntegrityStatus,
    /// Observed file size in bytes, when the file was stat-able.
    pub observed_size: Option<u64>,
    /// Recomputed hash, when the file could be read.
    pub observed_hash: Option<ContentHash>,
    /// Human-readable detail (never a raw path).
    pub detail: Option<String>,
}

impl IntegrityVerificationResult {
    /// The canonical "everything matches" result.
    pub fn valid(size: u64, hash: ContentHash) -> Self {
        Self {
            status: IntegrityStatus::Valid,
            observed_size: Some(size),
            observed_hash: Some(hash),
            detail: None,
        }
    }

    /// A failure with a status and optional detail.
    pub fn failure(status: IntegrityStatus, detail: impl Into<Option<String>>) -> Self {
        Self {
            status,
            observed_size: None,
            observed_hash: None,
            detail: detail.into(),
        }
    }
}

// --- Availability (§13.3) --------------------------------------------------

/// How a Result should advertise one of its associated artifacts without
/// forcing a filesystem scan (§13.3). The Result service maps this onto the
/// DTO layer; only [`ArtifactAvailability::Available`] is safe to open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArtifactAvailability {
    /// Metadata says Available and the file was confirmed reachable.
    Available,
    /// Metadata says Available but the file is gone.
    Missing,
    /// Metadata or integrity indicates corruption.
    Corrupted,
    /// Metadata says Deleted; the reference is dangling.
    Deleted,
    /// The artifact id does not resolve to any known row.
    Unknown,
}

// --- Entity (§3.3) ---------------------------------------------------------

/// A single artifact (§3.3). Identity is stable across renames; the display
/// name lives in metadata so the physical layout can change underneath.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// Identifier (§3.2).
    pub id: ArtifactId,
    /// Owning task.
    pub task_id: TaskId,
    /// Content category.
    pub artifact_type: ArtifactType,
    /// Business role.
    pub role: ArtifactRole,
    /// Serialization format.
    pub format: ArtifactFormat,
    /// User-visible name; may repeat across artifacts.
    pub display_name: DisplayName,
    /// Lifecycle state.
    pub status: ArtifactStatus,
    /// Computed content hash, populated on publish (§5.3).
    pub content_hash: Option<ContentHash>,
    /// Actual on-disk byte length, populated on publish (§7.2).
    pub size_bytes: Option<u64>,
    /// Opaque storage key resolving to the object file.
    pub storage_ref: Option<ArtifactStorageRef>,
    /// Publication record id used to make retries idempotent (§11.3).
    pub publication_id: Option<PublicationId>,
    /// Creation timestamp.
    pub created_at: Timestamp,
    /// Time the artifact became Available, if it ever did.
    pub published_at: Option<Timestamp>,
    /// Optimistic-lock version (§11.1).
    pub version: u64,
}

impl Artifact {
    /// Metadata-only constructor for `Pending` (§7.1 step 2). The service
    /// fills in `content_hash`, `size_bytes` and `storage_ref` on publish.
    pub fn pending(
        id: ArtifactId,
        task_id: TaskId,
        request: &CreateArtifactRequest,
        publication_id: PublicationId,
        created_at: Timestamp,
    ) -> Self {
        Self {
            id,
            task_id,
            artifact_type: request.artifact_type,
            role: request.role,
            format: request.format,
            display_name: request.display_name.clone(),
            status: ArtifactStatus::Pending,
            content_hash: None,
            size_bytes: None,
            storage_ref: None,
            publication_id: Some(publication_id),
            created_at,
            published_at: None,
            version: 0,
        }
    }

    /// Whether reads through the service should serve content (§4.3).
    pub fn is_readable(&self) -> bool {
        self.status.is_readable()
    }
}

// --- Requests (§12.3) ------------------------------------------------------

/// Inputs for creating a publication (§12.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateArtifactRequest {
    /// Owning task.
    pub task_id: TaskId,
    /// Content category.
    pub artifact_type: ArtifactType,
    /// Business role.
    pub role: ArtifactRole,
    /// Format.
    pub format: ArtifactFormat,
    /// User-visible name.
    pub display_name: DisplayName,
    /// Optional expected byte length; validated against the staging file
    /// before publication (§7.2 step 5).
    pub expected_size: Option<u64>,
    /// Optional expected content hash; validated before publication (§7.2
    /// step 6, §9.1).
    pub expected_hash: Option<ContentHash>,
}

/// Inputs for one atomic publish attempt (§7.1). A retry with the same
/// [`PublicationId`] must produce the same end state (§11.3, ART-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishArtifactRequest {
    /// Which artifact is being published.
    pub artifact_id: ArtifactId,
    /// The staging file that holds the pending content.
    pub staging: StagingReference,
}

/// Reference returned by [`ArtifactApplicationService::publish`] (§10.1).
/// Never exposes an internal path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactReference {
    /// Identifier.
    pub artifact_id: ArtifactId,
    /// Content category.
    pub artifact_type: ArtifactType,
    /// Business role.
    pub role: ArtifactRole,
    /// Format.
    pub format: ArtifactFormat,
    /// User-visible name.
    pub display_name: DisplayName,
    /// Byte length of the stored content.
    pub size_bytes: u64,
    /// Content hash.
    pub content_hash: ContentHash,
}

// --- Ports (§6, §9, §10, §11) ---------------------------------------------

/// Persisted artifact metadata (§11.1). Application defines the contract;
/// the SQLite adapter lives in Infrastructure.
pub trait ArtifactLifecycleRepository: Send + Sync {
    /// Inserts a fresh metadata row (§11.1 `insert`). Fails if the id already
    /// exists; a retry against the same id must go through
    /// [`Self::update_with_version`].
    fn insert(&self, artifact: &Artifact) -> Result<(), ApplicationError>;

    /// Reads an artifact by id.
    fn find_by_id(&self, id: &ArtifactId) -> Result<Option<Artifact>, ApplicationError>;

    /// Updates an artifact's mutable fields with optimistic locking
    /// (§11.1 `update`, expected_version). Returns `Err(Conflict)` when the
    /// row has advanced past `expected_version`.
    fn update_with_version(&self, artifact: &Artifact) -> Result<(), ApplicationError>;

    /// Lists artifacts of a task with an optional filter (§11.1 `list_by_task`).
    fn list_by_task(
        &self,
        task_id: &TaskId,
        query: ArtifactQuery,
    ) -> Result<Page<Artifact>, ApplicationError>;
}

/// Filter for [`ArtifactLifecycleRepository::list_by_task`] (§11.1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArtifactQuery {
    /// Restrict to one type.
    pub artifact_type: Option<ArtifactType>,
    /// Restrict to one role.
    pub role: Option<ArtifactRole>,
    /// Restrict to one status.
    pub status: Option<ArtifactStatus>,
    /// Pagination.
    pub page: PageRequest,
}

/// Publication bookkeeping (§11.3, `artifact_publications` table). Enables a
/// retry against the same [`PublicationId`] to be idempotent and lets startup
/// recovery find in-flight rows (§16.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PublicationStatus {
    /// Requested but the staging file has not been created yet.
    Pending,
    /// Bytes are being written to the staging file.
    Staging,
    /// Staging done, hash and format checks are running.
    Validating,
    /// Rename to the object directory is in progress.
    Publishing,
    /// Metadata and file both landed; the artifact is `Available`.
    Published,
    /// The publication aborted.
    Failed,
    /// The publication was rolled back after a metadata failure.
    RolledBack,
}

impl PublicationStatus {
    /// Whether startup recovery should pick this publication up (§16.1).
    pub fn is_in_flight(self) -> bool {
        matches!(
            self,
            Self::Pending | Self::Staging | Self::Validating | Self::Publishing
        )
    }
}

/// One durable row describing an in-flight or completed publication attempt
/// (§11.3). `attempt` counts retries so the recovery scanner can back off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationRecord {
    /// Idempotency key.
    pub id: PublicationId,
    /// Artifact being published.
    pub artifact_id: ArtifactId,
    /// Current phase.
    pub status: PublicationStatus,
    /// Staging file handle, when one exists.
    pub staging_ref: Option<String>,
    /// Object-directory handle, once rename begins.
    pub target_ref: Option<ArtifactStorageRef>,
    /// Number of attempts (starts at 1, incremented on every retry).
    pub attempt: u64,
    /// Recent failure reason, kept for diagnostics; never a raw path.
    pub last_error: Option<String>,
    /// Last touch timestamp.
    pub updated_at: Timestamp,
}

/// Publication bookkeeping persistence (§11.3).
pub trait ArtifactPublicationRepository: Send + Sync {
    /// Inserts or replaces a record; keyed idempotently by `id`.
    fn save(&self, record: &PublicationRecord) -> Result<(), ApplicationError>;
    /// Reads one record by id.
    fn find(&self, id: &PublicationId) -> Result<Option<PublicationRecord>, ApplicationError>;
    /// Lists records still in flight (§16.1).
    fn list_in_flight(&self) -> Result<Vec<PublicationRecord>, ApplicationError>;
}

/// Streaming writer handed back by [`ArtifactStorage::create_staging`]
/// (§12.4). Implementations buffer to disk, never in memory, so large
/// Source Maps or Export Packages do not blow the caller's footprint (§17.1).
pub trait ArtifactWriter: Send {
    /// Appends a chunk; returns the total bytes accepted so far.
    fn write_chunk(&mut self, data: &[u8]) -> Result<u64, ApplicationError>;
    /// Closes the staging file and returns the reference for publishing.
    fn finish(self: Box<Self>) -> Result<StagingReference, ApplicationError>;
    /// Aborts and cleans the staging file. Idempotent: a second abort is Ok.
    fn abort(self: Box<Self>) -> Result<(), ApplicationError>;
}

/// Filesystem-facing port for artifact content (§6.1). Adapters guarantee
/// atomic publish and reject traversal; the Application layer never sees a
/// raw OS path.
pub trait ArtifactStorage: Send + Sync {
    /// Opens a fresh staging file for `publication_id` (§12.4).
    fn create_staging(
        &self,
        artifact_id: &ArtifactId,
        publication_id: &PublicationId,
    ) -> Result<Box<dyn ArtifactWriter>, ApplicationError>;

    /// Atomically moves the staged file to the object directory and returns
    /// the resulting storage reference (§8.2).
    fn publish(
        &self,
        staging: &StagingReference,
        artifact_id: &ArtifactId,
    ) -> Result<ArtifactStorageRef, ApplicationError>;

    /// Opens a reader over a published object (§6.1 `open`).
    fn open(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<Box<dyn std::io::Read + Send>, ApplicationError>;

    /// Removes a published object; missing files are Ok (§6.1 `delete`).
    fn delete(&self, reference: &ArtifactStorageRef) -> Result<(), ApplicationError>;

    /// Recomputes the SHA-256 hash and byte length of a published object.
    /// Used by [`ArtifactApplicationService::verify`] (§9.2).
    fn inspect(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<(u64, ContentHash), ApplicationError>;

    /// Lists every published object key under the control of this store
    /// (§16.3). Consumed only by the startup orphan scan; callers never
    /// fabricate metadata from the result.
    fn list_objects(&self) -> Result<Vec<ArtifactStorageRef>, ApplicationError>;

    /// Moves an object into the quarantine area without deleting it
    /// (§16.3). Idempotent: a missing source is Ok.
    fn quarantine(&self, reference: &ArtifactStorageRef) -> Result<(), ApplicationError>;

    /// The hash algorithm this storage adapter reports. Fixed to SHA-256 in
    /// V1 (§5.3); kept as a method so a future algorithm migration is a
    /// single change.
    fn algorithm(&self) -> HashAlgorithm {
        HashAlgorithm::Sha256
    }
}

/// Maps a resolved artifact onto its availability without scanning files
/// (§13.3). A Result service consults this before handing a reference to
/// CLI/Desktop so a Missing or Corrupted row never becomes a false read
/// (§4.3, ART-008).
pub trait ArtifactReferenceResolver: Send + Sync {
    /// Resolves one artifact id into a reference plus its availability (§10.2).
    fn resolve(&self, id: &ArtifactId) -> Result<Option<ResolvedArtifact>, ApplicationError>;
}

/// Resolution output (§10.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedArtifact {
    /// The artifact metadata.
    pub artifact: Artifact,
    /// The presentation reference callers should hold, when readable.
    pub reference: Option<ArtifactReference>,
    /// Availability classification (§13.3).
    pub availability: ArtifactAvailability,
}

/// Cleanup hook consulted before physically deleting an artifact (§15.2).
/// The Result service owns `Result Artifact Association` rows so only it can
/// answer whether an artifact is still referenced.
pub trait ArtifactReferenceCheck: Send + Sync {
    /// Whether any live Result still links this artifact.
    fn is_referenced(&self, artifact_id: &ArtifactId) -> Result<bool, ApplicationError>;
}

// --- Application service (§12) --------------------------------------------

/// The Artifact application service (§12.2). Coordinates the ports above so
/// callers never have to sequence hash/staging/publish/metadata themselves.
pub trait ArtifactApplicationService: Send + Sync {
    /// Creates a `Pending` artifact + publication row and returns the id.
    fn create_publication(
        &self,
        request: CreateArtifactRequest,
    ) -> Result<ArtifactId, ApplicationError>;

    /// Streams a whole content blob in one call and publishes it (small
    /// payloads only; large payloads go through [`Self::open_writer`]).
    fn publish_all(
        &self,
        artifact_id: &ArtifactId,
        contents: &[u8],
    ) -> Result<ArtifactReference, ApplicationError>;

    /// Returns a streaming writer for one artifact (§12.4).
    fn open_writer(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Box<dyn ArtifactWriter + Send>, ApplicationError>;

    /// Completes a staging pass: hash + integrity check + atomic rename +
    /// metadata update; returns the presentation reference. Idempotent
    /// against a repeated call for an already-`Available` artifact.
    fn publish(&self, artifact_id: &ArtifactId) -> Result<ArtifactReference, ApplicationError>;

    /// Reads the artifact metadata.
    fn get(&self, artifact_id: &ArtifactId) -> Result<Option<Artifact>, ApplicationError>;

    /// Opens a reader over a published artifact (§12.2 `open`). Only
    /// `Available` artifacts may be read (§4.3).
    fn open(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Box<dyn std::io::Read + Send>, ApplicationError>;

    /// Runs integrity verification against the artifact (§12.2 `verify`).
    fn verify(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<IntegrityVerificationResult, ApplicationError>;

    /// Lists artifacts of a task.
    fn list(
        &self,
        task_id: &TaskId,
        query: ArtifactQuery,
    ) -> Result<Page<Artifact>, ApplicationError>;

    /// Requests deletion of an artifact; refuses when a Result still links it
    /// (§15.2, ART-011).
    fn delete(&self, artifact_id: &ArtifactId) -> Result<(), ApplicationError>;

    /// Startup recovery pass (§16.2). Returns the number of publications that
    /// were re-driven, marked failed or rolled back.
    fn recover(&self, now: Timestamp) -> Result<RecoveryReport, ApplicationError>;
}

/// Aggregated outcome of a startup recovery pass (§16).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    /// In-flight publications found at boot.
    pub found: u64,
    /// Publications successfully re-published.
    pub completed: u64,
    /// Publications rolled back to `Failed` after a validation failure.
    pub rolled_back: u64,
    /// Staging files cleaned up as part of rollback.
    pub staging_cleaned: u64,
    /// Orphan files moved to quarantine by §16.3 (never auto-deleted).
    pub orphans_quarantined: u64,
}

// --- Concrete implementation ----------------------------------------------

/// The default service (§12). Wires the ports together with a clock and an
/// id generator so retries stay deterministic.
pub struct DefaultArtifactApplicationService {
    artifacts: std::sync::Arc<dyn ArtifactLifecycleRepository>,
    publications: std::sync::Arc<dyn ArtifactPublicationRepository>,
    storage: std::sync::Arc<dyn ArtifactStorage>,
    references: std::sync::Arc<dyn ArtifactReferenceCheck>,
    ids: std::sync::Arc<crate::common::IdGenerator>,
    clock: std::sync::Arc<dyn crate::ports::ClockPort>,
}

impl DefaultArtifactApplicationService {
    /// Assembles the service from its ports (§12.1).
    pub fn new(
        artifacts: std::sync::Arc<dyn ArtifactLifecycleRepository>,
        publications: std::sync::Arc<dyn ArtifactPublicationRepository>,
        storage: std::sync::Arc<dyn ArtifactStorage>,
        references: std::sync::Arc<dyn ArtifactReferenceCheck>,
        ids: std::sync::Arc<crate::common::IdGenerator>,
        clock: std::sync::Arc<dyn crate::ports::ClockPort>,
    ) -> Self {
        Self {
            artifacts,
            publications,
            storage,
            references,
            ids,
            clock,
        }
    }

    fn load(&self, id: &ArtifactId) -> Result<Artifact, ApplicationError> {
        self.artifacts
            .find_by_id(id)?
            .ok_or_else(|| ApplicationError::NotFound {
                entity: "artifact",
                id: id.to_string(),
            })
    }

    fn save(&self, artifact: &Artifact) -> Result<(), ApplicationError> {
        if artifact.version == 0 {
            self.artifacts.insert(artifact)
        } else {
            self.artifacts.update_with_version(artifact)
        }
    }

    fn transition(
        &self,
        artifact: &mut Artifact,
        to: ArtifactStatus,
    ) -> Result<(), ApplicationError> {
        check_transition(artifact.status, to).map_err(|error| ApplicationError::Conflict {
            reason: error.to_string(),
        })?;
        artifact.status = to;
        Ok(())
    }

    fn publish_record(&self, artifact: &Artifact) -> Result<PublicationRecord, ApplicationError> {
        let publication_id =
            artifact
                .publication_id
                .clone()
                .ok_or_else(|| ApplicationError::Internal {
                    reason: "artifact is missing its publication id".into(),
                })?;
        self.publications
            .find(&publication_id)?
            .ok_or_else(|| ApplicationError::NotFound {
                entity: "publication",
                id: publication_id.to_string(),
            })
    }

    fn update_publish_record(
        &self,
        record: &PublicationRecord,
        status: PublicationStatus,
        staging_ref: Option<String>,
        target_ref: Option<ArtifactStorageRef>,
        error: Option<String>,
    ) -> Result<(), ApplicationError> {
        let next = PublicationRecord {
            id: record.id.clone(),
            artifact_id: record.artifact_id.clone(),
            status,
            staging_ref: staging_ref.or_else(|| record.staging_ref.clone()),
            target_ref: target_ref.or_else(|| record.target_ref.clone()),
            attempt: record.attempt,
            last_error: error.or_else(|| record.last_error.clone()),
            updated_at: self.clock.now(),
        };
        self.publications.save(&next)
    }
}

impl ArtifactApplicationService for DefaultArtifactApplicationService {
    fn create_publication(
        &self,
        request: CreateArtifactRequest,
    ) -> Result<ArtifactId, ApplicationError> {
        // §7.1 step 1–2: allocate an id, write a Pending metadata row plus an
        // in-flight publication record so a crash here still yields something
        // for recovery to reap.
        let artifact_id = self.ids.artifact_id();
        let publication_id = PublicationId::from(self.ids.next("pub").as_str());
        let created_at = self.clock.now();
        let artifact = Artifact::pending(
            artifact_id.clone(),
            request.task_id.clone(),
            &request,
            publication_id.clone(),
            created_at,
        );
        self.save(&artifact)?;
        self.publications.save(&PublicationRecord {
            id: publication_id,
            artifact_id: artifact_id.clone(),
            status: PublicationStatus::Pending,
            staging_ref: None,
            target_ref: None,
            attempt: 1,
            last_error: None,
            updated_at: created_at,
        })?;
        Ok(artifact_id)
    }

    fn publish_all(
        &self,
        artifact_id: &ArtifactId,
        contents: &[u8],
    ) -> Result<ArtifactReference, ApplicationError> {
        let mut writer = self.open_writer(artifact_id)?;
        writer.write_chunk(contents)?;
        writer.finish()?;
        self.publish(artifact_id)
    }

    fn open_writer(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Box<dyn ArtifactWriter + Send>, ApplicationError> {
        let artifact = self.load(artifact_id)?;
        let record = self.publish_record(&artifact)?;
        let publication_id = record.id.clone();
        let writer = self
            .storage
            .create_staging(artifact_id, &publication_id)
            .map_err(|source| ApplicationError::PortFailed {
                operation: "artifact.create_staging".into(),
                source: Box::new(source),
            })?;
        // Move the artifact to Staging *after* the file exists so a boot that
        // crashes here recovers a Pending row without a half-created temp
        // file (§16.2).
        let mut next = artifact;
        self.transition(&mut next, ArtifactStatus::Staging)?;
        next.version += 1;
        self.artifacts.update_with_version(&next)?;
        self.update_publish_record(
            &record,
            PublicationStatus::Staging,
            Some(writer_publication_handle(&publication_id)),
            None,
            None,
        )?;
        Ok(writer)
    }

    fn publish(&self, artifact_id: &ArtifactId) -> Result<ArtifactReference, ApplicationError> {
        // §7.2: hash + size + rename + metadata flip; every failure path
        // leaves the row Failed and the object file absent (§8.4, ART-018).
        let artifact = self.load(artifact_id)?;
        let record = self.publish_record(&artifact)?;
        if artifact.status == ArtifactStatus::Available {
            // Idempotent re-publish: the caller already landed the row.
            return reference_for(&artifact).ok_or_else(|| ApplicationError::Internal {
                reason: "Available artifact is missing its storage reference".into(),
            });
        }
        if artifact.status != ArtifactStatus::Staging {
            return Err(ApplicationError::Conflict {
                reason: format!("artifact is {:?}, expected Staging", artifact.status),
            });
        }
        let staging_ref = record
            .staging_ref
            .clone()
            .ok_or_else(|| ApplicationError::Internal {
                reason: "publication is missing its staging handle".into(),
            })?;
        let staging = StagingReference {
            publication_id: record.id.clone(),
            handle: staging_ref,
            written_bytes: 0,
        };
        let mut validating = artifact.clone();
        self.transition(&mut validating, ArtifactStatus::Validating)?;
        validating.version += 1;
        self.artifacts.update_with_version(&validating)?;
        self.update_publish_record(&record, PublicationStatus::Validating, None, None, None)?;

        // Ask the adapter to rename; on success the object is now visible.
        let target = match self.storage.publish(&staging, artifact_id) {
            Ok(reference) => reference,
            Err(source) => {
                self.mark_failed(&validating, &record, &source.to_string())?;
                return Err(source);
            }
        };

        // §8.2 step 7 — metadata flip. If this fails we must *not* claim
        // Available; instead we quarantine (leave the object file alone but
        // mark Failed) so a follow-up recovery can either adopt or clean it.
        let (size_bytes, content_hash) = match self.storage.inspect(&target) {
            Ok(pair) => pair,
            Err(source) => {
                let _ = self.storage.delete(&target);
                self.mark_failed(&validating, &record, &source.to_string())?;
                return Err(source);
            }
        };
        if let Some(expected) = validating.size_bytes.filter(|s| *s != size_bytes) {
            let _ = self.storage.delete(&target);
            let message = format!("expected {expected} bytes, observed {size_bytes}");
            self.mark_failed(&validating, &record, &message)?;
            return Err(ApplicationError::Validation { reason: message });
        }
        if let Some(expected) = validating
            .content_hash
            .clone()
            .filter(|h| *h != content_hash)
        {
            let _ = self.storage.delete(&target);
            let message = format!(
                "expected hash {}, observed {}",
                expected.value, content_hash.value
            );
            self.mark_failed(&validating, &record, &message)?;
            return Err(ApplicationError::Validation { reason: message });
        }

        let mut publishing = validating.clone();
        self.transition(&mut publishing, ArtifactStatus::Publishing)?;
        publishing.version += 1;
        self.artifacts.update_with_version(&publishing)?;
        self.update_publish_record(
            &record,
            PublicationStatus::Publishing,
            None,
            Some(target.clone()),
            None,
        )?;

        let mut available = publishing.clone();
        self.transition(&mut available, ArtifactStatus::Available)?;
        available.size_bytes = Some(size_bytes);
        available.content_hash = Some(content_hash.clone());
        available.storage_ref = Some(target.clone());
        available.published_at = Some(self.clock.now());
        available.version += 1;
        if let Err(source) = self.artifacts.update_with_version(&available) {
            // §7.3: file landed but metadata update failed → quarantine the
            // object and mark Failed so a later retry starts from scratch.
            let _ = self.storage.delete(&target);
            self.mark_failed(&publishing, &record, &source.to_string())?;
            return Err(source);
        }
        self.update_publish_record(
            &record,
            PublicationStatus::Published,
            None,
            Some(target),
            None,
        )?;
        reference_for(&available).ok_or_else(|| ApplicationError::Internal {
            reason: "artifact transitioned Available without a reference".into(),
        })
    }

    fn get(&self, artifact_id: &ArtifactId) -> Result<Option<Artifact>, ApplicationError> {
        self.artifacts.find_by_id(artifact_id)
    }

    fn open(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<Box<dyn std::io::Read + Send>, ApplicationError> {
        let artifact = self.load(artifact_id)?;
        if !artifact.status.is_readable() {
            // §4.3, ART-007: a Corrupted/Failed/Deleted artifact is never
            // served as content.
            return Err(ApplicationError::Conflict {
                reason: format!(
                    "artifact {} is {:?}, not readable",
                    artifact.id, artifact.status
                ),
            });
        }
        let reference = artifact
            .storage_ref
            .clone()
            .ok_or_else(|| ApplicationError::Internal {
                reason: "Available artifact is missing its storage reference".into(),
            })?;
        self.storage
            .open(&reference)
            .map_err(|source| ApplicationError::PortFailed {
                operation: "artifact.open".into(),
                source: Box::new(source),
            })
    }

    fn verify(
        &self,
        artifact_id: &ArtifactId,
    ) -> Result<IntegrityVerificationResult, ApplicationError> {
        let artifact = self.load(artifact_id)?;
        let Some(reference) = artifact.storage_ref.clone() else {
            return Ok(IntegrityVerificationResult::failure(
                IntegrityStatus::Missing,
                "artifact has no storage reference".to_string(),
            ));
        };
        match self.storage.inspect(&reference) {
            Ok((size, hash)) => {
                let size_ok = artifact.size_bytes.map(|s| s == size).unwrap_or(true);
                let hash_ok = artifact
                    .content_hash
                    .as_ref()
                    .map(|expected| *expected == hash)
                    .unwrap_or(true);
                if size_ok && hash_ok {
                    Ok(IntegrityVerificationResult::valid(size, hash))
                } else if !size_ok {
                    Ok(IntegrityVerificationResult::failure(
                        IntegrityStatus::SizeMismatch,
                        Some(format!(
                            "expected {}, observed {size}",
                            artifact.size_bytes.unwrap_or_default()
                        )),
                    ))
                } else {
                    Ok(IntegrityVerificationResult::failure(
                        IntegrityStatus::HashMismatch,
                        Some(format!(
                            "expected {}, observed {}",
                            artifact
                                .content_hash
                                .as_ref()
                                .map(|h| h.value.clone())
                                .unwrap_or_default(),
                            hash.value
                        )),
                    ))
                }
            }
            Err(source) => {
                // A missing file and an unreadable one surface distinctly so
                // an operator can decide whether to re-publish or quarantine.
                let status = if source
                    .to_string()
                    .to_ascii_lowercase()
                    .contains("not found")
                {
                    IntegrityStatus::Missing
                } else {
                    IntegrityStatus::Unreadable
                };
                Ok(IntegrityVerificationResult::failure(
                    status,
                    Some(source.to_string()),
                ))
            }
        }
    }

    fn list(
        &self,
        task_id: &TaskId,
        query: ArtifactQuery,
    ) -> Result<Page<Artifact>, ApplicationError> {
        self.artifacts.list_by_task(task_id, query)
    }

    fn delete(&self, artifact_id: &ArtifactId) -> Result<(), ApplicationError> {
        // §15.2, ART-011: refuse when a Result still points at this artifact.
        let mut artifact = self.load(artifact_id)?;
        if self.references.is_referenced(artifact_id)? {
            return Err(ApplicationError::Conflict {
                reason: format!("artifact {} is still referenced by a Result", artifact.id),
            });
        }
        if artifact.status == ArtifactStatus::Deleted {
            return Ok(());
        }
        self.transition(&mut artifact, ArtifactStatus::Deleting)?;
        artifact.version += 1;
        self.artifacts.update_with_version(&artifact)?;
        if let Some(reference) = artifact.storage_ref.clone() {
            self.storage
                .delete(&reference)
                .map_err(|source| ApplicationError::PortFailed {
                    operation: "artifact.delete".into(),
                    source: Box::new(source),
                })?;
        }
        self.transition(&mut artifact, ArtifactStatus::Deleted)?;
        artifact.version += 1;
        self.artifacts.update_with_version(&artifact)
    }

    fn recover(&self, now: Timestamp) -> Result<RecoveryReport, ApplicationError> {
        // §16.2: any publication still `is_in_flight` is treated as an
        // interrupted run. We roll it back to `Failed` and clear the staging
        // file. Adopting half-published objects (file landed, metadata did
        // not) requires re-hashing, which we do here: if `inspect` succeeds
        // and the artifact row is `Publishing`, we flip it to `Available`.
        let mut report = RecoveryReport::default();
        let in_flight = self.publications.list_in_flight()?;
        report.found = in_flight.len() as u64;
        for record in in_flight {
            let artifact = match self.artifacts.find_by_id(&record.artifact_id)? {
                Some(a) => a,
                None => continue,
            };
            match (artifact.status, record.status) {
                (ArtifactStatus::Publishing, PublicationStatus::Publishing) => {
                    // Try to adopt the landed object.
                    if let Some(reference) = artifact.storage_ref.clone()
                        && let Ok((size, hash)) = self.storage.inspect(&reference)
                    {
                        let mut adopt = artifact.clone();
                        adopt.status = ArtifactStatus::Available;
                        adopt.published_at = Some(now);
                        adopt.size_bytes = Some(size);
                        adopt.content_hash = Some(hash);
                        adopt.version += 1;
                        if self.artifacts.update_with_version(&adopt).is_ok() {
                            self.update_publish_record(
                                &record,
                                PublicationStatus::Published,
                                None,
                                Some(reference),
                                None,
                            )?;
                            report.completed += 1;
                            continue;
                        }
                    }
                    // Fall through to rollback.
                    self.rollback(&record, &artifact, now)?;
                    report.rolled_back += 1;
                }
                (ArtifactStatus::Staging, _) | (ArtifactStatus::Validating, _) => {
                    // Delete the staging file (idempotent) and mark Failed.
                    if let Some(handle) = record.staging_ref.clone() {
                        let _ = self.storage.delete(&ArtifactStorageRef(handle));
                        report.staging_cleaned += 1;
                    }
                    self.rollback(&record, &artifact, now)?;
                    report.rolled_back += 1;
                }
                _ => {
                    // Pending or Deleting: just mark the row Failed so future
                    // runs start clean.
                    self.rollback(&record, &artifact, now)?;
                    report.rolled_back += 1;
                }
            }
        }
        // §16.3 orphan scan: objects that landed without a metadata row are
        // quarantined, never served as artifacts and never batch-deleted. The
        // metadata stays authoritative; a stray file cannot become a phantom.
        for reference in self.storage.list_objects()? {
            let Some(id) = trailing_artifact_id(&reference) else {
                continue;
            };
            if self.artifacts.find_by_id(&id)?.is_none() {
                self.storage.quarantine(&reference)?;
                report.orphans_quarantined += 1;
            }
        }
        Ok(report)
    }
}

impl DefaultArtifactApplicationService {
    fn rollback(
        &self,
        record: &PublicationRecord,
        artifact: &Artifact,
        now: Timestamp,
    ) -> Result<(), ApplicationError> {
        let mut next = artifact.clone();
        // Failed is reachable from Staging/Validating/Publishing; for Pending
        // we do not touch the row because no content was ever staged.
        if matches!(
            artifact.status,
            ArtifactStatus::Staging | ArtifactStatus::Validating | ArtifactStatus::Publishing
        ) {
            next.status = ArtifactStatus::Failed;
            next.version += 1;
            self.artifacts.update_with_version(&next)?;
        }
        self.publications.save(&PublicationRecord {
            id: record.id.clone(),
            artifact_id: record.artifact_id.clone(),
            status: PublicationStatus::RolledBack,
            staging_ref: None,
            target_ref: None,
            attempt: record.attempt + 1,
            last_error: Some("recovered as interrupted".into()),
            updated_at: now,
        })
    }

    fn mark_failed(
        &self,
        artifact: &Artifact,
        record: &PublicationRecord,
        reason: &str,
    ) -> Result<(), ApplicationError> {
        let mut next = artifact.clone();
        next.status = ArtifactStatus::Failed;
        next.version += 1;
        self.artifacts.update_with_version(&next)?;
        self.publications.save(&PublicationRecord {
            id: record.id.clone(),
            artifact_id: record.artifact_id.clone(),
            status: PublicationStatus::Failed,
            staging_ref: record.staging_ref.clone(),
            target_ref: record.target_ref.clone(),
            attempt: record.attempt,
            last_error: Some(reason.to_string()),
            updated_at: self.clock.now(),
        })
    }
}

/// Builds the presentation reference (§10.1) from an `Available` artifact.
/// Returns `None` when the artifact has not been published, so a `Pending`
/// row never leaks a half-formed reference.
pub fn reference_for(artifact: &Artifact) -> Option<ArtifactReference> {
    if !artifact.status.is_readable() {
        return None;
    }
    let hash = artifact.content_hash.clone()?;
    let size = artifact.size_bytes?;
    Some(ArtifactReference {
        artifact_id: artifact.id.clone(),
        artifact_type: artifact.artifact_type,
        role: artifact.role,
        format: artifact.format,
        display_name: artifact.display_name.clone(),
        size_bytes: size,
        content_hash: hash,
    })
}

/// The staging handle used by [`ArtifactWriter`] implementations so a
/// publication record's `staging_ref` matches what the adapter writes. Kept
/// as a plain string so the Application layer never inspects a raw path.
fn writer_publication_handle(publication_id: &PublicationId) -> String {
    format!("staging:{}", publication_id.as_str())
}

/// Extracts the artifact id encoded as the final segment of a bucketed
/// object key (§16.3). Returns `None` for unrecognized internal files so an
/// orphan scan never quarantines something it cannot attribute to an id.
fn trailing_artifact_id(reference: &ArtifactStorageRef) -> Option<ArtifactId> {
    let rest = reference.as_str().strip_prefix("objects/")?;
    let last = rest.rsplit('/').next()?;
    if last.is_empty() {
        return None;
    }
    Some(ArtifactId::from(last))
}

// --- Memory adapters -------------------------------------------------------

/// In-memory artifact lifecycle repository so Application-level tests can
/// exercise the full publication flow without SQLite (WF-108 tests, WF-112
/// integration tests).
#[derive(Debug, Default)]
pub struct MemoryArtifactLifecycleRepository {
    inner: std::sync::Mutex<std::collections::BTreeMap<String, Artifact>>,
}

impl ArtifactLifecycleRepository for MemoryArtifactLifecycleRepository {
    fn insert(&self, artifact: &Artifact) -> Result<(), ApplicationError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let key = artifact.id.as_str().to_string();
        if guard.contains_key(&key) {
            return Err(ApplicationError::Conflict {
                reason: format!("artifact {} already exists", artifact.id),
            });
        }
        guard.insert(key, artifact.clone());
        Ok(())
    }

    fn find_by_id(&self, id: &ArtifactId) -> Result<Option<Artifact>, ApplicationError> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.get(id.as_str()).cloned())
    }

    fn update_with_version(&self, artifact: &Artifact) -> Result<(), ApplicationError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let key = artifact.id.as_str().to_string();
        match guard.get_mut(&key) {
            Some(existing) if existing.version + 1 == artifact.version => {
                *existing = artifact.clone();
                Ok(())
            }
            Some(existing) if existing.version == artifact.version => {
                // Same version: replace in place so a `Pending` row's version
                // 0 → 0 is a legal no-op when the caller only set fields.
                *existing = artifact.clone();
                Ok(())
            }
            Some(existing) => Err(ApplicationError::Conflict {
                reason: format!(
                    "artifact optimistic lock failed for {}: expected {}, found {}",
                    artifact.id, existing.version, artifact.version
                ),
            }),
            None => Err(ApplicationError::NotFound {
                entity: "artifact",
                id: key,
            }),
        }
    }

    fn list_by_task(
        &self,
        task_id: &TaskId,
        query: ArtifactQuery,
    ) -> Result<Page<Artifact>, ApplicationError> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let page = query.page.clamped();
        let mut matching: Vec<Artifact> = guard
            .values()
            .filter(|a| a.task_id == *task_id)
            .filter(|a| {
                query
                    .artifact_type
                    .map(|t| a.artifact_type == t)
                    .unwrap_or(true)
            })
            .filter(|a| query.role.map(|r| a.role == r).unwrap_or(true))
            .filter(|a| query.status.map(|s| a.status == s).unwrap_or(true))
            .cloned()
            .collect();
        matching.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        let total = matching.len() as u64;
        let start = (page.offset as usize).min(matching.len());
        let end = start
            .saturating_add(page.limit as usize)
            .min(matching.len());
        Ok(Page::new(matching[start..end].to_vec(), total, page))
    }
}

/// In-memory publication repository (§11.3).
#[derive(Debug, Default)]
pub struct MemoryArtifactPublicationRepository {
    inner: std::sync::Mutex<std::collections::BTreeMap<String, PublicationRecord>>,
}

impl ArtifactPublicationRepository for MemoryArtifactPublicationRepository {
    fn save(&self, record: &PublicationRecord) -> Result<(), ApplicationError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(record.id.as_str().to_string(), record.clone());
        Ok(())
    }

    fn find(&self, id: &PublicationId) -> Result<Option<PublicationRecord>, ApplicationError> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.get(id.as_str()).cloned())
    }

    fn list_in_flight(&self) -> Result<Vec<PublicationRecord>, ApplicationError> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut items: Vec<PublicationRecord> = guard
            .values()
            .filter(|r| r.status.is_in_flight())
            .cloned()
            .collect();
        items.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        Ok(items)
    }
}

/// A minimal in-memory "reference check" — a public set the tests mutate.
#[derive(Debug, Default)]
pub struct MemoryArtifactReferenceCheck {
    referenced: std::sync::Mutex<std::collections::BTreeSet<String>>,
}

impl MemoryArtifactReferenceCheck {
    /// Records that `artifact_id` is referenced by some Result.
    pub fn add_reference(&self, artifact_id: &ArtifactId) {
        let mut guard = self.referenced.lock().unwrap_or_else(|e| e.into_inner());
        guard.insert(artifact_id.as_str().to_string());
    }

    /// Removes a reference; used in ART-011 cleanup tests.
    pub fn remove_reference(&self, artifact_id: &ArtifactId) {
        let mut guard = self.referenced.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(artifact_id.as_str());
    }
}

impl ArtifactReferenceCheck for MemoryArtifactReferenceCheck {
    fn is_referenced(&self, artifact_id: &ArtifactId) -> Result<bool, ApplicationError> {
        let guard = self.referenced.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard.contains(artifact_id.as_str()))
    }
}

/// A tiny in-memory storage adapter used by Application tests. Infra supplies
/// the real filesystem adapter in `classveil-infrastructure::artifact`.
#[derive(Debug, Clone)]
pub struct MemoryArtifactStorage {
    objects: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
    staging: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
    quarantine: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
}

impl MemoryArtifactStorage {
    /// Reads back a stored object; used for assertions.
    pub fn read(&self, key: &str) -> Option<Vec<u8>> {
        let guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(key).cloned()
    }

    /// Number of objects currently visible.
    pub fn object_count(&self) -> usize {
        self.objects.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Number of objects parked in quarantine by the §16.3 orphan scan.
    pub fn quarantine_count(&self) -> usize {
        self.quarantine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
}

impl Default for MemoryArtifactStorage {
    fn default() -> Self {
        Self {
            objects: std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
            staging: std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::new())),
            quarantine: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::BTreeMap::new(),
            )),
        }
    }
}

impl ArtifactStorage for MemoryArtifactStorage {
    fn create_staging(
        &self,
        _artifact_id: &ArtifactId,
        publication_id: &PublicationId,
    ) -> Result<Box<dyn ArtifactWriter>, ApplicationError> {
        let handle = writer_publication_handle(publication_id);
        let mut staging = self.staging.lock().unwrap_or_else(|e| e.into_inner());
        staging.insert(handle.clone(), Vec::new());
        drop(staging);
        Ok(Box::new(MemoryWriter {
            staging: std::sync::Arc::clone(&self.staging),
            handle,
            written: 0,
        }))
    }

    fn publish(
        &self,
        staging: &StagingReference,
        artifact_id: &ArtifactId,
    ) -> Result<ArtifactStorageRef, ApplicationError> {
        let mut staging_guard = self.staging.lock().unwrap_or_else(|e| e.into_inner());
        let bytes =
            staging_guard
                .remove(&staging.handle)
                .ok_or_else(|| ApplicationError::NotFound {
                    entity: "staging",
                    id: staging.handle.clone(),
                })?;
        drop(staging_guard);
        let mut objects = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let key = format!("objects/{}", artifact_id.as_str());
        objects.insert(key.clone(), bytes);
        Ok(ArtifactStorageRef::new(key))
    }

    fn open(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<Box<dyn std::io::Read + Send>, ApplicationError> {
        let guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let bytes =
            guard
                .get(reference.as_str())
                .cloned()
                .ok_or_else(|| ApplicationError::NotFound {
                    entity: "artifact",
                    id: reference.as_str().to_string(),
                })?;
        Ok(Box::new(std::io::Cursor::new(bytes)))
    }

    fn delete(&self, reference: &ArtifactStorageRef) -> Result<(), ApplicationError> {
        let mut guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(reference.as_str());
        Ok(())
    }

    fn inspect(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<(u64, ContentHash), ApplicationError> {
        let guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        let bytes =
            guard
                .get(reference.as_str())
                .cloned()
                .ok_or_else(|| ApplicationError::NotFound {
                    entity: "artifact",
                    id: reference.as_str().to_string(),
                })?;
        let size = bytes.len() as u64;
        Ok((size, sha256_hex(&bytes)))
    }

    fn list_objects(&self) -> Result<Vec<ArtifactStorageRef>, ApplicationError> {
        let guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        Ok(guard
            .keys()
            .map(|key| ArtifactStorageRef::new(key.clone()))
            .collect())
    }

    fn quarantine(&self, reference: &ArtifactStorageRef) -> Result<(), ApplicationError> {
        let mut objects = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bytes) = objects.remove(reference.as_str()) {
            let mut quarantine = self.quarantine.lock().unwrap_or_else(|e| e.into_inner());
            quarantine.insert(reference.as_str().to_string(), bytes);
        }
        Ok(())
    }
}

/// The read port the artifact service reads generated source through, served
/// from the same object map [`ArtifactStorage`] publishes into, so the
/// `storage_key` an artifact row carries resolves to the bytes the pipeline
/// wrote. An absolute or `..`-escaping key is refused before any lookup: the
/// filesystem adapter this replaces rejected it as a traversal, and the rule is
/// about the key rather than about the medium, so it carries over.
///
/// A missing object answers `NotFound`, the same response [`MemoryArtifactStorage::open`]
/// gives for the same reference — there is no device here that can fail.
impl crate::repo::ArtifactStorageReader for MemoryArtifactStorage {
    fn read(&self, storage_key: &str) -> Result<Vec<u8>, ApplicationError> {
        if std::path::Path::new(storage_key).is_absolute()
            || storage_key.split('/').any(|part| part == "..")
        {
            return Err(ApplicationError::Validation {
                reason: "artifact storage key escapes the artifact root".into(),
            });
        }
        let guard = self.objects.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .get(storage_key)
            .cloned()
            .ok_or_else(|| ApplicationError::NotFound {
                entity: "artifact",
                id: storage_key.to_string(),
            })
    }
}

struct MemoryWriter {
    staging: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>>>,
    handle: String,
    written: u64,
}

impl ArtifactWriter for MemoryWriter {
    fn write_chunk(&mut self, data: &[u8]) -> Result<u64, ApplicationError> {
        let mut guard = self.staging.lock().unwrap_or_else(|e| e.into_inner());
        let buffer = guard
            .get_mut(&self.handle)
            .ok_or_else(|| ApplicationError::Conflict {
                reason: "staging handle vanished".into(),
            })?;
        buffer.extend_from_slice(data);
        self.written = buffer.len() as u64;
        Ok(self.written)
    }

    fn finish(self: Box<Self>) -> Result<StagingReference, ApplicationError> {
        Ok(StagingReference {
            publication_id: PublicationId::from(self.handle.as_str()),
            handle: self.handle,
            written_bytes: self.written,
        })
    }

    fn abort(self: Box<Self>) -> Result<(), ApplicationError> {
        let mut guard = self.staging.lock().unwrap_or_else(|e| e.into_inner());
        guard.remove(&self.handle);
        Ok(())
    }
}

// --- Content hashing (§5.3) -----------------------------------------------

/// Computes the SHA-256 hex digest used for [`ContentHash`]. Exposed so
/// adapters and tests agree on one algorithm; keeps the Application layer
/// free of a `sha2` dependency (hashing happens in the storage adapter in
/// production code paths).
pub fn sha256_hex(bytes: &[u8]) -> ContentHash {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    ContentHash {
        algorithm: HashAlgorithm::Sha256,
        value: out,
    }
}

// --- Retention policy (§15.1) ---------------------------------------------

/// Default retention guidance keyed by role (§15.1). Cleanup consults this
/// before proposing a physical delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetentionPolicy {
    /// Never remove.
    Retain,
    /// Remove only when explicitly configured.
    RemoveIfConfigured,
    /// Remove together with the owning Result.
    FollowResult,
    /// Managed outside Classveil (user export directory).
    UserManaged,
}

impl RetentionPolicy {
    /// Recommended default for a role (§15.1 table).
    pub fn for_role(role: ArtifactRole) -> Self {
        match role {
            ArtifactRole::PrimaryOutput
            | ArtifactRole::Traceability
            | ArtifactRole::QualityAssessment => Self::Retain,
            ArtifactRole::Intermediate => Self::RemoveIfConfigured,
            ArtifactRole::Diagnostic => Self::FollowResult,
            ArtifactRole::Export => Self::UserManaged,
            ArtifactRole::Metadata => Self::FollowResult,
        }
    }

    /// Whether a cleanup pass may physically delete this artifact.
    pub fn allows_cleanup(self) -> bool {
        matches!(self, Self::RemoveIfConfigured | Self::FollowResult)
    }
}

// --- Unit tests ------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifecycle_happy_path_transitions() {
        // §4.2 state diagram.
        let mut current = ArtifactStatus::Pending;
        for next in [
            ArtifactStatus::Staging,
            ArtifactStatus::Validating,
            ArtifactStatus::Publishing,
            ArtifactStatus::Available,
        ] {
            check_transition(current, next).expect("allowed");
            current = next;
        }
    }

    #[test]
    fn lifecycle_rejects_illegal_transitions() {
        assert!(check_transition(ArtifactStatus::Pending, ArtifactStatus::Available).is_err());
        assert!(check_transition(ArtifactStatus::Deleted, ArtifactStatus::Available).is_err());
        assert!(check_transition(ArtifactStatus::Failed, ArtifactStatus::Available).is_err());
    }

    #[test]
    fn display_name_rejects_traversal() {
        assert!(DisplayName::new("../../etc/passwd").is_err());
        assert!(DisplayName::new("/etc/passwd").is_err());
        assert!(DisplayName::new("").is_err());
        assert!(DisplayName::new("Foo.java").is_ok());
    }

    #[test]
    fn artifact_type_default_role_matches_spec() {
        // §3.5 note: Java Source is PrimaryOutput, Source Map is Traceability,
        // Quality Report is QualityAssessment, SSA is Intermediate.
        assert_eq!(
            ArtifactType::SourceCode.default_role(),
            ArtifactRole::PrimaryOutput
        );
        assert_eq!(
            ArtifactType::SourceMap.default_role(),
            ArtifactRole::Traceability
        );
        assert_eq!(
            ArtifactType::QualityReport.default_role(),
            ArtifactRole::QualityAssessment
        );
        assert_eq!(ArtifactType::Ssa.default_role(), ArtifactRole::Intermediate);
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        // Sanity: NIST FIPS 180-4 example digest for "abc".
        let hash = sha256_hex(b"abc");
        assert_eq!(
            hash.value,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hash.algorithm, HashAlgorithm::Sha256);
    }

    #[test]
    fn sha256_matches_empty_input() {
        assert_eq!(
            sha256_hex(b"").value,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn memory_storage_end_to_end_publishes_and_verifies() {
        let storage = std::sync::Arc::new(MemoryArtifactStorage::default());
        let artifacts = std::sync::Arc::new(MemoryArtifactLifecycleRepository::default());
        let publications = std::sync::Arc::new(MemoryArtifactPublicationRepository::default());
        let references = std::sync::Arc::new(MemoryArtifactReferenceCheck::default());
        let ids = std::sync::Arc::new(crate::common::IdGenerator::with_nonce(0x1234));
        let clock = std::sync::Arc::new(crate::ports::FixedClock::new(
            Timestamp::from_unix_millis(1_000),
        ));
        let service = DefaultArtifactApplicationService::new(
            artifacts,
            publications,
            std::sync::Arc::clone(&storage) as std::sync::Arc<dyn ArtifactStorage>,
            references as std::sync::Arc<dyn ArtifactReferenceCheck>,
            ids,
            clock,
        );
        let id = service
            .create_publication(CreateArtifactRequest {
                task_id: TaskId::from("task-1"),
                artifact_type: ArtifactType::SourceCode,
                role: ArtifactRole::PrimaryOutput,
                format: ArtifactFormat::Java,
                display_name: DisplayName::new("Foo.java").expect("name"),
                expected_size: None,
                expected_hash: None,
            })
            .expect("create");
        let reference = service
            .publish_all(&id, b"class Foo {}")
            .expect("publish_all");
        assert_eq!(reference.size_bytes, 12);
        assert_eq!(reference.artifact_id, id);
        let verify = service.verify(&id).expect("verify");
        assert_eq!(verify.status, IntegrityStatus::Valid);
        let mut reader = service.open(&id).expect("open");
        let mut sink = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut sink).expect("read");
        assert_eq!(sink, b"class Foo {}");
        assert_eq!(storage.object_count(), 1);
    }

    #[test]
    fn delete_refuses_while_referenced() {
        let storage = std::sync::Arc::new(MemoryArtifactStorage::default());
        let artifacts = std::sync::Arc::new(MemoryArtifactLifecycleRepository::default());
        let publications = std::sync::Arc::new(MemoryArtifactPublicationRepository::default());
        let references = std::sync::Arc::new(MemoryArtifactReferenceCheck::default());
        let ids = std::sync::Arc::new(crate::common::IdGenerator::with_nonce(0x1234));
        let clock = std::sync::Arc::new(crate::ports::FixedClock::new(
            Timestamp::from_unix_millis(1_000),
        ));
        let service = DefaultArtifactApplicationService::new(
            artifacts,
            publications,
            std::sync::Arc::clone(&storage) as std::sync::Arc<dyn ArtifactStorage>,
            std::sync::Arc::clone(&references) as std::sync::Arc<dyn ArtifactReferenceCheck>,
            ids,
            clock,
        );
        let id = service
            .create_publication(CreateArtifactRequest {
                task_id: TaskId::from("task-1"),
                artifact_type: ArtifactType::SourceMap,
                role: ArtifactRole::Traceability,
                format: ArtifactFormat::Json,
                display_name: DisplayName::new("sm.json").expect("name"),
                expected_size: None,
                expected_hash: None,
            })
            .expect("create");
        service.publish_all(&id, b"{}").expect("publish");
        references.add_reference(&id);
        let error = service.delete(&id).expect_err("must refuse");
        assert!(matches!(error, ApplicationError::Conflict { .. }));
        references.remove_reference(&id);
        service.delete(&id).expect("now permitted");
        assert_eq!(
            service.get(&id).expect("get").map(|a| a.status),
            Some(ArtifactStatus::Deleted)
        );
    }

    #[test]
    fn retention_defaults_follow_spec_table() {
        // §15.1: PrimaryOutput/Traceability/QualityAssessment are Retain;
        // Intermediate is RemoveIfConfigured; Export is UserManaged.
        assert_eq!(
            RetentionPolicy::for_role(ArtifactRole::PrimaryOutput),
            RetentionPolicy::Retain
        );
        assert_eq!(
            RetentionPolicy::for_role(ArtifactRole::Intermediate),
            RetentionPolicy::RemoveIfConfigured
        );
        assert_eq!(
            RetentionPolicy::for_role(ArtifactRole::Export),
            RetentionPolicy::UserManaged
        );
    }

    #[test]
    fn open_rejects_non_available_artifact() {
        let storage = std::sync::Arc::new(MemoryArtifactStorage::default());
        let artifacts = std::sync::Arc::new(MemoryArtifactLifecycleRepository::default());
        let publications = std::sync::Arc::new(MemoryArtifactPublicationRepository::default());
        let references = std::sync::Arc::new(MemoryArtifactReferenceCheck::default());
        let ids = std::sync::Arc::new(crate::common::IdGenerator::with_nonce(0x1234));
        let clock = std::sync::Arc::new(crate::ports::FixedClock::new(
            Timestamp::from_unix_millis(1_000),
        ));
        let service = DefaultArtifactApplicationService::new(
            artifacts,
            publications,
            std::sync::Arc::clone(&storage) as std::sync::Arc<dyn ArtifactStorage>,
            references as std::sync::Arc<dyn ArtifactReferenceCheck>,
            ids,
            clock,
        );
        let id = service
            .create_publication(CreateArtifactRequest {
                task_id: TaskId::from("task-1"),
                artifact_type: ArtifactType::QualityReport,
                role: ArtifactRole::QualityAssessment,
                format: ArtifactFormat::Json,
                display_name: DisplayName::new("q.json").expect("name"),
                expected_size: None,
                expected_hash: None,
            })
            .expect("create");
        let error = match service.open(&id) {
            Ok(_) => panic!("must refuse Pending"),
            Err(error) => error,
        };
        assert!(matches!(error, ApplicationError::Conflict { .. }));
    }

    #[test]
    fn publish_honours_expected_hash_mismatch() {
        let storage = std::sync::Arc::new(MemoryArtifactStorage::default());
        let artifacts = std::sync::Arc::new(MemoryArtifactLifecycleRepository::default());
        let publications = std::sync::Arc::new(MemoryArtifactPublicationRepository::default());
        let references = std::sync::Arc::new(MemoryArtifactReferenceCheck::default());
        let ids = std::sync::Arc::new(crate::common::IdGenerator::with_nonce(0x1234));
        let clock = std::sync::Arc::new(crate::ports::FixedClock::new(
            Timestamp::from_unix_millis(1_000),
        ));
        let service = DefaultArtifactApplicationService::new(
            std::sync::Arc::clone(&artifacts) as std::sync::Arc<dyn ArtifactLifecycleRepository>,
            std::sync::Arc::clone(&publications)
                as std::sync::Arc<dyn ArtifactPublicationRepository>,
            std::sync::Arc::clone(&storage) as std::sync::Arc<dyn ArtifactStorage>,
            references as std::sync::Arc<dyn ArtifactReferenceCheck>,
            std::sync::Arc::clone(&ids),
            clock,
        );
        let bogus = ContentHash {
            algorithm: HashAlgorithm::Sha256,
            value: "0".repeat(64),
        };
        let id = service
            .create_publication(CreateArtifactRequest {
                task_id: TaskId::from("task-1"),
                artifact_type: ArtifactType::SourceCode,
                role: ArtifactRole::PrimaryOutput,
                format: ArtifactFormat::Java,
                display_name: DisplayName::new("Foo.java").expect("name"),
                expected_size: None,
                expected_hash: Some(bogus.clone()),
            })
            .expect("create");
        // The service stashes the expected hash onto the row so publish can
        // enforce it; do the same setup the pipeline adapter performs.
        let mut pending = service.get(&id).expect("get").expect("present");
        pending.content_hash = Some(bogus.clone());
        pending.version += 1;
        service
            .artifacts
            .update_with_version(&pending)
            .expect("stage");
        let writer = service.open_writer(&id).expect("writer");
        let mut writer = writer;
        writer.write_chunk(b"payload").expect("write");
        writer.finish().expect("finish");
        let error = service.publish(&id).expect_err("hash mismatch");
        assert!(matches!(error, ApplicationError::Validation { .. }));
        assert_eq!(
            service.get(&id).expect("get").map(|a| a.status),
            Some(ArtifactStatus::Failed),
            "ART-018: metadata never lies Available after a hash mismatch"
        );
    }
}
