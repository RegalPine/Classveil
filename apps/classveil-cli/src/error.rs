//! CLI error model, exit-code policy and error mapping
//! (JRX-M5-WF-109 §15, §19).

use classveil_application::error::ApplicationError;
use classveil_infrastructure::BootstrapError;

/// Exit code constants (§15.1). These are a published contract (§15.3).
pub mod exit {
    /// Command succeeded.
    pub const SUCCESS: i32 = 0;
    /// Unclassified error.
    pub const GENERAL: i32 = 1;
    /// Invalid arguments.
    pub const INVALID_ARGS: i32 = 2;
    /// Configuration error.
    pub const CONFIG: i32 = 3;
    /// Input error.
    pub const INPUT: i32 = 4;
    /// Task execution failed.
    pub const TASK_FAILED: i32 = 5;
    /// Task was cancelled.
    pub const CANCELLED: i32 = 6;
    /// Resource limit reached.
    pub const RESOURCE_LIMIT: i32 = 7;
    /// Artifact unavailable or export failed.
    pub const ARTIFACT: i32 = 8;
    /// Persistence or integrity problem.
    pub const DATA_INTEGRITY: i32 = 9;
    /// Internal error.
    pub const INTERNAL: i32 = 10;
    /// Partial result under `--require-complete` (§15.2 extension).
    pub const PARTIAL: i32 = 11;
}

/// The stable CLI error surfaced to users and scripts (§19.1).
#[derive(Debug, Clone)]
pub struct CliError {
    /// Stable business error code (never fabricated here).
    pub code: String,
    /// User-facing message; never an internal stack trace (§19.2).
    pub message: String,
    /// Process exit code (§15.1).
    pub exit_code: i32,
    /// Whether a retry could plausibly succeed (§15.1 retryable flag).
    pub retryable: bool,
}

impl CliError {
    /// A hand-built error for argument/pre-flight failures.
    pub fn new(code: impl Into<String>, message: impl Into<String>, exit_code: i32) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            exit_code,
            retryable: false,
        }
    }

    /// Maps an `ApplicationError` onto a `CliError` (§19.1).
    ///
    /// The stable code is preserved from the source; the message comes from
    /// the shared user-facing presentation model, never the debug chain.
    pub fn from_app(error: &ApplicationError) -> Self {
        Self {
            code: error.code().to_string(),
            message: error.to_user_facing().message,
            exit_code: app_exit_code(error),
            retryable: error.retryable(),
        }
    }
}

/// Exit-code selection keyed on the error *category*, not the stringified
/// message (§15.1, §19.2).
fn app_exit_code(error: &ApplicationError) -> i32 {
    match error {
        ApplicationError::Cancelled => exit::CANCELLED,
        ApplicationError::TimedOut => exit::TASK_FAILED,
        ApplicationError::ResourceLimited { .. } => exit::RESOURCE_LIMIT,
        ApplicationError::Validation { .. } => exit::INVALID_ARGS,
        ApplicationError::NotFound { .. } => exit::GENERAL,
        ApplicationError::Conflict { .. } => exit::GENERAL,
        ApplicationError::Storage { .. } => exit::ARTIFACT,
        ApplicationError::Repository { .. } => exit::DATA_INTEGRITY,
        ApplicationError::Internal { .. } => exit::INTERNAL,
        ApplicationError::Engine(..) => exit::TASK_FAILED,
        ApplicationError::Domain(..) => exit::INPUT,
        ApplicationError::Runtime { .. } => exit::GENERAL,
        ApplicationError::OperationFailed | ApplicationError::PortFailed { .. } => exit::GENERAL,
    }
}

impl From<&ApplicationError> for CliError {
    fn from(error: &ApplicationError) -> Self {
        Self::from_app(error)
    }
}

impl From<ApplicationError> for CliError {
    fn from(error: ApplicationError) -> Self {
        Self::from_app(&error)
    }
}

impl From<&BootstrapError> for CliError {
    /// A bootstrap failure is a startup/configuration boundary error (§4).
    fn from(error: &BootstrapError) -> Self {
        let code = error.code();
        let exit_code = if code.starts_with("CV-INF-CFG") || code.contains("CFG") {
            exit::CONFIG
        } else {
            exit::INTERNAL
        };
        Self {
            code: code.to_string(),
            message: error.to_string(),
            exit_code,
            retryable: false,
        }
    }
}
