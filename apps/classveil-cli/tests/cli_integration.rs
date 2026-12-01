//! End-to-end CLI integration tests (JRX-M5-WF-109 §21.4, CLI-001…020).
//!
//! Each test drives the real `classveil` binary against an isolated `--home`
//! data root, exercising the published contract: the JSON envelope (§14.2),
//! exit codes (§15), stream isolation (§14.4) and the one-shot workflow from a
//! class path to Java files on disk. Nothing is mocked — these are the
//! black-box assertions a script or Agent Skill would rely on (§23).
//!
//! The IDs CLI-001…CLI-020 are kept so §21.4 stays traceable. Six of them
//! originally pinned the project / task / artifact / diagnostic layer; that layer
//! is no longer on the CLI surface, and a test id must not be deleted just because
//! its subject was, so each one now pins the surviving behaviour that replaced it
//! and says so in its header comment.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The compiled CLI binary under test.
fn bin() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_classveil"))
}

/// Absolute path to a Java 8 corpus class at the repository root.
fn corpus_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8")
        .join(format!("{name}.class"))
}

/// A class declaring `package com.example`, for the export-layout assertions.
fn packaged_class() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/pkg/com/example/Greeter.class")
}

/// Absolute path to a corpus class compiled without `-g`.
///
/// Where a test needs a run that *stays* `Partial`, this is the input to use:
/// with no `LocalVariableTable` the recovery has to report its locals as
/// unrecovered (AC-021), so the outcome is a property of the input and not of the
/// engine's current fidelity. A class chosen for its fidelity gaps turns
/// `Complete` the day one is fixed, which is what `java8/Switches.class` did.
fn nodebug_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8-nodebug")
        .join(format!("{name}.class"))
}

/// A captured CLI run: exit code plus the two output streams.
struct Run {
    status: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    /// Parses stdout as exactly one JSON document (§14.2 keeps stdout clean).
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|e| {
            panic!(
                "stdout is not a single JSON document: {e}\n---\n{}",
                self.stdout
            )
        })
    }

    /// The envelope `data` object.
    fn data(&self) -> Value {
        self.json()["data"].clone()
    }

    /// Asserts the stable envelope shape shared by every command (§14.2).
    fn assert_envelope(&self, expected_command: &str) -> Value {
        let doc = self.json();
        assert_eq!(doc["schema_version"], Value::String("1".into()), "{doc}");
        assert_eq!(
            doc["command"],
            Value::String(expected_command.into()),
            "{doc}"
        );
        assert!(doc["status"].is_string(), "status must be a string: {doc}");
        assert!(doc.get("data").is_some(), "data key must exist: {doc}");
        assert!(doc.get("error").is_some(), "error key must exist: {doc}");
        assert!(
            doc["meta"]["request_id"].is_string(),
            "meta.request_id must be a string: {doc}"
        );
        doc
    }
}

