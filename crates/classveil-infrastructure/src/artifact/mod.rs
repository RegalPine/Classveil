//! Filesystem artifact storage adapter (JRX-M5-WF-101 §7.2 step 5, WF-107
//! §6–§8, §12).
//!
//! The store lays out three top-level directories:
//! - `objects/`   — permanent, content-addressed by artifact id (post-publish)
//! - `staging/`   — temporary write buffer for in-flight publications
//! - `quarantine/` — orphan files that recovery could not attribute to a row
//!
//! WF-101 only created the layout; WF-107 adds the atomic staging→publish
//! lifecycle so a crash never leaves a half-published object and a
//! `Corrupted` row is detectable through SHA-256 recompute. Initialization
//! never scans or reads existing content (§14 performance constraint).

use std::fmt::Write as _;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod sqlite;

pub use sqlite::{
    SqliteArtifactError, SqliteArtifactLifecycleRepository, SqliteArtifactPublicationRepository,
    SqliteArtifactReferenceCheck,
};

use classveil_application::artifact::{
    ArtifactStorage, ArtifactStorageRef, ArtifactWriter, StagingReference,
};
use classveil_application::bootstrap::ArtifactStoragePort;
use classveil_application::common::{ArtifactId as AppArtifactId, PublicationId};
use classveil_application::error::ApplicationError;
use classveil_application::input::{ContentHash, HashAlgorithm};
use classveil_application::repo::{ArtifactStorageReader, ArtifactStorageWriter};
use classveil_platform::{PlatformError, ensure_directory, write_file_atomic};
use sha2::{Digest, Sha256};
use thiserror::Error;

/// Artifact storage failures.
#[derive(Debug, Error)]
pub enum ArtifactError {
    /// The storage layout could not be created.
    #[error("could not prepare artifact storage")]
    Prepare(#[from] PlatformError),
    /// A filesystem operation on a staging or object file failed.
    #[error("artifact storage I/O failure during {operation}")]
    Io {
        operation: String,
        #[source]
        source: std::io::Error,
    },
    /// The staging handle referenced a file that no longer exists.
    #[error("artifact staging handle not found: {handle}")]
    StagingMissing { handle: String },
    /// The published object could not be renamed atomically.
    #[error("artifact atomic rename failed: {reason}")]
    Rename { reason: String },
}

impl ArtifactError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Prepare(_) => "CV-INF-ART-001",
            Self::Io { .. } => "CV-INF-ART-002",
            Self::StagingMissing { .. } => "CV-INF-ART-003",
            Self::Rename { .. } => "CV-INF-ART-004",
        }
    }

    fn into_application(self, operation: &str) -> ApplicationError {
        ApplicationError::PortFailed {
            operation: format!("artifact.{operation}"),
            source: Box::new(self),
        }
    }
}

impl From<ArtifactError> for ApplicationError {
    fn from(error: ArtifactError) -> Self {
        let operation = match &error {
            ArtifactError::Prepare(_) => "prepare",
            ArtifactError::Io { .. } => "io",
            ArtifactError::StagingMissing { .. } => "publish",
            ArtifactError::Rename { .. } => "rename",
        };
        ApplicationError::PortFailed {
            operation: format!("artifact.{operation}"),
            source: Box::new(error),
        }
    }
}

/// A filesystem-backed artifact store rooted at a fixed directory.
#[derive(Debug)]
pub struct FileArtifactStorage {
    root: PathBuf,
}

impl FileArtifactStorage {
    /// Creates a store rooted at `root` (not yet materialized on disk).
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// WF-107 §8 layout root for permanent objects.
    pub fn objects_dir(&self) -> PathBuf {
        self.root.join("objects")
    }

    /// WF-107 §12 staging directory.
    pub fn staging_dir(&self) -> PathBuf {
        self.root.join("staging")
    }

    /// WF-107 §16 quarantine directory.
    pub fn quarantine_dir(&self) -> PathBuf {
        self.root.join("quarantine")
    }

