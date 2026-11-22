//! Platform-layer errors (WF-005 / WF-008 section 10).
//!
//! Platform errors preserve the original IO error source and distinguish
//! permission, availability and capability failures. User cancellation is
//! never reported as a platform error.

use thiserror::Error;

/// Operating-system capability failures.
#[derive(Debug, Error)]
pub enum PlatformError {
    /// A required application directory could not be resolved.
    #[error("Application directory unavailable")]
    DirectoryUnavailable,

    /// Directory creation failed.
    #[error("Directory creation failed")]
    DirectoryCreationFailed(#[source] std::io::Error),

    /// File metadata access failed.
    #[error("File metadata operation failed")]
    MetadataFailed(#[source] std::io::Error),

    /// A file system operation failed.
    #[error("File system operation failed")]
    FileSystemFailed(#[source] std::io::Error),

    /// The current platform does not provide the requested capability.
    #[error("Unsupported platform capability: {0}")]
    UnsupportedCapability(String),
}

impl PlatformError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::DirectoryUnavailable => "CV-PLT-DIR-001",
            Self::DirectoryCreationFailed(_) => "CV-PLT-DIR-002",
            Self::MetadataFailed(_) => "CV-PLT-FS-001",
            Self::FileSystemFailed(_) => "CV-PLT-FS-002",
            Self::UnsupportedCapability(_) => "CV-PLT-SYS-001",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(PlatformError::DirectoryUnavailable.code(), "CV-PLT-DIR-001");
        assert_eq!(
            PlatformError::UnsupportedCapability("clipboard".into()).code(),
            "CV-PLT-SYS-001"
        );
    }

    #[test]
    fn io_source_is_preserved() {
        let io = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let error = PlatformError::DirectoryCreationFailed(io);
        assert_eq!(error.code(), "CV-PLT-DIR-002");
        let source = error.source().expect("io source must be preserved");
        let io_source = source
            .downcast_ref::<std::io::Error>()
            .expect("source must remain a typed io error");
        assert_eq!(io_source.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