/// Runs `classveil --home <root> <args…>` and captures the outcome.
fn classveil(home: &Path, args: &[&str]) -> Run {
    let out = Command::new(bin())
        .arg("--home")
        .arg(home)
        .args(args)
        .output()
        .expect("cli binary must run");
    Run {
        status: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

// CLI-001: CLI Bootstrap — the composition root initialises and answers a
// context-dependent command against a fresh data root (§4.2).
#[test]
fn cli_001_bootstrap_initialises_context() {
    let tmp = tempfile::tempdir().expect("temp");
    let r = classveil(tmp.path(), &["--output", "json", "config", "path"]);
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    let doc = r.assert_envelope("config.path");
    // The reported data root is the home that was supplied (§5.1); it is named for
    // diagnostics only, since no command stores anything under it.
    let root = doc["data"]["data_root"].as_str().expect("data root");
    assert!(
        root.starts_with(&tmp.path().display().to_string()),
        "data root {root} must be the supplied home {}",
        tmp.path().display()
    );
}

// CLI-002: Help — the command tree is complete (§3.1).
#[test]
fn cli_002_help_lists_full_command_tree() {
    let out = Command::new(bin()).arg("--help").output().expect("run");
    assert_eq!(out.status.code(), Some(0));
    let help = String::from_utf8_lossy(&out.stdout).into_owned();
    for cmd in [
        "version",
        "doctor",
        "inspect",
        "decompile",
        "analyze",
        "config",
    ] {
        assert!(help.contains(cmd), "help must list `{cmd}`:\n{help}");
    }
    // The decompile leaf shapes are reachable, since `decompile` alone is only a
    // group and a skill that guesses `classveil decompile <PATH>` would fail.
    for leaf in ["class", "jar", "directory"] {
        let r = classveil(Path::new("/"), &["decompile", leaf, "--help"]);
        assert_eq!(r.status, 0, "`decompile {leaf}` help failed:\n{help}");
    }
}

// CLI-003: Version — build metadata is reported through the envelope (§3.1).
#[test]
fn cli_003_version_command_returns_metadata() {
    let tmp = tempfile::tempdir().expect("temp");
    let r = classveil(tmp.path(), &["--output", "json", "version"]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let doc = r.assert_envelope("version");
    let expected = classveil_infrastructure::build_info();
    assert_eq!(doc["data"]["product_version"], expected.product_version);
    assert_eq!(doc["data"]["target"], expected.target);
}

// CLI-004: (was: project CRUD) — the retired object layer stays retired (§6).
//
// The project/input/task/result/artifact/diagnostic commands were removed when the
// CLI's decompile path became one-shot, and they stay gone now that nothing
// outlives a run at all. They must be *rejected*, not silently
// ignored, and no surviving command may still take `--project`.
#[test]
fn cli_004_retired_object_layer_is_rejected() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    for family in [
        vec!["project", "create", "--name", "x"],
        vec!["project", "list"],
        vec!["import", "class", "/no/such.class"],
        vec!["input", "inspect", "/no/such.class"],
        vec!["task", "list"],
        vec!["result", "inspect", "--task", "t"],
        vec!["artifact", "list", "--task", "t"],
        vec!["diagnostic", "list", "--task", "t"],
        vec!["report"],
        vec!["init"],
    ] {
        let mut argv = vec!["--output", "json"];
        argv.extend_from_slice(&family);
        let r = classveil(home, &argv);
        assert_eq!(
            r.status,
            2,
            "`{}` must be rejected by the parser:\n{}",
            family.join(" "),
            r.stdout
        );
    }

    // `--project` is gone from every one-shot command, not merely optional.
    let class = corpus_class("Constants");
    for command in [
        vec!["decompile", "class", class.to_str().unwrap()],
        vec!["analyze", "class", class.to_str().unwrap()],
        vec!["inspect", class.to_str().unwrap()],
    ] {
        let mut args = command.clone();
        args.extend(["--project", "p-1"]);
        let r = classveil(home, &args);
        assert_eq!(r.status, 2, "`{}` still takes --project", command.join(" "));
    }
    // And a home that only saw rejected commands was never populated.
    let left = std::fs::read_dir(home).map_or(0, Iterator::count);
    assert_eq!(left, 0, "a rejected command created the data root");
}

// CLI-005: Inspect — input structure is reported accurately, with no registration
// (§7.1).
#[test]
fn cli_005_inspect_reports_structure() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants");
    let r = classveil(
        home,
        &["--output", "json", "inspect", class.to_str().unwrap()],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("inspect");
    let data = r.data();
    assert_eq!(data["class_entries"].as_u64(), Some(1));
    assert_eq!(data["total_entries"].as_u64(), Some(1));
    assert_eq!(data["rejected_entries"].as_u64(), Some(0));
    let entry = &data["entries"][0];
    assert_eq!(entry["binary_name"], Value::String("Constants".into()));
    assert!(entry["size"].as_u64().unwrap() > 0, "entry size: {entry}");
    assert!(entry["locator"].is_object(), "entry locator: {entry}");
    // Inspect reads the input and reports it; the home it was pointed at stays empty.
    let left = std::fs::read_dir(home).map_or(0, Iterator::count);
    assert_eq!(left, 0, "inspect wrote into the data root: {left} entries");
}

// CLI-006: Decompile Class — a single class yields its recovered unit in-process.
#[test]
fn cli_006_decompile_class_reports_units() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            class.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    let data = r.data();
    assert!(
        data["run_id"].as_str().is_some_and(|s| !s.is_empty()),
        "a run needs an id to be talkable-about: {}",
        r.stdout
    );
    assert_eq!(data["classes"]["total"].as_u64(), Some(1));
    let units = data["units"].as_array().expect("units array");
    assert_eq!(units.len(), 1, "units: {}", data["units"]);
    assert!(
        units[0]["lines"].as_u64().unwrap_or(0) > 0,
        "a recovered unit has lines: {}",
        units[0]
    );
    // No `-o` means nothing is written anywhere, so the run is pure observation.
    assert_eq!(data["exported_dir"], Value::Null);
    assert_eq!(data["exported_count"], Value::Null);
    assert_eq!(data["kind"], Value::String("class".into()));
}

// CLI-007: Decompile JAR — multiple classes in an archive are handled.
#[test]
fn cli_007_decompile_jar_handles_multiple_classes() {
    let tmp = tempfile::tempdir().expect("temp");
    let dir = tmp.path().join("input");
    std::fs::create_dir_all(&dir).expect("input dir");

    // Build a real JAR containing two class files.
    let jar_path = dir.join("app.jar");
    let file = std::fs::File::create(&jar_path).expect("create jar");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for name in ["Constants", "Minimal"] {
        let bytes = std::fs::read(corpus_class(name)).expect("read class");
        writer
            .start_file(format!("{name}.class"), options)
            .expect("start entry");
        writer.write_all(&bytes).expect("write entry");
    }
    writer.finish().expect("finish jar");

    let r = classveil(
        &dir,
        &[
            "--output",
            "json",
            "decompile",
            "jar",
            jar_path.to_str().unwrap(),
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "decompile jar exit {}: {}",
        r.status,
        r.stdout
    );
    let data = r.data();
    assert_eq!(data["kind"], Value::String("archive".into()));
    assert!(
        data["classes"]["total"].as_u64().unwrap_or(0) >= 2,
        "JAR should yield ≥2 classes: {}",
        r.stdout
    );
    assert!(
        data["units"].as_array().map(|u| u.len()) >= Some(2),
        "JAR should yield ≥2 units: {}",
        r.stdout
    );
}

// CLI-008: (was: task query) — the run identifies itself and every class it
// handled, in one answer.
#[test]
fn cli_008_run_reports_what_it_handled() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let dir = tmp.path().join("classes");
    std::fs::create_dir_all(&dir).expect("classes dir");
    for name in ["Constants", "AbstractShape"] {
        std::fs::copy(corpus_class(name), dir.join(format!("{name}.class"))).expect("copy");
    }

    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "directory",
            dir.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    let data = r.data();
    assert!(
        data["input"]
            .as_str()
            .is_some_and(|s| s.contains("classes"))
    );
    assert!(data["status"].is_string());
    // Every class the run claims to have seen is individually addressable.
    let total = data["classes"]["total"].as_u64().unwrap();
    assert_eq!(total, 2, "classes: {}", data["classes"]);
    let named = data["units"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|u| u["file"].as_str())
        .collect::<Vec<_>>();
    for name in ["Constants.java", "AbstractShape.java"] {
        assert!(named.contains(&name), "units must list {name}: {named:?}");
    }
}

// CLI-009: (was: task cancel) — `--timeout` really stops a run instead of
// waiting for it (§9.3's cancellation promise, kept on the one-shot surface).
#[test]
fn cli_009_timeout_stops_the_run() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let started = std::time::Instant::now();
    // `HugeMethod.class` is the corpus's known-slow input: a single method whose
    // recovery does not finish in debug within a second. A timeout that the CLI
    // could not honour would turn this test into a multi-minute hang.
    let huge = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/stability/HugeMethod.class");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            huge.to_str().unwrap(),
            "--timeout",
            "1",
        ],
    );
    let elapsed = started.elapsed();
    // 6 ANALYSIS_ERROR, per the published TimedOut mapping (§8.2).
    assert_eq!(r.status, 6, "{}", r.stdout);
    assert_eq!(r.json()["status"], Value::String("error".into()));
    assert!(
        elapsed < timeout_bound(),
        "the run outlived its timeout + salvage window: {elapsed:?}"
    );
}

