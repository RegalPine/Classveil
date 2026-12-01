//! Application configuration model, validation and precedence merge
//! (JRX-M5-WF-101 §5, §4.3).
//!
//! Precedence: Explicit options > Environment overrides > Configuration file >
//! Built-in defaults. Validation runs before any infrastructure is created and
//! never silently substitutes a default for an invalid value.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::options::BootstrapOptions;

/// Configuration loading and validation failures (§5.6).
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The configuration file could not be read.
    #[error("configuration file could not be read: {path}")]
    Io {
        /// Offending path.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// The configuration file is not well-formed.
    #[error("configuration file is malformed: {path}")]
    Parse {
        /// Offending path.
        path: PathBuf,
        /// Parser message.
        reason: String,
    },
    /// A validated value is out of range or inconsistent.
    #[error("invalid configuration: {reason}")]
    Invalid {
        /// Human-readable validation failure.
        reason: String,
    },
}

impl ConfigError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "CV-APP-CFG-001",
            Self::Parse { .. } => "CV-APP-CFG-002",
            Self::Invalid { .. } => "CV-APP-CFG-003",
        }
    }
}

/// Top-level configuration (§5.1).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApplicationConfig {
    /// Application identity and directories.
    pub application: ApplicationSettings,
    /// Artifact and temporary storage paths (inert, never created).
    pub storage: StorageSettings,
    /// SQLite database settings (inert, no database is opened).
    pub database: DatabaseSettings,
    /// Task and pipeline runtime.
    pub runtime: RuntimeSettings,
    /// Logging.
    pub logging: LoggingSettings,
    /// Decompiler limits.
    pub decompiler: DecompilerSettings,
}

/// Application identity and directories (§5.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ApplicationSettings {
    /// Application name.
    pub name: String,
    /// Application version.
    pub version: String,
    /// Data root. Reported, and the default anchor for a manual export; the
    /// application stores nothing under it.
    pub data_directory: PathBuf,
    /// User workspace root.
    pub workspace_directory: PathBuf,
}

/// Artifact and temporary storage (§5.3). Inert since JRX-TECH-010 ADR-012: the
/// fields are parsed so an existing `application.toml` keeps loading, and the
/// directories only shape the paths `config path` reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageSettings {
    /// Artifact content root (reported only).
    pub artifact_directory: PathBuf,
    /// Temporary working directory.
    pub temporary_directory: PathBuf,
    /// Maximum accepted artifact size in bytes.
    pub maximum_artifact_size: u64,
}

/// SQLite database settings (§5.4). Inert since JRX-TECH-010 ADR-012: no database
/// is opened, migrated or created, and the fields exist so an older configuration
/// file still parses under `deny_unknown_fields`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseSettings {
    /// Database file path (shapes the reported path only; never opened).
    pub database_path: PathBuf,
    /// SQLite busy timeout in milliseconds (no effect).
    pub busy_timeout_ms: u64,
}

/// Task and pipeline runtime settings (§5.5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RuntimeSettings {
    /// Maximum concurrently running tasks.
    pub max_concurrent_tasks: usize,
    /// Bounded task queue capacity.
    pub task_queue_capacity: usize,
    /// Graceful shutdown wait bound in milliseconds.
    pub shutdown_timeout_ms: u64,
}

/// Logging settings (§5.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingSettings {
    /// `EnvFilter` directive.
    pub level: String,
    /// Write logs to the console (stderr).
    pub console_enabled: bool,
    /// Rotating log files. Inert since JRX-TECH-010 ADR-012: logging is console-only
    /// and no log file is ever opened.
    pub file_enabled: bool,
}

/// Decompiler limits (§5.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DecompilerSettings {
    /// Default target Java class-file version, when set.
    pub default_target_java_version: Option<u16>,
    /// Maximum accepted class file size in bytes.
    pub maximum_class_size: u64,
    /// Maximum accepted archive entry count.
    pub maximum_archive_entries: usize,
}

impl Default for ApplicationSettings {
    fn default() -> Self {
        Self {
            name: "Classveil".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            data_directory: PathBuf::new(),
            workspace_directory: PathBuf::new(),
        }
    }
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            artifact_directory: PathBuf::new(),
            temporary_directory: PathBuf::new(),
            maximum_artifact_size: 256 * 1024 * 1024,
        }
    }
}

impl Default for DatabaseSettings {
    fn default() -> Self {
        Self {
            database_path: PathBuf::new(),
            busy_timeout_ms: 5_000,
        }
    }
}

impl Default for RuntimeSettings {
    fn default() -> Self {
        Self {
            max_concurrent_tasks: 4,
            task_queue_capacity: 64,
            shutdown_timeout_ms: 5_000,
        }
    }
}

impl Default for LoggingSettings {
    fn default() -> Self {
        Self {
            level: "info".into(),
            console_enabled: true,
            file_enabled: false,
        }
    }
}

impl Default for DecompilerSettings {
    fn default() -> Self {
        Self {
            default_target_java_version: None,
            maximum_class_size: 64 * 1024 * 1024,
            maximum_archive_entries: 100_000,
        }
    }
}

