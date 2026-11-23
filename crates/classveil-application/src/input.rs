//! Input management domain model and ports (JRX-M5-WF-103 §3, §8, §9, §10, §12).
//!
//! The application owns the input model and the scanner/content-provider port
//! contracts; Infrastructure supplies the adapters that touch the filesystem
//! and ZIP containers. Input Management never parses class structure — that is
//! M1's job (§1.1); it only discovers, validates, hashes and delivers raw class
//! bytes safely.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::common::{InputId, PageRequest};
use crate::dto::InputSource;
use crate::error::ApplicationError;

/// Identifier of one class input unit (§3.4).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InputEntryId(pub String);

impl InputEntryId {
    /// Borrows the identifier text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for InputEntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Content hash algorithm (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HashAlgorithm {
    /// SHA-256.
    Sha256,
}

/// A content integrity hash (§9.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentHash {
    /// Algorithm used.
    pub algorithm: HashAlgorithm,
    /// Lowercase hex digest.
    pub value: String,
}

/// Logical location of raw class content (§3.5); never a physical store path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceLocator {
    /// A standalone `.class` file.
    StandaloneFile {
        /// File path.
        path: PathBuf,
    },
    /// An entry inside a ZIP/JAR archive.
    ArchiveEntry {
        /// Archive path.
        archive_path: PathBuf,
        /// Entry name within the archive.
        entry_name: String,
        /// Entry index (disambiguates duplicate names, §6.6).
        entry_index: u64,
    },
    /// A file inside a scanned directory.
    DirectoryFile {
        /// Directory root.
        root: PathBuf,
        /// Path relative to the root (never escapes it, §7.3).
        relative_path: PathBuf,
    },
}

/// Per-entry scan status (§3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEntryStatus {
    /// Accepted as a class input unit.
    Accepted,
    /// Rejected (not a class, oversized, unsafe name, ...).
    Rejected,
    /// Read/validate failed for this entry only.
    Failed,
}

/// One class input unit (§3.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputEntry {
    /// Entry identifier.
    pub entry_id: InputEntryId,
    /// Owning input.
    pub input_id: InputId,
    /// Logical location.
    pub source_locator: SourceLocator,
    /// JVM binary name, when derivable from the entry name.
    pub binary_name: Option<String>,
    /// Content size in bytes.
    pub content_size: u64,
    /// Content hash, when computed.
    pub content_hash: Option<ContentHash>,
    /// Entry status.
    pub status: InputEntryStatus,
}

/// Archive entry metadata (§6.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchiveEntryMetadata {
    /// Index within the archive.
    pub entry_index: u64,
    /// Raw entry name.
    pub entry_name: String,
    /// Compressed size.
    pub compressed_size: u64,
    /// Uncompressed size.
    pub uncompressed_size: u64,
    /// CRC-32, when the container provides it.
    pub crc32: Option<u32>,
    /// Whether the entry is a directory.
    pub is_directory: bool,
    /// Whether the entry is a `.class` candidate.
    pub is_class_candidate: bool,
    /// Whether the entry lives under `META-INF/versions/{N}/` (§6.5).
    pub is_multi_release_entry: bool,
}

/// An input diagnostic (§4.5, §6.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputDiagnostic {
    /// Stable code.
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// Whether it is a warning (usable) or an error (blocking).
    pub warning: bool,
}

/// A scanned input manifest (§6.2, generalized to every source kind).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputManifest {
    /// Owning input.
    pub input_id: InputId,
    /// Hash of the whole source (file/archive), when computable.
    pub source_hash: Option<ContentHash>,
    /// Discovered entries.
    pub entries: Vec<InputEntry>,
    /// Archive entry metadata, when the source is a container.
    pub archive_entries: Vec<ArchiveEntryMetadata>,
    /// Total entries seen (including rejected non-class resources).
    pub total_entries: u64,
    /// Class-candidate entry count.
    pub class_entry_count: u64,
    /// Rejected entry count.
    pub rejected_entries: u64,
    /// Diagnostics collected during the scan.
    pub warnings: Vec<InputDiagnostic>,
}

/// Detection confidence (§4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DetectionConfidence {
    /// Content-verified.
    High,
    /// Extension/metadata only.
    Low,
}