/// The most a `--timeout 1` run may take, including the cancellation hand-back.
fn timeout_bound() -> std::time::Duration {
    std::time::Duration::from_secs(20)
}

// CLI-010: (was: result query) — the reported counts add up to the classes seen.
#[test]
fn cli_010_counts_are_consistent() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "directory",
            corpus_class("Constants")
                .parent()
                .unwrap()
                .to_str()
                .unwrap(),
            "--timeout",
            "180",
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "exit {}: {}",
        r.status,
        r.stdout
    );
    let data = r.data();
    let classes = data["classes"].clone();
    let sum = ["completed", "partial", "failed"]
        .iter()
        .filter_map(|key| classes[key].as_u64())
        .sum::<u64>();
    assert!(
        sum <= classes["total"].as_u64().unwrap(),
        "per-status counts {sum} exceed total {}: {}",
        classes["total"],
        classes
    );
    // The unit list is complete: one entry per generated file, each addressable.
    // Units and classes are deliberately different counts — a member class folds
    // into its outer file, so the two are not comparable — but every unit must
    // carry its own identity, since that list is what the export writes from.
    let units = data["units"].as_array().unwrap();
    assert!(!units.is_empty(), "units: {}", data["units"]);
    let mut files = units
        .iter()
        .filter_map(|u| u["file"].as_str())
        .collect::<Vec<_>>();
    let before = files.len();
    files.sort_unstable();
    files.dedup();
    assert_eq!(files.len(), before, "unit file names must be distinct");
    for unit in units {
        assert!(unit["status"].is_string(), "unit status: {unit}");
        assert!(unit.get("package").is_some(), "unit package: {unit}");
    }
}

