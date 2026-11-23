//! Composition root integration test (JRX-M5-WF-101 §11, §14).
//!
//! Runs in its own test process so the global tracing subscriber starts
//! unset; the file-logging path is exercised exactly once here.

use classveil_application::bootstrap::{ApplicationMode, BootstrapOptions, LogLevel};
use classveil_infrastructure::ApplicationBootstrap;

#[test]
fn bootstrap_wires_platform_identity_and_file_logging() {
    let temp = tempfile::tempdir().expect("temp dir");

    // A CLI-mode context rooted at the temp dir with file logging enabled,
    // so the composition root installs the global subscriber and writes to
    // <root>/data/logs.
    let config_path = temp.path().join("application.toml");
    std::fs::write(
        &config_path,
        "[logging]\nlevel = \"info\"\nconsole_enabled = false\nfile_enabled = true\n",
    )
    .expect("write config");

    let mut options = BootstrapOptions::for_test(temp.path().to_path_buf());
    options.mode = ApplicationMode::Cli;
    options.config_path = Some(config_path);
    // for_test defaults to Error; this test asserts an info event is written.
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
        "file logging via composition root"
    );

    let logs = context.paths.logs.clone();
    // Dropping the context flushes the non-blocking file writer.
    drop(context);

    let entries: Vec<_> = std::fs::read_dir(&logs)
        .expect("log dir")
        .filter_map(Result::ok)
        .collect();
    assert!(!entries.is_empty(), "rolling log file must be created");
    let mut content = String::new();
    for entry in entries {
        content.push_str(&std::fs::read_to_string(entry.path()).expect("log readable"));
    }
    assert!(content.contains("bootstrap-test"));
}
