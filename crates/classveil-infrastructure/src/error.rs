//! Infrastructure-layer errors (WF-005).
//!
//! Storage and persistence failures keep the original IO error source.
//! Platform errors are converted at the adapter boundary with the full
//! chain preserved (Platform -> Infrastructure -> Application).

use classveil_platform::PlatformError;
use thiserror::Error;

/// External resource and persistence failures.
#[derive(Debug, Error)]
pub enum InfrastructureError {
    /// An artifact or file storage operation failed.
    #[error("Storage operation failed: {reason}")]
    StorageFailed {
        /// Adapter-provided failure description.
        reason: String,
        /// Original IO error when available.
        #[source]
        source: Option<std::io::Error>,
    },

    /// A persistence (database) operation failed.
    #[error("Persistence operation failed: {reason}")]
    PersistenceFailed {
        /// Adapter-provided failure description.
        reason: String,
        /// Original IO error when available.
        #[source]
        source: Option<std::io::Error>,
    },

    /// A required external resource is unavailable.
    #[error("Resource unavailable")]
    ResourceUnavailable,

    /// A platform capability failed; the original error is preserved.
    #[error("Platform capability failed: {0}")]
    Platform(#[from] PlatformError),
}

impl InfrastructureError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    /// Wrapped platform errors keep their original code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::StorageFailed { .. } => "CV-INF-STO-001",
            Self::PersistenceFailed { .. } => "CV-INF-STO-002",
            Self::ResourceUnavailable => "CV-INF-RES-001",
            Self::Platform(source) => source.code(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn error_codes_are_stable() {
        let storage = InfrastructureError::StorageFailed {
            reason: "write failed".into(),
            source: None,
        };
        assert_eq!(storage.code(), "CV-INF-STO-001");
        assert_eq!(
            InfrastructureError::ResourceUnavailable.code(),
            "CV-INF-RES-001"
        );
    }

    #[test]
    fn io_source_is_preserved() {
        let io = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let error = InfrastructureError::StorageFailed {
            reason: "artifact write".into(),
            source: Some(io),
        };
        let source = error.source().expect("io source preserved");
        let io_source = source.downcast_ref::<std::io::Error>().expect("typed io");
        assert_eq!(io_source.kind(), std::io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn platform_conversion_preserves_full_chain() {
        let io = std::io::Error::new(std::io::ErrorKind::NotFound, "no directory");
        let platform = PlatformError::DirectoryCreationFailed(io);
        let error = InfrastructureError::from(platform);
        assert_eq!(error.code(), "CV-PLT-DIR-002");
        let platform_source = error
            .source()
            .expect("platform source preserved")
            .downcast_ref::<PlatformError>()
            .expect("typed platform error");
        let io_source = platform_source
            .source()
            .expect("io source preserved through conversion")
            .downcast_ref::<std::io::Error>()
            .expect("typed io");
        assert_eq!(io_source.kind(), std::io::ErrorKind::NotFound);
    }
}
