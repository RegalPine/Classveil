//! Application Bootstrap integration tests (JRX-M5-WF-101 §13, BOOT-001…014).
//!
//! Each test drives the real composition root over a temporary directory
//! (`ApplicationMode::Test`), so nothing touches the user data directory and
//! no test leaves residue. Failure injection uses malformed inputs (bad
//! config, traversal, unwritable paths, invalid log level) rather than mocks,
//! verifying the bootstrap never reaches `Ready` on a partial initialization.

use std::path::{Path, PathBuf};

use classveil_application::bootstrap::{
    ApplicationMode, ApplicationState, BootstrapOptions, DatabasePort, PipelineRuntimePort,
    TaskRuntimePort,
};
use classveil_infrastructure::{ApplicationBootstrap, BootstrapError};

/// Test options rooted at a fresh temporary directory.
fn test_options(dir: &Path) -> BootstrapOptions {
    BootstrapOptions::for_test(dir.to_path_buf())
}

/// Writes a config file and points the options at it.
fn with_config(dir: &Path, options: &mut BootstrapOptions, body: &str) -> PathBuf {
    let path = dir.join("application.toml");
    std::fs::write(&path, body).expect("write config");
    options.config_path = Some(path.clone());
    path
}

// BOOT-001: default configuration startup succeeds and materializes layout.
#[test]
fn boot_001_default_startup_reaches_ready() {
    let tmp = tempfile::tempdir().expect("temp");
    let context = ApplicationBootstrap::build(test_options(tmp.path())).expect("build");
    assert_eq!(context.lifecycle.state(), ApplicationState::Ready);
    assert!(context.lifecycle.can_submit());
    assert!(context.paths.data.is_dir());
    assert!(context.paths.artifacts.join("tasks").is_dir());
    assert!(context.paths.database.exists());
    // v6 adds project/input persistence on top of the task/result/artifact/diagnostic set.
    assert_eq!(context.database.schema_version(), 6);
    assert_eq!(context.task_runtime.worker_count(), 4);
    assert!(context.pipeline_runtime.recovery_enabled());
    context.shutdown(Default::default()).expect("shutdown");
}

// BOOT-002: an explicit configuration file is loaded and applied.
#[test]
fn boot_002_config_file_is_loaded() {
    let tmp = tempfile::tempdir().expect("temp");
    let mut options = test_options(tmp.path());
    with_config(
        tmp.path(),
        &mut options,
        "[runtime]\nmax_concurrent_tasks = 8\nshutdown_timeout_ms = 1234\n",
    );
    let context = ApplicationBootstrap::build(options).expect("build");
    assert_eq!(context.config.runtime.max_concurrent_tasks, 8);
    assert_eq!(context.config.runtime.shutdown_timeout_ms, 1234);
    assert_eq!(context.task_runtime.worker_count(), 8);
    context.shutdown(Default::default()).expect("shutdown");
}

// BOOT-003: an invalid configuration is rejected before any resource is built.
#[test]
fn boot_003_invalid_config_is_rejected() {
    let tmp = tempfile::tempdir().expect("temp");
    let mut options = test_options(tmp.path());
    with_config(
        tmp.path(),
        &mut options,
        "[runtime]\nmax_concurrent_tasks = 0\n",
    );
    let error = ApplicationBootstrap::build(options).expect_err("must reject");
    assert!(matches!(error, BootstrapError::Configuration(_)));
    assert_eq!(error.code(), "CV-APP-CFG-003");
    // No database file is created when validation fails first.
    assert!(!tmp.path().join("data").join("classveil.sqlite").exists());
}

// BOOT-004: a path override escaping the root is rejected in guarded test mode.
#[test]
fn boot_004_path_traversal_is_rejected() {
    let tmp = tempfile::tempdir().expect("temp");
    let mut options = test_options(tmp.path());
    with_config(
        tmp.path(),
        &mut options,
        "[storage]\nartifact_directory = \"/etc/classveil-artifacts\"\n",
    );
    let error = ApplicationBootstrap::build(options).expect_err("must reject traversal");
    assert!(matches!(error, BootstrapError::PathResolution(_)));
    assert_eq!(error.code(), "CV-APP-PTH-002");
}

// BOOT-005: database initialization failure is reported and does not panic.
#[test]
fn boot_005_database_failure_is_reported() {
    let tmp = tempfile::tempdir().expect("temp");
    let blocker = tmp.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").expect("write blocker");
    let mut options = test_options(tmp.path());
    // The database parent is a regular file, so SQLite cannot open it.
    options.database_path = Some(blocker.join("classveil.sqlite"));
    let error = ApplicationBootstrap::build(options).expect_err("must fail");
    assert!(matches!(error, BootstrapError::Database(_)));
    assert_eq!(error.code(), "CV-INF-DB-001");
}

