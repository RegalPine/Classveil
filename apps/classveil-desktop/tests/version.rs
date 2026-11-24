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
    assert!(stdout.contains(&expected.build_identifier));
}

/// JRX-TECH-018 §3.4, asserted on the desktop binary as well: the two entry points
/// read the same `BuildInfo`, so an identity that only the CLI reports is a
/// packaging defect of the desktop artifact, not a test-harness difference.
#[test]
fn version_json_reports_the_eight_identity_fields() {
    let stdout = run_desktop("--version-json");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("valid JSON");
    let expected = classveil_infrastructure::build_info();
    for field in [
        "product_version",
        "component_version",
        "build_identifier",
        "git_commit",
        "build_timestamp",
        "target",
        "rustc_version",
        "channel",
    ] {
        assert!(
            value.get(field).is_some(),
            "§3.4 identity {field} missing from --version-json: {stdout}"
        );
    }
    assert_eq!(value["product_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["component_version"], expected.component_version);
    assert_eq!(value["build_identifier"], expected.build_identifier);
    assert_eq!(
        value["build_timestamp"].as_str(),
        expected.build_timestamp.as_deref()
    );
    assert_eq!(
        value["rustc_version"].as_str(),
        expected.rustc_version.as_deref()
    );
    assert_eq!(value["channel"], expected.channel);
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