    /// Resolves an opaque `storage_ref` (as handed out by `publish`) into a
    /// concrete filesystem path. Rejects traversal so a corrupted row cannot
    /// be used to escape the store (§14.3).
    fn resolve(&self, reference: &ArtifactStorageRef) -> Result<PathBuf, ArtifactError> {
        let key = Path::new(reference.as_str());
        if key.is_absolute() || reference.as_str().split('/').any(|p| p == "..") {
            return Err(ArtifactError::Rename {
                reason: format!("storage ref escapes artifact root: {}", reference.as_str()),
            });
        }
        Ok(self.root.join(key))
    }

    /// The relative storage key a publish produces for the given artifact id.
    /// Bucketed by the first two characters so a task with thousands of
    /// artifacts does not overload a single directory (§8.3).
    fn object_key(artifact_id: &AppArtifactId) -> String {
        let id = artifact_id.as_str();
        if id.len() >= 4 {
            let b0 = &id[0..2];
            let b1 = &id[2..4];
            format!("objects/{b0}/{b1}/{id}")
        } else {
            format!("objects/{id}")
        }
    }

    /// The staging file path for a publication (per §12.4).
    fn staging_path(&self, publication_id: &PublicationId) -> PathBuf {
        self.staging_dir().join(publication_id.as_str())
    }

    /// Recursively collects every object file under `dir`, recording keys
    /// relative to `root` (§16.3 orphan scan input).
    fn collect_objects(
        dir: &Path,
        root: &Path,
        out: &mut Vec<ArtifactStorageRef>,
    ) -> std::io::Result<()> {
        if !dir.exists() {
            return Ok(());
        }
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                Self::collect_objects(&path, root, out)?;
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(ArtifactStorageRef::new(
                    rel.as_os_str().to_string_lossy().into_owned(),
                ));
            }
        }
        Ok(())
    }

    /// Ensures a directory exists; maps `PlatformError` into a `PortFailed`
    /// application error tagged with `operation`.
    fn ensure(op: &str, dir: &Path) -> Result<(), ApplicationError> {
        ensure_directory(dir).map_err(|source| ApplicationError::PortFailed {
            operation: format!("artifact.{op}"),
            source: Box::new(ArtifactError::Prepare(source)),
        })
    }

    /// Publishes artifact content under a relative `storage_key` (JRX-M5-WF-104
    /// §16.1: generated source is published as an artifact). Kept for
    /// backward compatibility with the WF-104 pipeline writer; new callers
    /// should go through [`ArtifactStorage::publish`] so the write is
    /// transactional with the metadata update.
    pub fn publish_legacy(
        &self,
        storage_key: &str,
        contents: &[u8],
    ) -> Result<(), ApplicationError> {
        let key = Path::new(storage_key);
        if key.is_absolute() || storage_key.split('/').any(|part| part == "..") {
            return Err(ApplicationError::Validation {
                reason: "artifact storage key escapes the artifact root".into(),
            });
        }
        let target = self.root.join(key);
        if let Some(parent) = target.parent() {
            ensure_directory(parent).map_err(|source| ApplicationError::Storage {
                operation: "artifact.write".into(),
                source: Box::new(source),
            })?;
        }
        write_file_atomic(&target, contents).map_err(|source| ApplicationError::Storage {
            operation: "artifact.write".into(),
            source: Box::new(source),
        })
    }
}

impl ArtifactStoragePort for FileArtifactStorage {
    fn root(&self) -> &Path {
        &self.root
    }

    fn prepare(&self) -> Result<(), ApplicationError> {
        // Layout only; no content scan (§14). Subdirectories match WF-107's
        // staging/objects/quarantine split so later work does not relocate
        // artifacts.
        for dir in [
            self.root.clone(),
            self.root.join("tasks"),
            self.root.join("projects"),
            self.objects_dir(),
            self.staging_dir(),
            self.quarantine_dir(),
        ] {
            Self::ensure("prepare", &dir)?;
        }
        Ok(())
    }
}

