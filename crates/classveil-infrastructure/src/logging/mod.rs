//! Unified logging bootstrap (WF-006 / JRX-TECH-016).
//!
//! The global subscriber is initialized only at application startup
//! boundaries (CLI/Desktop main) through [`init_logging`]. Business crates
//! use the `tracing` API only and never configure output targets.
//!
//! Privacy rules (see `docs/engineering/logging.md`): never log source
//! code, class file bytes, credentials, tokens or full environment dumps.

use std::path::PathBuf;

use thiserror::Error;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, fmt, registry::Registry};

/// Logging configuration shared by CLI and Desktop.
#[derive(Debug, Clone)]
pub struct LoggingConfig {
    /// `EnvFilter` directive, e.g. "info" or "classveil_engine=debug,info".
    pub level: String,
    /// Write human-readable logs to stderr (stdout stays reserved for
    /// machine-readable results).
    pub console_enabled: bool,
    /// Write daily-rotating log files; requires `directory`.
    pub file_enabled: bool,
    /// Log directory; resolved via Platform directories at the composition
    /// root. Required when `file_enabled` is true.
    pub directory: Option<PathBuf>,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".into(),
            console_enabled: true,
            file_enabled: false,
            directory: None,
        }
    }
}

/// Logging initialization failures.
#[derive(Debug, Error)]
pub enum LoggingInitError {
    /// The filter directive could not be parsed.
    #[error("Invalid logging filter directive")]
    InvalidFilter {
        /// Original parse error.
        #[source]
        source: tracing_subscriber::filter::ParseError,
    },

    /// A global subscriber was already initialized in this process.
    #[error("Logging is already initialized")]
    AlreadyInitialized,

    /// File output was requested without a directory.
    #[error("File logging requires a log directory")]
    DirectoryMissing,
}

impl LoggingInitError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidFilter { .. } => "CV-INF-LOG-001",
            Self::AlreadyInitialized => "CV-INF-LOG-002",
            Self::DirectoryMissing => "CV-INF-LOG-003",
        }
    }
}

/// Keeps the non-blocking file writer alive. Drop flushes pending logs.
#[derive(Debug)]
#[must_use = "dropping the guard immediately flushes and stops file logging"]
pub struct LoggingGuard {
    _file_worker: Option<tracing_appender::non_blocking::WorkerGuard>,
}

/// Initialize the global tracing subscriber.
///
/// Called exactly once from the application entry point. When the log
/// directory cannot be prepared, file output degrades to a short stderr
/// diagnostic instead of failing the application (WF-006 section 9.3).
pub fn init_logging(config: &LoggingConfig) -> Result<LoggingGuard, LoggingInitError> {
    let filter = EnvFilter::try_new(&config.level)
        .map_err(|source| LoggingInitError::InvalidFilter { source })?;

    // Boxed layers erase the concrete writer type so optional console and
    // file outputs compose uniformly over the registry subscriber.
    let mut layers: Vec<Box<dyn Layer<Registry> + Send + Sync>> = Vec::new();

    if config.console_enabled {
        layers.push(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_target(true)
                .boxed(),
        );
    }

    let mut file_worker = None;
    if config.file_enabled {
        let directory = config
            .directory
            .as_ref()
            .ok_or(LoggingInitError::DirectoryMissing)?;
        match prepare_file_layer(directory) {
            Ok((layer, guard)) => {
                file_worker = Some(guard);
                layers.push(layer);
            }
            Err(reason) => {
                // Degradation: never terminate the application because the
                // log directory is unavailable; report once on stderr.
                eprintln!("classveil: file logging disabled ({reason}); continuing with console");
            }
        }
    }

    // Layers are boxed over `Registry`, so they must be applied directly
    // to the registry; the generic filter layer is stacked afterwards.
    tracing_subscriber::registry()
        .with(layers)
        .with(filter)
        .try_init()
        .map_err(|_| LoggingInitError::AlreadyInitialized)?;

    Ok(LoggingGuard {
        _file_worker: file_worker,
    })
}

fn prepare_file_layer(
    directory: &std::path::Path,
) -> Result<
    (
        Box<dyn Layer<Registry> + Send + Sync>,
        tracing_appender::non_blocking::WorkerGuard,
    ),
    String,
> {
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("directory not writable: {error}"))?;
    let appender = tracing_appender::rolling::daily(directory, "classveil.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let layer = fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .boxed();
    Ok((layer, guard))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_console_info() {
        let config = LoggingConfig::default();
        assert_eq!(config.level, "info");
        assert!(config.console_enabled);
        assert!(!config.file_enabled);
        assert!(config.directory.is_none());
    }

    #[test]
    fn invalid_filter_is_rejected_before_init() {
        let config = LoggingConfig {
            // A bare word is a valid target directive; an unknown level
            // name after '=' is a genuine parse error.
            level: "classveil=notalevel".into(),
            ..LoggingConfig::default()
        };
        let error = init_logging(&config).expect_err("invalid directive must fail");
        assert!(matches!(error, LoggingInitError::InvalidFilter { .. }));
        assert_eq!(error.code(), "CV-INF-LOG-001");
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn file_logging_requires_directory() {
        let config = LoggingConfig {
            file_enabled: true,
            directory: None,
            ..LoggingConfig::default()
        };
        let error = init_logging(&config).expect_err("directory must be required");
        assert!(matches!(error, LoggingInitError::DirectoryMissing));
        assert_eq!(error.code(), "CV-INF-LOG-003");
    }

    // The global subscriber can only be initialized once per process, so
    // successful init, duplicate init and file output are verified in a
    // single ordered test.
    #[test]
    fn init_once_write_file_and_reject_duplicate() {
        let temp = tempfile::tempdir().expect("temp dir");
        let config = LoggingConfig {
            level: "info".into(),
            console_enabled: false,
            file_enabled: true,
            directory: Some(temp.path().to_path_buf()),
        };
        let guard = init_logging(&config).expect("first init must succeed");

        tracing::info!(
            task_id = "task-test-001",
            error_code = "CV-ENG-PAR-001",
            stage = "bytecode_parsing",
            "class analysis started"
        );

        let duplicate =
            init_logging(&LoggingConfig::default()).expect_err("second init must be rejected");
        assert!(matches!(duplicate, LoggingInitError::AlreadyInitialized));
        assert_eq!(duplicate.code(), "CV-INF-LOG-002");

        // Flush the non-blocking writer, then verify structured fields.
        drop(guard);
        let entries: Vec<_> = std::fs::read_dir(temp.path())
            .expect("log dir readable")
            .filter_map(Result::ok)
            .collect();
        assert!(!entries.is_empty(), "a rolling log file must exist");
        let mut content = String::new();
        for entry in entries {
            content.push_str(&std::fs::read_to_string(entry.path()).expect("log readable"));
        }
        assert!(content.contains("task-test-001"));
        assert!(content.contains("CV-ENG-PAR-001"));
        assert!(content.contains("bytecode_parsing"));
        assert!(content.contains("class analysis started"));
    }

    #[test]
    fn unwritable_directory_degrades_without_failing() {
        // Runs after the ordered init test only if the subscriber is not
        // yet set; degradation happens before try_init, so the check is
        // independent of global state.
        let temp = tempfile::tempdir().expect("temp dir");
        let blocker = temp.path().join("blocker");
        std::fs::write(&blocker, b"not a directory").expect("write blocker file");
        let result = prepare_file_layer(&blocker);
        assert!(result.is_err(), "a regular file is not a log directory");
    }
}