/// Input type detection result (§4.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputDetectionResult {
    /// Detected kind.
    pub detected_kind: crate::common::InputSourceKind,
    /// Confidence.
    pub confidence: DetectionConfidence,
    /// Detection warnings (e.g. extension/content conflict).
    pub warnings: Vec<InputDiagnostic>,
}

/// Archive/input resource limits (§8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveSecurityLimits {
    /// Maximum archive/file size in bytes.
    pub maximum_archive_size: u64,
    /// Maximum number of entries.
    pub maximum_entry_count: u64,
    /// Maximum uncompressed size of a single entry.
    pub maximum_entry_uncompressed_size: u64,
    /// Maximum total uncompressed size.
    pub maximum_total_uncompressed_size: u64,
    /// Maximum compression ratio (uncompressed / compressed).
    pub maximum_compression_ratio: u32,
    /// Maximum entry name length.
    pub maximum_entry_name_length: usize,
}

impl Default for ArchiveSecurityLimits {
    fn default() -> Self {
        Self {
            maximum_archive_size: 2 * 1024 * 1024 * 1024,
            maximum_entry_count: 100_000,
            maximum_entry_uncompressed_size: 256 * 1024 * 1024,
            maximum_total_uncompressed_size: 4 * 1024 * 1024 * 1024,
            maximum_compression_ratio: 200,
            maximum_entry_name_length: 4096,
        }
    }
}

/// Scan options (§12.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InputScanOptions {
    /// Recurse into directories.
    pub recursive: bool,
    /// Compute per-entry content hashes.
    pub calculate_entry_hashes: bool,
    /// Detect multi-release entries.
    pub detect_multi_release: bool,
    /// Resource limits.
    pub limits: ArchiveSecurityLimits,
}

impl Default for InputScanOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            calculate_entry_hashes: false,
            detect_multi_release: true,
            limits: ArchiveSecurityLimits::default(),
        }
    }
}

/// Scan status (§7.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputScanStatus {
    /// Every entry scanned cleanly.
    Complete,
    /// Scanned with non-fatal warnings.
    CompleteWithWarnings,
    /// Some entries could not be scanned.
    Partial,
    /// The scan could not run.
    Failed,
    /// The scan was cancelled.
    Cancelled,
}

/// Scan request (§12.2).
#[derive(Debug, Clone, PartialEq)]
pub struct ScanInputRequest {
    /// Input to scan.
    pub input_id: InputId,
    /// Scan options.
    pub options: InputScanOptions,
}

/// Scan result (§12.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputScanResultDto {
    /// Scanned input.
    pub input_id: InputId,
    /// Overall status.
    pub status: InputScanStatus,
    /// Total entries seen.
    pub total_entries: u64,
    /// Class-candidate entries.
    pub class_entries: u64,
    /// Rejected entries.
    pub rejected_entries: u64,
    /// Diagnostics.
    pub diagnostics: Vec<InputDiagnostic>,
}

/// Input query filter (§12.1 list).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InputQuery {
    /// Filter by project.
    pub project_id: Option<crate::common::ProjectId>,
    /// Pagination.
    pub page: PageRequest,
}

/// Removal policy (§13.3); never deletes user-provided originals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRemovalPolicy {
    /// Remove metadata only.
    RemoveMetadataOnly,
    /// Remove an application-managed snapshot.
    RemoveManagedSnapshot,
    /// Remove both.
    RemoveMetadataAndManagedSnapshot,
}

/// Scans an input source into a manifest (§2 Input Manifest Builder).
pub trait InputScannerPort: Send + Sync {
    /// Detects the concrete input kind from content, not just extension (§4).
    fn detect(&self, source: &InputSource) -> Result<InputDetectionResult, ApplicationError>;
    /// Scans the source into a manifest, enforcing security limits (§8).
    fn scan(
        &self,
        input_id: &InputId,
        source: &InputSource,
        options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError>;
}

/// Provides raw class bytes to the engine (§10).
pub trait InputContentProviderPort: Send + Sync {
    /// Reads one entry's bytes, bounded by `limits` (§10.4).
    fn read_entry(
        &self,
        locator: &SourceLocator,
        limits: &ArchiveSecurityLimits,
    ) -> Result<Vec<u8>, ApplicationError>;
}