impl ArtifactStorageReader for FileArtifactStorage {
    fn read(&self, storage_key: &str) -> Result<Vec<u8>, ApplicationError> {
        let key = Path::new(storage_key);
        if key.is_absolute() || storage_key.split('/').any(|part| part == "..") {
            return Err(ApplicationError::Validation {
                reason: "artifact storage key escapes the artifact root".into(),
            });
        }
        std::fs::read(self.root.join(key)).map_err(|source| ApplicationError::Storage {
            operation: "artifact.read".into(),
            source: Box::new(source),
        })
    }
}

impl ArtifactStorageWriter for FileArtifactStorage {
    fn write(&self, storage_key: &str, contents: &[u8]) -> Result<(), ApplicationError> {
        self.publish_legacy(storage_key, contents)
    }
}

impl ArtifactStorage for FileArtifactStorage {
    fn create_staging(
        &self,
        _artifact_id: &AppArtifactId,
        publication_id: &PublicationId,
    ) -> Result<Box<dyn ArtifactWriter>, ApplicationError> {
        // Materialize the staging directory in case the caller never ran
        // `prepare` — `create_dir_all` is idempotent and cheap.
        Self::ensure("create_staging.mkdir", &self.staging_dir())?;
        let path = self.staging_path(publication_id);
        let file = std::fs::File::create(&path).map_err(|source| ArtifactError::Io {
            operation: "artifact.create_staging.open".into(),
            source,
        })?;
        let inner = BufWriter::new(file);
        Ok(Box::new(FilesystemWriter {
            inner,
            path,
            handle: publication_id.as_str().to_string(),
            written: 0,
        }))
    }

