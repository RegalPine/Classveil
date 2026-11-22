//! Desktop version output contract (WF-009): same BuildInfo source as CLI.

use std::process::Command;

fn run_desktop(arg: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_classveil-desktop"))
        .arg(arg)
        .output()
        .expect("desktop binary must run");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("utf8 stdout")
}

#[test]
fn version_display_matches_shared_build_info() {
    let expected = classveil_infrastructure::build_info();
    let stdout = run_desktop("--version");
    assert!(stdout.contains(&expected.product_version));
    assert!(stdout.contains(&expected.target));
}

#[test]
fn version_json_is_consistent_with_cli_source() {
    let stdout = run_desktop("--version-json");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    let expected = classveil_infrastructure::build_info();
    assert_eq!(value["product_version"], expected.product_version);
    assert_eq!(value["target"], expected.target);
    assert_eq!(value["profile"], expected.profile);
    assert_eq!(value["channel"], expected.channel);
}
