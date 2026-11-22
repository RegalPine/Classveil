//! Application directory resolution (WF-008 section 5).
//!
//! Uses platform-standard locations (Windows Local/Roaming AppData, macOS
//! Application Support/Caches, Linux XDG). Directory resolution and
//! directory creation are deliberately separate operations.

use std::path::{Path, PathBuf};

use crate::error::PlatformError;

/// Application-owned directory categories.
pub trait ApplicationDirectories {
    /// Persistent application data.
    fn data_dir(&self) -> Result<PathBuf, PlatformError>;
    /// User configuration.
    fn config_dir(&self) -> Result<PathBuf, PlatformError>;
    /// Rebuildable cache.
    fn cache_dir(&self) -> Result<PathBuf, PlatformError>;
    /// Log files.
    fn log_dir(&self) -> Result<PathBuf, PlatformError>;
    /// Recoverable runtime state.
    fn state_dir(&self) -> Result<PathBuf, PlatformError>;
    /// Temporary files.
    fn temp_dir(&self) -> Result<PathBuf, PlatformError>;
}

/// Platform-standard directory resolver backed by the `directories` crate.
#[derive(Debug)]
pub struct SystemDirectories {
    project: directories::ProjectDirs,
}

impl SystemDirectories {
    /// Resolve the Classveil project directories for the current user.
    pub fn new() -> Result<Self, PlatformError> {
        let project = directories::ProjectDirs::from("com", "Classveil", "Classveil")
            .ok_or(PlatformError::DirectoryUnavailable)?;
        Ok(Self { project })
    }
}

impl ApplicationDirectories for SystemDirectories {
    fn data_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.project.data_dir().to_path_buf())
    }

    fn config_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.project.config_dir().to_path_buf())
    }

    fn cache_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.project.cache_dir().to_path_buf())
    }

    fn log_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.data_dir()?.join("logs"))
    }

    fn state_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(self.data_dir()?.join("state"))
    }

    fn temp_dir(&self) -> Result<PathBuf, PlatformError> {
        Ok(std::env::temp_dir().join("classveil"))
    }
}

/// Create an application-owned directory (resolution stays separate).
///
/// Never overwrites existing files, never adjusts permissions of existing
/// user directories and never removes unrelated content.
pub fn ensure_directory(path: &Path) -> Result<(), PlatformError> {
    std::fs::create_dir_all(path).map_err(PlatformError::DirectoryCreationFailed)
}

/// Presentation-only path wrapper. Filesystem operations must keep using
/// `Path`/`PathBuf`; not every OS path is valid UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayPath {
    /// Lossy string form for display.
    pub value: String,
}

impl DisplayPath {
    /// Build a display form from an internal path.
    pub fn from_path(path: &Path) -> Self {
        Self {
            value: path.to_string_lossy().into_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_all_six_categories() {
        let dirs = SystemDirectories::new().expect("user directories available");
        let paths = [
            dirs.data_dir().expect("data"),
            dirs.config_dir().expect("config"),
            dirs.cache_dir().expect("cache"),
            dirs.log_dir().expect("log"),
            dirs.state_dir().expect("state"),
            dirs.temp_dir().expect("temp"),
        ];
        for path in &paths {
            assert!(path.is_absolute(), "{path:?} must be absolute");
        }
        assert!(dirs.log_dir().unwrap().ends_with("logs"));
        assert!(dirs.state_dir().unwrap().ends_with("state"));
    }

    #[test]
    fn ensure_directory_creates_nested_paths() {
        let temp = tempfile::tempdir().expect("temp dir");
        let nested = temp.path().join("a").join("b").join("c");
        ensure_directory(&nested).expect("create nested");
        assert!(nested.is_dir());
        // Idempotent second call.
        ensure_directory(&nested).expect("idempotent");
    }

    #[test]
    fn ensure_directory_preserves_io_source() {
        use std::error::Error;
        let temp = tempfile::tempdir().expect("temp dir");
        let blocker = temp.path().join("file-not-dir");
        std::fs::write(&blocker, b"x").expect("write blocker");
        let error = ensure_directory(&blocker).expect_err("must fail");
        assert_eq!(error.code(), "CV-PLT-DIR-002");
        assert!(error.source().is_some(), "io source preserved");
    }

    #[test]
    fn display_path_is_lossy_and_separate() {
        let path = PathBuf::from("/tmp").join("classveil.log");
        let display = DisplayPath::from_path(&path);
        assert!(display.value.contains("classveil.log"));
        // Internal representation stays a PathBuf.
        assert!(path.is_absolute());
    }
}