impl ApplicationConfig {
    /// Loads an optional TOML file overlaying built-in defaults (§4.3).
    ///
    /// A missing file at `path` is an I/O error only when the caller supplied
    /// the path explicitly; `load_optional` treats absence as "no overlay".
    pub fn load_file(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        toml::from_str(&text).map_err(|error| ConfigError::Parse {
            path: path.to_path_buf(),
            reason: error.to_string(),
        })
    }

    /// Loads `path` when it exists, otherwise returns defaults.
    pub fn load_optional(path: &Path) -> Result<Self, ConfigError> {
        if path.exists() {
            Self::load_file(path)
        } else {
            Ok(Self::default())
        }
    }

    /// Applies environment overrides (CLASSVEIL_*) onto `self` (§4.3).
    pub fn apply_env(&mut self, env: &dyn Fn(&str) -> Option<String>) {
        if let Some(level) = env("CLASSVEIL_LOG_LEVEL") {
            self.logging.level = level;
        }
        if let Some(value) = env("CLASSVEIL_MAX_CONCURRENT_TASKS")
            && let Ok(parsed) = value.parse::<usize>()
        {
            self.runtime.max_concurrent_tasks = parsed;
        }
        if let Some(value) = env("CLASSVEIL_DATA_DIR") {
            self.application.data_directory = PathBuf::from(value);
        }
    }

    /// Applies explicit bootstrap options onto `self` (highest precedence).
    pub fn apply_options(&mut self, options: &BootstrapOptions) {
        if let Some(level) = options.log_level {
            self.logging.level = level.as_filter_str().to_string();
        }
        if let Some(data) = &options.data_path {
            self.application.data_directory = data.clone();
        }
        if let Some(workspace) = &options.workspace_path {
            self.application.workspace_directory = workspace.clone();
        }
        if let Some(database) = &options.database_path {
            self.database.database_path = database.clone();
        }
        if let Some(artifacts) = &options.artifact_path {
            self.storage.artifact_directory = artifacts.clone();
        }
    }

    /// Validates the resolved configuration (§5.6). Never mutates values.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |reason: &str| ConfigError::Invalid {
            reason: reason.to_string(),
        };
        if self.application.name.trim().is_empty() {
            return Err(invalid("application.name must not be empty"));
        }
        if self.runtime.max_concurrent_tasks == 0 {
            return Err(invalid("runtime.max_concurrent_tasks must be >= 1"));
        }
        if self.runtime.task_queue_capacity == 0 {
            return Err(invalid("runtime.task_queue_capacity must be >= 1"));
        }
        if self.runtime.shutdown_timeout_ms == 0 {
            return Err(invalid("runtime.shutdown_timeout_ms must be >= 1"));
        }
        if self.decompiler.maximum_class_size == 0 {
            return Err(invalid("decompiler.maximum_class_size must be >= 1"));
        }
        if self.decompiler.maximum_archive_entries == 0 {
            return Err(invalid("decompiler.maximum_archive_entries must be >= 1"));
        }
        if self.storage.maximum_artifact_size == 0 {
            return Err(invalid("storage.maximum_artifact_size must be >= 1"));
        }
        if self.logging.level.trim().is_empty() {
            return Err(invalid("logging.level must not be empty"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        let config = ApplicationConfig::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.runtime.max_concurrent_tasks, 4);
    }

    #[test]
    fn invalid_values_are_rejected_with_codes() {
        let mut config = ApplicationConfig::default();
        config.runtime.max_concurrent_tasks = 0;
        let error = config.validate().expect_err("must reject zero");
        assert_eq!(error.code(), "CV-APP-CFG-003");

        let mut config = ApplicationConfig::default();
        config.application.name = "  ".into();
        assert!(matches!(
            config.validate(),
            Err(ConfigError::Invalid { .. })
        ));
    }

    #[test]
    fn precedence_options_override_env_override_defaults() {
        let mut config = ApplicationConfig::default();
        config.apply_env(&|key| {
            if key == "CLASSVEIL_LOG_LEVEL" {
                Some("debug".into())
            } else {
                None
            }
        });
        assert_eq!(config.logging.level, "debug");

        let options = BootstrapOptions {
            log_level: Some(super::super::options::LogLevel::Trace),
            ..BootstrapOptions::for_cli()
        };
        config.apply_options(&options);
        assert_eq!(config.logging.level, "trace", "options beat env");
        assert!(config.validate().is_ok());
    }

    #[test]
    fn malformed_toml_is_reported() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("bad.toml");
        std::fs::write(&path, "this is not = valid = toml").expect("write");
        let error = ApplicationConfig::load_file(&path).expect_err("must fail");
        assert_eq!(error.code(), "CV-APP-CFG-002");
    }

    #[test]
    fn missing_optional_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("absent.toml");
        let config = ApplicationConfig::load_optional(&path).expect("defaults");
        assert_eq!(config, ApplicationConfig::default());
    }

    #[test]
    fn valid_toml_overlay_is_parsed() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("application.toml");
        std::fs::write(
            &path,
            "[runtime]\nmax_concurrent_tasks = 8\nshutdown_timeout_ms = 1000\n",
        )
        .expect("write");
        let config = ApplicationConfig::load_file(&path).expect("parse");
        assert_eq!(config.runtime.max_concurrent_tasks, 8);
        assert_eq!(config.runtime.shutdown_timeout_ms, 1000);
        // Untouched sections keep defaults.
        assert_eq!(config.application.name, "Classveil");
    }
}
