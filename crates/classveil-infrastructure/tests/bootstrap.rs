//! Composition root integration test (JRX-M5-WF-101 §11, §14).
//!
//! Runs in its own test process so the global tracing subscriber starts unset;
//! the console-logging path is exercised exactly once here.

use classveil_application::bootstrap::{ApplicationMode, BootstrapOptions, LogLevel};
use classveil_infrastructure::ApplicationBootstrap;

#[test]
fn bootstrap_wires_platform_identity_and_leaves_no_residue() {
    let temp = tempfile::tempdir().expect("temp dir");

    // A CLI-mode context rooted at the temp dir. `file_enabled = true` is written
    // into the config deliberately: the composition root parses it, validates it
    // and then ignores it, because opening a log file would mean creating a logs
    // directory.
    let config_path = temp.path().join("application.toml");
    std::fs::write(
        &config_path,
        "[logging]\nlevel = \"info\"\nconsole_enabled = false\nfile_enabled = true\n",
    )
    .expect("write config");

    let mut options = BootstrapOptions::for_test(temp.path().to_path_buf());
    options.mode = ApplicationMode::Cli;
    options.config_path = Some(config_path.clone());
    options.log_level = Some(LogLevel::Info);

    let context = ApplicationBootstrap::build(options).expect("bootstrap must succeed");

    // Platform identity is carried by the context; the integration test crate
    // must not depend on classveil-platform directly (architecture matrix), so
    // assert on the debug representation.
    let identity = format!("{:?}", context.platform_info());
    if cfg!(target_os = "macos") {
        assert!(identity.contains("MacOS"), "identity: {identity}");
    }
    if cfg!(target_os = "linux") {
        assert!(identity.contains("Linux"), "identity: {identity}");
    }
    if cfg!(target_os = "windows") {
        assert!(identity.contains("Windows"), "identity: {identity}");
    }

    tracing::info!(
        task_id = "bootstrap-test",
        stage = "bootstrap",
        "logging via composition root"
    );

    let debug = format!("{context:?}");
    assert!(
        debug.contains("store: \"memory\""),
        "the context must report what it stores in: {debug}"
    );

    drop(context);

    // Nothing but the config file the test itself wrote. No data root, no logs
    // directory, no database file, no artifact tree (§14, zero footprint).
    let entries: Vec<_> = std::fs::read_dir(temp.path())
        .expect("temp dir readable")
        .filter_map(Result::ok)
        .filter(|entry| entry.path() != config_path)
        .collect();
    let leftovers: Vec<_> = entries
        .iter()
        .map(|entry| entry.path().display().to_string())
        .collect();
    assert!(
        leftovers.is_empty(),
        "a run must create no file or directory of its own, found: {leftovers:?}"
    );
}
