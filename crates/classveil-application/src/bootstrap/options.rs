//! Bootstrap input options (JRX-M5-WF-101 §4).
//!
//! `BootstrapOptions` carries only external startup inputs — never an
//! already-created infrastructure object. Concrete resources are assembled by
//! the composition root in Infrastructure.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Which presentation entry drives this bootstrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApplicationMode {
    /// The egui/eframe desktop application.
    Desktop,
    /// The `classveil` command-line application.
    Cli,
    /// In-process integration tests using temporary directories.
    Test,
}

/// Logging verbosity requested at the startup boundary (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLevel {
    /// Errors only.
    Error,
    /// Errors and warnings.
    Warn,
    /// Default operational visibility.
    Info,
    /// Verbose diagnostics.
    Debug,
    /// Trace-level diagnostics.
    Trace,
}

impl LogLevel {
    /// The `tracing_subscriber::EnvFilter` directive for this level.
    pub fn as_filter_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }
}

/// External startup inputs shared by Desktop and CLI (§4.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootstrapOptions {
    /// Presentation entry driving this bootstrap.
    pub mode: ApplicationMode,
    /// Explicit configuration file override.
    pub config_path: Option<PathBuf>,
    /// Explicit workspace directory override.
    pub workspace_path: Option<PathBuf>,
    /// Explicit data root override. It is reported and never populated: the
    /// session keeps its state in the process.
    pub data_path: Option<PathBuf>,
    /// Explicit log level override.
    pub log_level: Option<LogLevel>,
    /// Explicit database file override. Inert: it only shapes the reported path.
    pub database_path: Option<PathBuf>,
    /// Explicit artifact directory override. Inert: it only shapes the reported
    /// path.
    pub artifact_path: Option<PathBuf>,
    /// Whether the M4 source-recovery stages are enabled.
    pub enable_recovery: bool,
}

impl BootstrapOptions {
    /// Desktop defaults: platform user data directory, recovery enabled.
    pub fn for_desktop() -> Self {
        Self {
            mode: ApplicationMode::Desktop,
            ..Self::base()
        }
    }

    /// CLI defaults: platform user data directory, recovery enabled.
    pub fn for_cli() -> Self {
        Self {
            mode: ApplicationMode::Cli,
            ..Self::base()
        }
    }

    /// Test defaults rooted at a caller-provided temporary directory, so no
    /// test ever touches the real user data directory (§4.4).
    pub fn for_test(root: PathBuf) -> Self {
        Self {
            mode: ApplicationMode::Test,
            data_path: Some(root),
            // Console/file logging is left off in tests: the global tracing
            // subscriber can only be installed once per process.
            log_level: Some(LogLevel::Error),
            ..Self::base()
        }
    }

    fn base() -> Self {
        Self {
            mode: ApplicationMode::Test,
            config_path: None,
            workspace_path: None,
            data_path: None,
            log_level: None,
            database_path: None,
            artifact_path: None,
            enable_recovery: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_constructors_set_mode_and_recovery() {
        assert_eq!(
            BootstrapOptions::for_desktop().mode,
            ApplicationMode::Desktop
        );
        assert_eq!(BootstrapOptions::for_cli().mode, ApplicationMode::Cli);
        assert!(BootstrapOptions::for_cli().enable_recovery);
    }

    #[test]
    fn test_options_are_rooted_and_quiet() {
        let options = BootstrapOptions::for_test(PathBuf::from("/tmp/x"));
        assert_eq!(options.mode, ApplicationMode::Test);
        assert_eq!(options.data_path, Some(PathBuf::from("/tmp/x")));
        assert_eq!(options.log_level, Some(LogLevel::Error));
    }

    #[test]
    fn log_level_filter_strings_are_stable() {
        assert_eq!(LogLevel::Info.as_filter_str(), "info");
        assert_eq!(LogLevel::Trace.as_filter_str(), "trace");
    }
}
