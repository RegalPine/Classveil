//! CLI error model, exit-code policy and error mapping
//! (JRX-M5-WF-109 §15, §19).

use classveil_application::error::ApplicationError;
use classveil_infrastructure::BootstrapError;

/// Exit code constants, frozen against JRX-TECH-014 §8.2 by M6-WF-04. These
/// are the published contract (§8.3): the *numbers* are stable across V1 and
/// carry the documented meanings — never re-purpose one for another error.
pub mod exit {
    /// Command succeeded (0 SUCCESS).
    pub const SUCCESS: i32 = 0;
    /// Unclassified error (1 GENERAL_ERROR).
    pub const GENERAL: i32 = 1;
    /// Invalid arguments (2 ARGUMENT_ERROR).
    pub const INVALID_ARGS: i32 = 2;
    /// Input file or data error (3 INPUT_ERROR).
    pub const INPUT: i32 = 3;
    /// Configuration error (4 CONFIGURATION_ERROR).
    pub const CONFIG: i32 = 4;
    /// Storage / artifact read-write error (5 STORAGE_ERROR).
    pub const STORAGE: i32 = 5;
    /// Task execution or analysis failure (6 ANALYSIS_ERROR).
    pub const ANALYSIS: i32 = 6;
    /// Resource limit reached (7 RESOURCE_ERROR).
    pub const RESOURCE_LIMIT: i32 = 7;
    /// Task was cancelled (8 CANCELLED).
    pub const CANCELLED: i32 = 8;
    /// Partial result under `--require-complete` (9 PARTIAL_SUCCESS).
    pub const PARTIAL: i32 = 9;
    /// Object does not exist (10 NOT_FOUND).
    pub const NOT_FOUND: i32 = 10;
    /// Integrity verification failed (11 INTEGRITY_ERROR).
    pub const DATA_INTEGRITY: i32 = 11;
    /// Internal error (12 INTERNAL_ERROR).
    pub const INTERNAL: i32 = 12;

