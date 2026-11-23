//! Filesystem artifact storage adapter (JRX-M5-WF-101 §7.2 step 5, WF-107
//! preview).
//!
//! Implements the Application `ArtifactStoragePort`. WF-101 only creates the
//! storage layout; content addressing, hashing and atomic publication arrive
//! in WF-107. Initialization never scans or reads existing artifact content
//! (§14 performance constraint).

use std::path::{Path, PathBuf};

use classveil_application::bootstrap::ArtifactStoragePort;
use classveil_application::error::ApplicationError;
use classveil_platform::ensure_directory;
use thiserror::Error;

/// Artifact storage failures.
#[derive(Debug, Error)]
pub enum ArtifactError {
    /// The storage layout could not be created.
    #[error("could not prepare artifact storage")]
    Prepare(#[from] classveil_platform::PlatformError),
}

impl ArtifactError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Prepare(_) => "CV-INF-ART-001",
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
}

impl ArtifactStoragePort for FileArtifactStorage {
    fn root(&self) -> &Path {
        &self.root
    }

    fn prepare(&self) -> Result<(), ApplicationError> {
        // Layout only; no content scan (§14). Subdirectories match WF-107's
        // task/project grouping so later work does not relocate artifacts.
        for dir in [
            &self.root,
            &self.root.join("tasks"),
            &self.root.join("projects"),
        ] {
            ensure_directory(dir).map_err(|source| ApplicationError::PortFailed {
                operation: "artifact.prepare".into(),
                source: Box::new(ArtifactError::Prepare(source)),
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_creates_layout_without_scanning() {
        let dir = tempfile::tempdir().expect("temp");
        let storage = FileArtifactStorage::new(dir.path().join("artifacts"));
        storage.prepare().expect("prepare");
        assert!(storage.root().join("tasks").is_dir());
        assert!(storage.root().join("projects").is_dir());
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
        let error = storage.prepare().expect_err("must fail");
        assert!(matches!(error, ApplicationError::PortFailed { .. }));
    }
}