    fn publish(
        &self,
        staging: &StagingReference,
        artifact_id: &AppArtifactId,
    ) -> Result<ArtifactStorageRef, ApplicationError> {
        let from = self.staging_path(&staging.publication_id);
        if !from.exists() {
            return Err(ArtifactError::StagingMissing {
                handle: staging.handle.clone(),
            }
            .into_application("publish"));
        }
        let relative_key = Self::object_key(artifact_id);
        let to = self.root.join(&relative_key);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ArtifactError::Io {
                operation: "artifact.publish.mkdir".into(),
                source,
            })?;
        }
        match std::fs::rename(&from, &to) {
            Ok(()) => {}
            Err(source)
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::Other | std::io::ErrorKind::Unsupported
                ) && source.raw_os_error().is_some_and(|code| code == 18) =>
            {
                // EXDEV (18) — cross-device link; copy+remove instead.
                std::fs::copy(&from, &to).map_err(|inner| ArtifactError::Io {
                    operation: "artifact.publish.copy".into(),
                    source: inner,
                })?;
                std::fs::remove_file(&from).map_err(|inner| ArtifactError::Io {
                    operation: "artifact.publish.cleanup".into(),
                    source: inner,
                })?;
            }
            Err(source) => {
                return Err(ArtifactError::Io {
                    operation: "artifact.publish.rename".into(),
                    source,
                }
                .into_application("publish"));
            }
        }
        Ok(ArtifactStorageRef::new(relative_key))
    }

    fn open(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<Box<dyn Read + Send>, ApplicationError> {
        let path = self
            .resolve(reference)
            .map_err(|e| e.into_application("open"))?;
        let file = std::fs::File::open(&path).map_err(|source| ArtifactError::Io {
            operation: "artifact.open".into(),
            source,
        })?;
        Ok(Box::new(std::io::BufReader::new(file)))
    }

    fn delete(&self, reference: &ArtifactStorageRef) -> Result<(), ApplicationError> {
        let path = self
            .resolve(reference)
            .map_err(|e| e.into_application("delete"))?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(ArtifactError::Io {
                operation: "artifact.delete".into(),
                source,
            }
            .into_application("delete")),
        }
    }

    fn inspect(
        &self,
        reference: &ArtifactStorageRef,
    ) -> Result<(u64, ContentHash), ApplicationError> {
        let path = self
            .resolve(reference)
            .map_err(|e| e.into_application("inspect"))?;
        let mut file = std::fs::File::open(&path).map_err(|source| ArtifactError::Io {
            operation: "artifact.inspect.open".into(),
            source,
        })?;
        let mut hasher = Sha256::new();
        let mut size = 0_u64;
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).map_err(|source| ArtifactError::Io {
                operation: "artifact.inspect.read".into(),
                source,
            })?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            size += read as u64;
        }
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for byte in digest {
            let _ = write!(&mut hex, "{byte:02x}");
        }
        Ok((
            size,
            ContentHash {
                algorithm: HashAlgorithm::Sha256,
                value: hex,
            },
        ))
    }

    fn algorithm(&self) -> HashAlgorithm {
        HashAlgorithm::Sha256
    }

    fn list_objects(&self) -> Result<Vec<ArtifactStorageRef>, ApplicationError> {
        let mut keys = Vec::new();
        Self::collect_objects(&self.objects_dir(), &self.root, &mut keys).map_err(|source| {
            ArtifactError::Io {
                operation: "artifact.list_objects".into(),
                source,
            }
        })?;
        keys.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        Ok(keys)
    }

    fn quarantine(&self, reference: &ArtifactStorageRef) -> Result<(), ApplicationError> {
        let from = self
            .resolve(reference)
            .map_err(|e| e.into_application("quarantine"))?;
        if !from.exists() {
            return Ok(());
        }
        Self::ensure("quarantine.mkdir", &self.quarantine_dir())?;
        // Flatten the bucketed key so quarantined objects stay individually
        // inspectable and never collide (§16.3, never batch-deleted).
        let flat = reference.as_str().replace('/', "_");
        let to = self.quarantine_dir().join(flat);
        std::fs::rename(&from, &to).map_err(|source| ArtifactError::Io {
            operation: "artifact.quarantine.rename".into(),
            source,
        })?;
        Ok(())
    }
}

/// The filesystem writer returned by `create_staging`. Buffers to disk via
/// `BufWriter` so large Source Maps do not accumulate in memory (§17.1).
struct FilesystemWriter {
    inner: BufWriter<std::fs::File>,
    path: PathBuf,
    handle: String,
    written: u64,
}

impl ArtifactWriter for FilesystemWriter {
    fn write_chunk(&mut self, data: &[u8]) -> Result<u64, ApplicationError> {
        self.inner
            .write_all(data)
            .map_err(|source| ArtifactError::Io {
                operation: "artifact.writer.write".into(),
                source,
            })?;
        self.written = self.written.saturating_add(data.len() as u64);
        Ok(self.written)
    }

    fn finish(mut self: Box<Self>) -> Result<StagingReference, ApplicationError> {
        self.inner.flush().map_err(|source| ArtifactError::Io {
            operation: "artifact.writer.flush".into(),
            source,
        })?;
        Ok(StagingReference {
            publication_id: PublicationId::from(self.handle.as_str()),
            handle: self.handle,
            written_bytes: self.written,
        })
    }

    fn abort(self: Box<Self>) -> Result<(), ApplicationError> {
        let FilesystemWriter { path, .. } = *self;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(ArtifactError::Io {
                operation: "artifact.writer.abort".into(),
                source,
            }
            .into_application("abort")),
        }
    }
}

/// Type alias so the module also re-exports an Arc-friendly handle for
/// downstream services that want to share a single store instance.
pub type SharedArtifactStorage = Arc<dyn ArtifactStorage>;

#[cfg(test)]
mod tests {
    use super::*;

    fn storage_id(raw: &str) -> AppArtifactId {
        AppArtifactId::from(raw)
    }