// BOOT-006: artifact storage initialization failure is reported distinctly.
#[test]
fn boot_006_artifact_failure_is_reported() {
    let tmp = tempfile::tempdir().expect("temp");
    let blocker = tmp.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").expect("write blocker");
    let mut options = test_options(tmp.path());
    options.artifact_path = Some(blocker.join("artifacts"));
    let error = ApplicationBootstrap::build(options).expect_err("must fail");
    assert!(matches!(error, BootstrapError::ArtifactStorage(_)));
}

// BOOT-007: an invalid log level fails the logging stage.
#[test]
fn boot_007_logging_failure_is_reported() {
    let tmp = tempfile::tempdir().expect("temp");
    let mut options = test_options(tmp.path());
    with_config(
        tmp.path(),
        &mut options,
        "[logging]\nlevel = \"classveil=notalevel\"\n",
    );
    // Clear the explicit level so the invalid config value is not overridden.
    options.log_level = None;
    let error = ApplicationBootstrap::build(options).expect_err("must fail");
    assert!(matches!(error, BootstrapError::Logging(_)));
    assert_eq!(error.code(), "CV-INF-LOG-001");
}

// BOOT-008 / BOOT-009: Desktop and CLI share the same context shape and layout.
#[test]
fn boot_008_009_desktop_and_cli_share_context() {
    let tmp = tempfile::tempdir().expect("temp");

    let mut cli = test_options(tmp.path());
    cli.mode = ApplicationMode::Cli;
    let cli_ctx = ApplicationBootstrap::build(cli).expect("cli build");
    assert_eq!(cli_ctx.lifecycle.state(), ApplicationState::Ready);
    let database = cli_ctx.paths.database.clone();
    cli_ctx.shutdown(Default::default()).expect("shutdown");

    let mut desktop = test_options(tmp.path());
    desktop.mode = ApplicationMode::Desktop;
    let desktop_ctx = ApplicationBootstrap::build(desktop).expect("desktop build");
    assert_eq!(desktop_ctx.lifecycle.state(), ApplicationState::Ready);
    // Same layout derived from the same root; neither entry builds its own.
    assert_eq!(desktop_ctx.paths.database, database);
    desktop_ctx.shutdown(Default::default()).expect("shutdown");
}

// BOOT-012 / BOOT-013: repeated startup on the same data is safe and idempotent.
#[test]
fn boot_012_013_repeated_startup_is_safe() {
    let tmp = tempfile::tempdir().expect("temp");
    let first = ApplicationBootstrap::build(test_options(tmp.path())).expect("first");
    assert_eq!(first.database.schema_version(), 6);
    first.shutdown(Default::default()).expect("shutdown");

    // A restart reopens the same database and re-applies migrations safely.
    let second = ApplicationBootstrap::build(test_options(tmp.path())).expect("second");
    assert_eq!(second.database.schema_version(), 6);
    assert_eq!(second.lifecycle.state(), ApplicationState::Ready);
    second.shutdown(Default::default()).expect("shutdown");
}

// BOOT-014: test mode confines every derived path to the temporary root.
#[test]
fn boot_014_test_mode_is_confined_to_temp() {
    let tmp = tempfile::tempdir().expect("temp");
    let context = ApplicationBootstrap::build(test_options(tmp.path())).expect("build");
    for path in [
        &context.paths.data,
        &context.paths.artifacts,
        &context.paths.cache,
        &context.paths.logs,
        &context.paths.temporary,
        &context.paths.database,
    ] {
        assert!(
            path.starts_with(tmp.path()),
            "{path:?} must stay under the temporary root"
        );
    }
    context.shutdown(Default::default()).expect("shutdown");
}

// §4.3 precedence: an explicit option beats the configuration file.
#[test]
fn explicit_options_override_config_file() {
    let tmp = tempfile::tempdir().expect("temp");
    let mut options = test_options(tmp.path());
    with_config(tmp.path(), &mut options, "[logging]\nlevel = \"debug\"\n");
    options.log_level = Some(classveil_application::bootstrap::LogLevel::Warn);
    let context = ApplicationBootstrap::build(options).expect("build");
    assert_eq!(context.config.logging.level, "warn");
    context.shutdown(Default::default()).expect("shutdown");
}
