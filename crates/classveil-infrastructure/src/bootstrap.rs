//! Composition root entry (WF-002 section 6, JRX-TECH-003 section 4.3).
//!
//! CLI and Desktop call only this public bootstrap entry; they never touch
//! Infrastructure internals or depend on Platform directly. Application
//! services are assembled here in later milestones (M5).

use classveil_platform::{
    ApplicationDirectories, PlatformInfo, SystemDirectories, current_platform, ensure_directory,
};
use thiserror::Error;

use crate::logging::{LoggingConfig, LoggingGuard, LoggingInitError, init_logging};

/// Application startup failures at the composition boundary.
#[derive(Debug, Error)]
pub enum BootstrapError {
    /// Platform capability initialization failed.
    #[error("Platform initialization failed: {0}")]
    Platform(#[from] classveil_platform::PlatformError),

    /// Logging initialization failed.
    #[error("Logging initialization failed: {0}")]
    Logging(#[from] LoggingInitError),
}

impl BootstrapError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Platform(source) => source.code(),
            Self::Logging(source) => source.code(),
        }
    }
}

/// Assembled application context owned by the entry point for the whole
/// process lifetime. M0 carries platform identity and the logging guard;
/// application services join in M5.
#[derive(Debug)]
pub struct ApplicationContext {
    platform: PlatformInfo,
    _logging: LoggingGuard,
}

impl ApplicationContext {
    /// Initialize platform capabilities and logging exactly once.
    ///
    /// When file logging is enabled without an explicit directory, the
    /// platform-standard log directory is resolved and created here.
    pub fn init(logging: LoggingConfig) -> Result<Self, BootstrapError> {
        let platform = current_platform();

        let mut logging = logging;
        if logging.file_enabled && logging.directory.is_none() {
            let directories = SystemDirectories::new()?;
            let log_dir = directories.log_dir()?;
            ensure_directory(&log_dir)?;
            logging.directory = Some(log_dir);
        }

        let guard = init_logging(&logging)?;
        Ok(Self {
            platform,
            _logging: guard,
        })
    }

    /// Identified build platform.
    pub fn platform_info(&self) -> &PlatformInfo {
        &self.platform
    }
}