// CLI-011: (was: artifact export) — `-o` writes the sources into a package tree.
#[test]
fn cli_011_export_writes_package_tree() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let out_dir = tmp.path().join("src");
    let class = packaged_class();
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            class.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    let data = r.data();
    assert_eq!(
        data["exported_dir"].as_str(),
        Some(out_dir.to_str().unwrap()),
        "exported_dir must echo the caller path"
    );
    assert_eq!(data["exported_count"].as_u64(), Some(1));
    let expected = out_dir.join("com/example/Greeter.java");
    assert!(
        expected.exists(),
        "export must nest by package: {}",
        flat_listing(out_dir.as_path())
    );
    // The flat form must not exist — that was the old behaviour this replaces.
    assert!(
        !out_dir.join("Greeter.java").exists(),
        "export flattened the package"
    );
    let text = std::fs::read_to_string(&expected).expect("exported file");
    assert!(text.contains("class Greeter"), "exported source:\n{text}");
}

// CLI-012: (was: artifact verify) — an export never clobbers a name it already
// wrote (§11.4 integrity, kept at the file-system boundary).
#[test]
fn cli_012_export_skips_name_clashes() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let dir = tmp.path().join("dup");
    std::fs::create_dir_all(&dir).expect("dup dir");
    // Two files, one class: the engine names both units `Greeter.java`, so the
    // second has nowhere to go that would not destroy the first.
    let bytes = std::fs::read(packaged_class()).expect("read class");
    std::fs::write(dir.join("Greeter.class"), &bytes).expect("write a");
    std::fs::write(dir.join("Alias.class"), &bytes).expect("write b");

    let out_dir = tmp.path().join("src");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "directory",
            dir.to_str().unwrap(),
            "-o",
            out_dir.to_str().unwrap(),
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "exit {}: {}",
        r.status,
        r.stdout
    );
    let data = r.data();
    assert_eq!(
        data["exported_count"].as_u64(),
        Some(1),
        "only one file may be written: {}",
        data["exported_count"]
    );
    let skipped = data["export_skipped"].as_array().expect("skipped array");
    assert_eq!(skipped.len(), 1, "skipped: {}", data["export_skipped"]);
    assert!(
        skipped[0]
            .as_str()
            .is_some_and(|s| s.contains("collides with a file already written")),
        "skip reason: {skipped:?}"
    );
    let written = out_dir.join("com/example/Greeter.java");
    let text = std::fs::read_to_string(&written).expect("written file");
    assert!(text.contains("class Greeter"), "kept source:\n{text}");
}

// CLI-013: (was: diagnostic query) — the run's diagnostics are in its own answer
// (§12.1).
#[test]
fn cli_013_diagnostics_come_with_the_run() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            nodebug_class("Minimal").to_str().unwrap(),
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "exit {}: {}",
        r.status,
        r.stdout
    );
    let data = r.data();
    let diagnostics = data["diagnostics"].as_array().expect("diagnostics array");
    assert!(
        !diagnostics.is_empty(),
        "a no-debug class must report why it stayed partial: {}",
        data["status"]
    );
    for finding in diagnostics {
        assert!(finding["code"].is_string(), "diagnostic code: {finding}");
        assert!(
            finding["severity"].is_string(),
            "diagnostic severity: {finding}"
        );
        assert!(finding["message"].is_string(), "diagnostic text: {finding}");
    }
}

