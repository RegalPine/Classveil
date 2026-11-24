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
    assert!(stdout.contains(&expected.build_identifier));
}

/// JRX-TECH-018 §3.4: a released artifact must be able to report all eight version
/// identities. `--version-json` is the machine-readable surface of that promise,
/// so every item has to be present as a key (a genuinely unknown git field stays
/// visible as `null` instead of disappearing) and the values that a build always
/// knows have to agree with the library the binary was linked against.
#[test]
fn version_json_reports_the_eight_identity_fields() {
    let stdout = run_cli("--version-json");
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
    // 1.0.0-rc.1 is a preview release, never a stable one (JRX-TECH-018 §3.5).
    // The binary itself only claims a channel when it is a release build, so the
    // derivation is checked separately from the reported value.
    assert_eq!(
        classveil_infrastructure::channel_for_version(env!("CARGO_PKG_VERSION")),
        "preview"
    );
    if expected.profile == "release" {
        assert_eq!(value["channel"], "preview");
    }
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
