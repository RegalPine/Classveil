//! Minimal file system abstraction (WF-008 section 6).
//!
//! Only the operations Classveil actually needs are wrapped; other access
//! uses `std::fs` directly. Business size limits and streaming strategy
//! belong to Engine/Application, not Platform.

use std::path::Path;

use crate::error::PlatformError;

/// Basic file system capability boundary.
pub trait FileSystem {
    /// Existence check (errors are treated as absence).
    fn exists(&self, path: &Path) -> bool;
    /// Read file metadata.
    fn metadata(&self, path: &Path) -> Result<std::fs::Metadata, PlatformError>;
    /// Create a directory tree.
    fn create_dir_all(&self, path: &Path) -> Result<(), PlatformError>;
    /// Remove a single file.
    fn remove_file(&self, path: &Path) -> Result<(), PlatformError>;
}

/// Standard-library backed implementation.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFileSystem;

impl FileSystem for LocalFileSystem {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn metadata(&self, path: &Path) -> Result<std::fs::Metadata, PlatformError> {
        std::fs::metadata(path).map_err(PlatformError::MetadataFailed)
    }

    fn create_dir_all(&self, path: &Path) -> Result<(), PlatformError> {
        std::fs::create_dir_all(path).map_err(PlatformError::DirectoryCreationFailed)
    }

    fn remove_file(&self, path: &Path) -> Result<(), PlatformError> {
        std::fs::remove_file(path).map_err(PlatformError::FileSystemFailed)
    }
}

/// Write a file avoiding partial writes (WF-008 section 7.5).
///
/// Writes a sibling temporary file, then replaces the target. On Windows
/// an existing target is removed first because `rename` cannot overwrite;
/// full atomicity therefore depends on the platform and file system and
/// is not claimed universally. Temporary files are cleaned up on failure.
pub fn write_file_atomic(path: &Path, contents: &[u8]) -> Result<(), PlatformError> {
    let parent = path.parent().ok_or_else(|| {
        PlatformError::FileSystemFailed(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "target path has no parent directory",
        ))
    })?;
    let file_name = path
        .file_name()
        .ok_or_else(|| {
            PlatformError::FileSystemFailed(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "target path has no file name",
            ))
        })?
        .to_string_lossy();
    let temp = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));

    let result = (|| -> Result<(), std::io::Error> {
        std::fs::write(&temp, contents)?;
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        std::fs::rename(&temp, path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(PlatformError::FileSystemFailed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_operations_roundtrip() {
        let temp = tempfile::tempdir().expect("temp dir");
        let fs = LocalFileSystem;
        let dir = temp.path().join("sub");
        fs.create_dir_all(&dir).expect("create dir");
        let file = dir.join("data.bin");
        std::fs::write(&file, b"abc").expect("write");
        assert!(fs.exists(&file));
        assert_eq!(fs.metadata(&file).expect("metadata").len(), 3);
        fs.remove_file(&file).expect("remove");
        assert!(!fs.exists(&file));
    }

    #[test]
    fn unicode_file_names() {
        let temp = tempfile::tempdir().expect("temp dir");
        let file = temp.path().join("类文件-分析.class");
        write_file_atomic(&file, b"caf").expect("atomic write");
        assert_eq!(std::fs::read(&file).expect("read"), b"caf");
    }

    #[test]
    fn atomic_write_replaces_existing_content() {
        let temp = tempfile::tempdir().expect("temp dir");
        let file = temp.path().join("config.toml");
        write_file_atomic(&file, b"old").expect("first write");
        write_file_atomic(&file, b"new").expect("replace");
        assert_eq!(std::fs::read(&file).expect("read"), b"new");
        // No leftover temporary files.
        let leftovers: Vec<_> = std::fs::read_dir(temp.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn metadata_error_preserves_io_kind() {
        use std::error::Error;
        let temp = tempfile::tempdir().expect("temp dir");
        let missing = temp.path().join("missing");
        let error = LocalFileSystem
            .metadata(&missing)
            .expect_err("missing file must fail");
        assert_eq!(error.code(), "CV-PLT-FS-001");
        let io = error
            .source()
            .expect("source")
            .downcast_ref::<std::io::Error>()
            .expect("typed io");
        assert_eq!(io.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn path_traversal_components_stay_inside_joined_base() {
        // Platform joins paths; containment policy for untrusted relative
        // input is enforced by callers. Verify join semantics do not
        // silently discard the base for normal relative components.
        let base = Path::new("/base/dir");
        let joined = base.join("sub").join("file");
        assert!(joined.starts_with(base));
    }
}