    /// Deprecated alias kept so export sites read by their domain word;
    /// resolves to the §8.2 STORAGE number above.
    pub const ARTIFACT: i32 = STORAGE;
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
/// message (§8.2/§8.3). Every mapping name below is documented in
/// docs/engineering/contracts/cli-contract-v1.md.
fn app_exit_code(error: &ApplicationError) -> i32 {
    match error {
        ApplicationError::Cancelled => exit::CANCELLED,
        ApplicationError::TimedOut => exit::ANALYSIS,
        ApplicationError::ResourceLimited { .. } => exit::RESOURCE_LIMIT,
        ApplicationError::Validation { .. } => exit::INVALID_ARGS,
        ApplicationError::NotFound { .. } => exit::NOT_FOUND,
        ApplicationError::Conflict { .. } => exit::GENERAL,
        ApplicationError::Storage { .. } => exit::STORAGE,
        ApplicationError::Repository { .. } => exit::DATA_INTEGRITY,
        ApplicationError::Internal { .. } => exit::INTERNAL,
        ApplicationError::Engine(..) => exit::ANALYSIS,
        ApplicationError::Domain(..) => exit::INPUT,
        ApplicationError::Runtime { .. } => exit::ANALYSIS,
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

#[cfg(test)]
mod tests {
    use super::*;
    use classveil_application::bootstrap::config::ConfigError;

    fn boxed(text: &str) -> Box<dyn std::error::Error + Send + Sync> {
        Box::new(std::io::Error::other(text))
    }

    /// JRX-TECH-014 §8.2 / contracts/cli-contract-v1.md：每个错误类必
    /// 须落在发布过的退出码上，不得互相代理。`Domain`/`Engine` 两个变体需要
    /// CLI 不依赖的 crate（JRX-TECH-003 分界），由端到端测试覆盖 3/6。
    #[test]
    fn every_error_category_maps_to_its_published_exit_code() {
        let cases: Vec<(ApplicationError, i32, &str)> = vec![
            (
                ApplicationError::OperationFailed,
                exit::GENERAL,
                "CV-APP-OPS-001",
            ),
            (
                ApplicationError::Cancelled,
                exit::CANCELLED,
                "CV-APP-OPS-002",
            ),
            (ApplicationError::TimedOut, exit::ANALYSIS, "CV-APP-OPS-003"),
            (
                ApplicationError::PortFailed {
                    operation: "export".to_string(),
                    source: boxed("port"),
                },
                exit::GENERAL,
                "CV-APP-PRT-001",
            ),
            (
                ApplicationError::Validation {
                    reason: "bad scope".to_string(),
                },
                exit::INVALID_ARGS,
                "CV-APP-VAL-001",
            ),
            (
                ApplicationError::NotFound {
                    entity: "project",
                    id: "p-1".to_string(),
                },
                exit::NOT_FOUND,
                "CV-APP-NOT-001",
            ),
            (
                ApplicationError::Conflict {
                    reason: "already open".to_string(),
                },
                exit::GENERAL,
                "CV-APP-CNF-001",
            ),
            (
                ApplicationError::Repository {
                    operation: "task.insert".to_string(),
                    source: boxed("repo"),
                },
                exit::DATA_INTEGRITY,
                "CV-APP-REPO-001",
            ),
            (
                ApplicationError::Storage {
                    operation: "artifact.write".to_string(),
                    source: boxed("storage"),
                },
                exit::STORAGE,
                "CV-APP-STO-001",
            ),
            (
                ApplicationError::Runtime {
                    reason: "queue full".to_string(),
                },
                exit::ANALYSIS,
                "CV-APP-RUN-001",
            ),
            (
                ApplicationError::ResourceLimited {
                    reason: "memory budget".to_string(),
                },
                exit::RESOURCE_LIMIT,
                "CV-APP-RES-001",
            ),
            (
                ApplicationError::Internal {
                    reason: "invariant".to_string(),
                },
                exit::INTERNAL,
                "CV-APP-INT-001",
            ),
        ];
        assert_eq!(cases.len(), 12, "Domain/Engine stay end-to-end only");
        for (error, expected, code) in cases {
            let cli = CliError::from_app(&error);
            assert_eq!(cli.exit_code, expected, "{} -> {}", error, expected);
            assert_eq!(cli.code, code, "stable code must be preserved");
            assert_eq!(cli.retryable, error.retryable());
            assert!(
                !cli.message.is_empty(),
                "{}: a user message is required",
                code
            );
        }
    }

    /// 退出码集必须恰为文档化的 0–12 十三个取值，无重叠、无凭空新增。
    #[test]
    fn exit_code_constants_are_the_frozen_set() {
        let mut codes = [
            exit::SUCCESS,
            exit::GENERAL,
            exit::INVALID_ARGS,
            exit::INPUT,
            exit::CONFIG,
            exit::STORAGE,
            exit::ANALYSIS,
            exit::RESOURCE_LIMIT,
            exit::CANCELLED,
            exit::PARTIAL,
            exit::NOT_FOUND,
            exit::DATA_INTEGRITY,
            exit::INTERNAL,
        ];
        codes.sort_unstable();
        assert_eq!(codes, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        // ARTIFACT 是存储的领域别名，不是第十四个码。
        assert_eq!(exit::ARTIFACT, exit::STORAGE);
    }

    #[test]
    fn bootstrap_configuration_failures_are_config_errors() {
        let config = BootstrapError::Configuration(ConfigError::Invalid {
            reason: "worker count must be positive".to_string(),
        });
        let cli = CliError::from(&config);
        assert_eq!(cli.exit_code, exit::CONFIG, "{}", cli.code);
        assert!(!cli.retryable);
        assert!(
            cli.message.contains("invalid configuration"),
            "{}",
            cli.message
        );
    }

    #[test]
    fn non_configuration_bootstrap_failures_are_internal() {
        let assembly = BootstrapError::ServiceAssembly("missing analysis port".to_string());
        let cli = CliError::from(&assembly);
        assert_eq!(cli.exit_code, exit::INTERNAL);
        assert_eq!(cli.code, "CV-INF-BOOT-001");
    }

    #[test]
    fn hand_built_errors_default_to_not_retryable() {
        let cli = CliError::new(
            "CV-CLI-ARG-001",
            "--output needs a value",
            exit::INVALID_ARGS,
        );
        assert_eq!(cli.exit_code, exit::INVALID_ARGS);
        assert!(!cli.retryable);
    }
}
