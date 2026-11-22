//! CLI version output contract (WF-009 / M0-ACCEPT-001 section 7.6).

use std::process::Command;

fn run_cli(arg: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_classveil"))
        .arg(arg)
        .output()
        .expect("cli binary must run");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("utf8 stdout")
}

#[test]
fn version_display_matches_shared_build_info() {
    let expected = classveil_infrastructure::build_info();
    let stdout = run_cli("--version");
    assert!(stdout.contains(&expected.product_version));
    assert!(stdout.contains(&expected.target));
}

#[test]
fn version_json_is_valid_and_consistent_with_library() {
    let stdout = run_cli("--version-json");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    let expected = classveil_infrastructure::build_info();
    assert_eq!(value["product_version"], expected.product_version);
    assert_eq!(value["target"], expected.target);
    assert_eq!(value["profile"], expected.profile);
    assert_eq!(value["channel"], expected.channel);
    // Logs must not leak into machine-readable stdout.
    assert!(!stdout.contains("INFO"));
    assert!(!stdout.contains("classveil cli started"));
}