// CLI-014: (was: diagnostic export) — `analyze --profile` changes what the run
// generates, and says which (§12.4 / §4.6).
#[test]
fn cli_014_analyze_profile_is_closed_and_reported() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants").to_str().unwrap().to_string();
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            &class,
            "--profile",
            "quick",
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("analyze.class");
    // `quick` turns source generation off, so no units come back even though the
    // classes were analysed.
    let data = r.data();
    assert_eq!(data["classes"]["total"].as_u64(), Some(1));
    assert_eq!(
        data["units"].as_array().map(Vec::len),
        Some(0),
        "quick must not generate sources: {}",
        data["units"]
    );
    // `deep` does, and an unknown profile never reaches the engine.
    let deep = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            &class,
            "--profile",
            "deep",
        ],
    );
    assert_eq!(deep.status, 0, "{}", deep.stdout);
    assert!(
        deep.data()["units"].as_array().map(Vec::len) >= Some(1),
        "deep must generate sources: {}",
        deep.stdout
    );
    let bogus = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            &class,
            "--profile",
            "everything",
        ],
    );
    assert_eq!(bogus.status, 2, "{}", bogus.stdout);
}

// CLI-015: JSON Output — every documented command yields parseable JSON.
#[test]
fn cli_015_json_output_is_parseable() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants").to_str().unwrap().to_string();
    for (label, args) in [
        ("config.show", vec!["config", "show"]),
        ("config.validate", vec!["config", "validate"]),
        ("doctor", vec!["doctor"]),
        ("version", vec!["version"]),
        ("inspect", vec!["inspect", &class]),
        ("decompile.class", vec!["decompile", "class", &class]),
        ("analyze.class", vec!["analyze", "class", &class]),
    ] {
        let mut argv = vec!["--output", "json"];
        argv.extend_from_slice(&args);
        let r = classveil(home, &argv);
        assert_eq!(r.status, 0, "{label}: {}\n{}", r.stdout, r.stderr);
        r.assert_envelope(label);
    }
}

// CLI-016: Exit Code — error mapping is correct (§15).
#[test]
fn cli_016_exit_code_mapping() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // Missing input path → INPUT_ERROR (3) with a JSON error envelope.
    let missing = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            "/no/such/file.class",
        ],
    );
    assert_eq!(missing.status, 3, "{}", missing.stdout);
    assert_eq!(missing.json()["status"], Value::String("error".into()));
    // §14.2: an error envelope carries no data.
    assert_eq!(missing.json()["data"], Value::Null);
    assert_eq!(
        missing.json()["error"]["code"],
        Value::String("CV-APP-NOT-001".into())
    );

    // `--require-complete` turns a partial decompile into exit 9 PARTIAL_SUCCESS
    // (JRX-TECH-014 §8.2, §15.2).
    let partial = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            nodebug_class("Minimal").to_str().unwrap(),
            "--require-complete",
        ],
    );
    assert_eq!(partial.status, 9, "{}", partial.stdout);
    assert_eq!(partial.json()["status"], Value::String("partial".into()));

    // Without the flag the same run is an accepted partial success (0). The
    // envelope still has to *say* partial: §15.2's No False Pass rule binds the
    // status field, not just the exit code, so a caller that ignores exit codes
    // cannot read a Partial recovery as a clean one.
    let lenient = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            nodebug_class("Minimal").to_str().unwrap(),
        ],
    );
    assert_eq!(lenient.status, 0, "{}", lenient.stdout);
    assert_eq!(lenient.json()["status"], Value::String("partial".into()));
    assert_eq!(lenient.data()["status"], Value::String("Partial".into()));

    // A malformed enum argument is rejected by the parser → Invalid args (2).
    let bad_arg = classveil(home, &["--output", "json", "config", "bogus"]);
    assert_eq!(bad_arg.status, 2, "{}", bad_arg.stdout);
}

