//! Application Bootstrap integration tests (JRX-M5-WF-101 §13, BOOT-001…014).
//!
//! Each test drives the real composition root over a temporary directory
//! (`ApplicationMode::Test`), so nothing touches the user data directory.
//! Failure injection uses malformed inputs (bad config, traversal, invalid log
//! level) rather than mocks, verifying the bootstrap never reaches `Ready` on a
//! partial initialization.
//!
//! BOOT-005/006 asserted that a database or artifact-store failure surfaced as its
//! own error variant. There is no store to fail any more, so those cases now
//! assert the opposite and stronger property: an unusable path in the options is
//! inert, the build succeeds, and the tree stays empty.

use std::path::{Path, PathBuf};

use classveil_application::bootstrap::{
    ApplicationMode, ApplicationState, BootstrapOptions, LogLevel, PipelineRuntimePort,
    TaskRuntimePort,
};
use classveil_application::dto::CreateProjectRequest;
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

// BOOT-001: default configuration startup succeeds and creates nothing.
#[test]
fn boot_001_default_startup_reaches_ready_without_touching_disk() {
    let tmp = tempfile::tempdir().expect("temp");
    let context = ApplicationBootstrap::build(test_options(tmp.path())).expect("build");
    assert_eq!(context.lifecycle.state(), ApplicationState::Ready);
    assert!(context.lifecycle.can_submit());
    // The layout is derived for reporting only. No directory, no database file.
    // `paths.data` is the test root the harness itself created, so the paths a
    // store would have needed are the ones named here — and the entry count below
    // is what proves none of them was made.
    assert!(!context.paths.database.exists());
    assert!(!context.paths.artifacts.exists());
    assert!(!context.paths.logs.exists());
    assert!(!context.paths.cache.exists());
    assert!(!context.paths.temporary.exists());
    assert_eq!(
        std::fs::read_dir(tmp.path())
            .expect("temp readable")
            .count(),
        0,
        "a startup must leave no file or directory behind"
    );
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

// BOOT-005 / BOOT-006: an unusable database or artifact path is inert. Those
// options still parse — an existing config file must keep loading — but no store
// consumes them any more, so startup must succeed rather than fail.
#[test]
fn boot_005_006_store_paths_are_inert() {
    let tmp = tempfile::tempdir().expect("temp");
    let blocker = tmp.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").expect("write blocker");
    let mut options = test_options(tmp.path());
    options.database_path = Some(blocker.join("classveil.sqlite"));
    options.artifact_path = Some(blocker.join("artifacts"));
    let context = ApplicationBootstrap::build(options).expect("no store means no store failure");
    assert_eq!(context.lifecycle.state(), ApplicationState::Ready);
    context.shutdown(Default::default()).expect("shutdown");
    // The blocker file is untouched and nothing was created under it.
    assert_eq!(
        std::fs::read(&blocker).expect("read blocker"),
        b"not a directory"
    );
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
    let data = cli_ctx.paths.data.clone();
    cli_ctx.shutdown(Default::default()).expect("shutdown");

    let mut desktop = test_options(tmp.path());
    desktop.mode = ApplicationMode::Desktop;
    let desktop_ctx = ApplicationBootstrap::build(desktop).expect("desktop build");
    assert_eq!(desktop_ctx.lifecycle.state(), ApplicationState::Ready);
    // Same layout derived from the same root; neither entry builds its own.
    assert_eq!(desktop_ctx.paths.data, data);
    desktop_ctx.shutdown(Default::default()).expect("shutdown");
}

// BOOT-012 / BOOT-013: repeated startup is safe, and a restart sees no history.
#[test]
fn boot_012_013_a_restart_starts_empty() {
    let tmp = tempfile::tempdir().expect("temp");
    let first = ApplicationBootstrap::build(test_options(tmp.path())).expect("first");
    first
        .services
        .project
        .create_project(CreateProjectRequest {
            name: "carried over?".into(),
            description: None,
            workspace_path: None,
        })
        .expect("project created");
    assert_eq!(
        first
            .services
            .project
            .list_projects(Default::default())
            .expect("list")
            .total,
        1
    );
    first.shutdown(Default::default()).expect("shutdown");
    drop(first);

    // The second process derives the same layout from the same root, finds
    // nothing there, and starts with an empty store.
    let second = ApplicationBootstrap::build(test_options(tmp.path())).expect("second");
    assert_eq!(second.lifecycle.state(), ApplicationState::Ready);
    assert_eq!(
        second
            .services
            .project
            .list_projects(Default::default())
            .expect("list")
            .total,
        0,
        "nothing survives a restart"
    );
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
    options.log_level = Some(LogLevel::Warn);
    let context = ApplicationBootstrap::build(options).expect("build");
    assert_eq!(context.config.logging.level, "warn");
    context.shutdown(Default::default()).expect("shutdown");
}
