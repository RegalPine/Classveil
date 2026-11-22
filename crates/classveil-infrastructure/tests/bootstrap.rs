//! Composition root integration tests (WF-008 / M0-ACCEPT-001 section 2.2).
//!
//! Runs in a separate test process so the global subscriber starts unset.
//! The global subscriber can only be initialized once per process, so all
//! bootstrap assertions live in a single ordered test.

use classveil_infrastructure::{ApplicationContext, LoggingConfig};

#[test]
fn bootstrap_wires_platform_directories_and_logging() {
    let temp = tempfile::tempdir().expect("temp dir");
    let config = LoggingConfig {
        console_enabled: false,
        file_enabled: true,
        directory: Some(temp.path().to_path_buf()),
        ..LoggingConfig::default()
    };
    let context = ApplicationContext::init(config).expect("bootstrap must succeed");

    // Platform identity is carried by the context; the integration test
    // crate must not depend on classveil-platform directly (architecture
    // matrix), so assert on the debug representation.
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

    // Duplicate startup must be rejected, not panic.
    let duplicate =
        ApplicationContext::init(LoggingConfig::default()).expect_err("second bootstrap must fail");
    assert_eq!(duplicate.code(), "CV-INF-LOG-002");

    drop(context);
    let entries: Vec<_> = std::fs::read_dir(temp.path())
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