    #[test]
    fn prepare_creates_layout_without_scanning() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        storage.prepare().expect("prepare");
        assert!(storage.root().join("tasks").is_dir());
        assert!(storage.root().join("projects").is_dir());
        assert!(storage.objects_dir().is_dir());
        assert!(storage.staging_dir().is_dir());
        assert!(storage.quarantine_dir().is_dir());
        // Idempotent.
        storage.prepare().expect("prepare again");
    }

    #[test]
    fn prepare_reports_unwritable_root() {
        let dir = tempfile::tempdir().expect("temp");
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, b"x").expect("write blocker");
        // A regular file cannot be turned into the artifact root directory.
        let storage = FileArtifactStorage::new(blocker.join("artifacts"));
        let error = match storage.prepare() {
            Ok(()) => panic!("must fail"),
            Err(error) => error,
        };
        assert!(matches!(error, ApplicationError::PortFailed { .. }));
    }

    #[test]
    fn staging_then_publish_then_open_round_trip() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        storage.prepare().expect("prepare");
        let artifact_id = storage_id("art-0123456789ab");
        let publication_id = PublicationId::from("pub-1");
        let mut writer = storage
            .create_staging(&artifact_id, &publication_id)
            .expect("create_staging");
        writer.write_chunk(b"hello ").expect("chunk 1");
        writer.write_chunk(b"world").expect("chunk 2");
        let staging = writer.finish().expect("finish");
        assert_eq!(staging.written_bytes, 11);
        let reference = storage.publish(&staging, &artifact_id).expect("publish");
        assert!(reference.as_str().starts_with("objects/"));
        let mut reader = storage.open(&reference).expect("open");
        let mut buf = String::new();
        reader.read_to_string(&mut buf).expect("read");
        assert_eq!(buf, "hello world");
        // Staging file must be gone after publish.
        assert!(!storage.staging_path(&publication_id).exists());
    }

    #[test]
    fn inspect_reports_size_and_hash() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        storage.prepare().expect("prepare");
        let artifact_id = storage_id("art-99990001abcdef");
        let publication_id = PublicationId::from("pub-inspect");
        let mut writer = storage
            .create_staging(&artifact_id, &publication_id)
            .expect("create_staging");
        writer.write_chunk(b"abc").expect("write");
        let staging = writer.finish().expect("finish");
        let reference = storage.publish(&staging, &artifact_id).expect("publish");
        let (size, hash) = storage.inspect(&reference).expect("inspect");
        assert_eq!(size, 3);
        assert_eq!(hash.algorithm, HashAlgorithm::Sha256);
        assert_eq!(
            hash.value,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn writer_abort_removes_staging() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        storage.prepare().expect("prepare");
        let artifact_id = storage_id("art-abort-abort000");
        let publication_id = PublicationId::from("pub-abort");
        let writer = storage
            .create_staging(&artifact_id, &publication_id)
            .expect("create_staging");
        writer.abort().expect("abort");
        assert!(!storage.staging_path(&publication_id).exists());
    }

    #[test]
    fn publish_refuses_missing_staging() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        storage.prepare().expect("prepare");
        let artifact_id = storage_id("art-nostaging-001");
        let staging = StagingReference {
            publication_id: PublicationId::from("pub-missing"),
            handle: "pub-missing".into(),
            written_bytes: 0,
        };
        let error = match storage.publish(&staging, &artifact_id) {
            Ok(_) => panic!("must fail"),
            Err(error) => error,
        };
        assert!(matches!(error, ApplicationError::PortFailed { .. }));
    }

    #[test]
    fn resolve_rejects_traversal() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        let reference = ArtifactStorageRef::new("../outside");
        let error = match storage.delete(&reference) {
            Ok(()) => panic!("must refuse"),
            Err(error) => error,
        };
        assert!(matches!(error, ApplicationError::PortFailed { .. }));
    }
}
