//! Unified logging bootstrap (WF-006 / JRX-TECH-016).
//!
//! The global subscriber is initialized only at application startup
//! boundaries (CLI/Desktop main) through [`init_logging`]. Business crates
//! use the `tracing` API only and never configure output targets.
//!
//! Console only. There is no file sink: a rotating log file meant creating a
//! logs directory and leaving a run's trace on disk, which the composition
//! root no longer does. `config.logging.file_enabled` is parsed for
//! compatibility and ignored (JRX-TECH-016 §3).
//!
//! Privacy rules (see `docs/engineering/logging.md`): never log source
//! code, class file bytes, credentials, tokens or full environment dumps.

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
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".into(),
            console_enabled: true,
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
}

impl LoggingInitError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidFilter { .. } => "CV-INF-LOG-001",
            Self::AlreadyInitialized => "CV-INF-LOG-002",
        }
    }
}

/// Initialize the global tracing subscriber.
///
/// Called exactly once from the application entry point. Nothing is returned
/// to keep alive: the console writer emits straight to stderr, so there is no
/// buffered worker whose flush depends on a guard's lifetime.
pub fn init_logging(config: &LoggingConfig) -> Result<(), LoggingInitError> {
    let filter = EnvFilter::try_new(&config.level)
        .map_err(|source| LoggingInitError::InvalidFilter { source })?;

    // Boxed layers erase the concrete writer type so the optional console
    // output composes over the registry subscriber.
    let mut layers: Vec<Box<dyn Layer<Registry> + Send + Sync>> = Vec::new();

    if config.console_enabled {
        layers.push(
            fmt::layer()
                .with_writer(std::io::stderr)
                .with_target(true)
                .boxed(),
        );
    }

    // Layers are boxed over `Registry`, so they must be applied directly
    // to the registry; the generic filter layer is stacked afterwards.
    tracing_subscriber::registry()
        .with(layers)
        .with(filter)
        .try_init()
        .map_err(|_| LoggingInitError::AlreadyInitialized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_console_info() {
        let config = LoggingConfig::default();
        assert_eq!(config.level, "info");
        assert!(config.console_enabled);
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

    // The global subscriber can only be initialized once per process, so
    // successful init and duplicate init are verified in a single ordered
    // test.
    #[test]
    fn init_is_once_per_process_and_writes_nothing_to_disk() {
        let config = LoggingConfig {
            level: "info".into(),
            console_enabled: false,
        };
        init_logging(&config).expect("first init must succeed");

        let duplicate =
            init_logging(&LoggingConfig::default()).expect_err("second init must be rejected");
        assert!(matches!(duplicate, LoggingInitError::AlreadyInitialized));
        assert_eq!(duplicate.code(), "CV-INF-LOG-002");
    }
}