// CLI-017: Progress — one-shot runs report no interim counts, because the
// pipeline has none to give (§7.6).
#[test]
fn cli_017_progress_is_not_fabricated() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants").to_str().unwrap().to_string();
    let r = classveil(home, &["--output", "jsonl", "decompile", "class", &class]);
    assert!(
        r.status == 0 || r.status == 9,
        "exit {}: {}",
        r.status,
        r.stdout
    );
    let events = r
        .stdout
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("jsonl line is JSON"))
        .collect::<Vec<_>>();
    assert_eq!(
        events.first().expect("a stream starts")["type"],
        Value::String("task_started".into())
    );
    for event in &events {
        assert_ne!(
            event["type"],
            Value::String("progress".into()),
            "a one-shot run has no interim counts to stream: {event}"
        );
    }
    // Nothing is printed to stderr in stream mode either: an event consumer must
    // not have to filter human text out of the machine channel (§14.4).
    assert!(
        r.stderr.trim().is_empty(),
        "stream mode wrote to stderr: {}",
        r.stderr
    );

    // In human mode the intent line is allowed, on stderr, and carries no counts.
    let human = classveil(home, &["decompile", "class", &class]);
    assert_eq!(human.status, 0, "{}\n{}", human.stdout, human.stderr);
    assert!(
        human.stderr.contains("[Running] Decompiling"),
        "progress belongs on stderr, got: {}",
        human.stderr
    );
    assert!(
        !human.stderr.contains("of ") && !human.stderr.contains('%'),
        "a progress line must not invent counts: {}",
        human.stderr
    );
    assert!(
        !human.stdout.contains("[Running]"),
        "progress must not pollute stdout"
    );
}

// CLI-018: (was: recovery across processes) — there is now one composition root
// and it owns no store, so the honest statement across processes is the opposite
// of the old one: no command may leave anything in the data root.
#[test]
fn cli_018_no_command_leaves_a_store_behind() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path().join("root");
    std::fs::create_dir_all(&home).expect("home");
    let class = corpus_class("Constants").to_str().unwrap().to_string();

    // The command whose subject is the environment states what it does not keep.
    let first = classveil(&home, &["--output", "json", "doctor"]);
    assert_eq!(first.status, 0, "{}\n{}", first.stdout, first.stderr);
    assert_eq!(first.data()["store"], Value::String("memory".into()));
    assert_eq!(first.data()["persistent"], Value::Bool(false));

    // Environment and business commands, each in a fresh process.
    for args in [
        vec!["--output", "json", "config", "show"],
        vec!["--output", "json", "inspect", &class],
        vec!["--output", "json", "decompile", "class", &class],
        vec!["--output", "json", "analyze", "class", &class],
    ] {
        let r = classveil(&home, &args);
        assert_eq!(r.status, 0, "{args:?}: {}\n{}", r.stdout, r.stderr);
    }
    assert!(
        !home.join("classveil.sqlite").exists(),
        "a command opened a database: {}",
        flat_listing(&home)
    );
    let names = std::fs::read_dir(&home)
        .expect("home")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(
        names.is_empty(),
        "commands wrote {names:?} into a pristine data root"
    );
}

// CLI-019: Agent Skill contract — the envelope is stable and self-describing.
#[test]
fn cli_019_agent_skill_contract_is_stable() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let r = classveil(home, &["--output", "json", "config", "show"]);
    let doc = r.assert_envelope("config.show");
    assert_eq!(doc["status"], Value::String("success".into()));
    // A successful machine result never carries an error object's payload.
    assert_eq!(doc["error"], Value::Null);
    // meta.request_id is a non-empty opaque id usable for correlation.
    assert!(
        !doc["meta"]["request_id"].as_str().unwrap().is_empty(),
        "request_id must be present for scripting"
    );
}

// CLI-020: Stdout/Stderr isolation — stdout holds only the business result.
#[test]
fn cli_020_streams_are_isolated() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants").to_str().unwrap().to_string();

    let r = classveil(home, &["--output", "json", "decompile", "class", &class]);
    // stdout is a single JSON document with no progress/log noise (§14.4).
    let doc = r.json();
    assert_eq!(doc["command"], Value::String("decompile.class".into()));
    assert!(
        !r.stdout.contains("[Running]"),
        "progress must not pollute stdout"
    );
    assert!(!r.stdout.contains("INFO"), "logs must not pollute stdout");
    // The submit-progress line is emitted on stderr instead.
    assert!(
        r.stderr.contains("[Running]"),
        "progress belongs on stderr, got: {}",
        r.stderr
    );
}

/// Lists a directory's immediate entries, for assertion text.
fn flat_listing(root: &Path) -> String {
    match std::fs::read_dir(root) {
        Ok(entries) => {
            let mut names = entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            names.sort();
            format!("{root:?}: {names:?}")
        }
        Err(_) => format!("{root:?}: <absent>"),
    }
}
