//! End-to-end CLI integration tests (JRX-M5-WF-109 §21.4, CLI-001…020).
//!
//! Each test drives the real `classveil` binary against an isolated `--home`
//! data root, exercising the published contract: the JSON envelope (§14.2),
//! exit codes (§15), stream isolation (§14.4) and the full workflow from
//! project creation to artifact export. Nothing is mocked — these are the
//! black-box assertions a script or Agent Skill would rely on (§23).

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

/// Creates a project and returns its id (used as a fixture across commands).
fn create_project(home: &Path, name: &str) -> String {
    let r = classveil(
        home,
        &["--output", "json", "project", "create", "--name", name],
    );
    assert_eq!(
        r.status, 0,
        "project create failed: {}\n{}",
        r.stdout, r.stderr
    );
    r.data()["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no project id in {}", r.stdout))
        .to_string()
}

/// Runs a synchronous decompile of a single class and returns (task_id, artifact_ids).
fn decompile_class(home: &Path, project: &str, class: &Path) -> (String, Vec<String>) {
    let path = class.to_str().expect("utf8 class path");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            path,
            "--project",
            project,
        ],
    );
    assert!(
        r.status == 0,
        "decompile failed (exit {}): {}\n{}",
        r.status,
        r.stdout,
        r.stderr
    );
    let data = r.data();
    let task_id = data["task"]["id"].as_str().expect("task id").to_string();
    let artifact_ids = data["result"]["artifact_ids"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    (task_id, artifact_ids)
}

// CLI-001: CLI Bootstrap — the ApplicationContext initialises and answers a
// context-dependent command against a fresh data root (§4.2).
#[test]
fn cli_001_bootstrap_initialises_context() {
    let tmp = tempfile::tempdir().expect("temp");
    let r = classveil(tmp.path(), &["--output", "json", "config", "path"]);
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    let doc = r.assert_envelope("config.path");
    // The resolved database path lives under the supplied home (§5.1).
    let db = doc["data"]["database"].as_str().expect("database path");
    assert!(
        db.starts_with(&tmp.path().display().to_string()),
        "database {db} must be under home {}",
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
        "project",
        "input",
        "decompile",
        "task",
        "result",
        "artifact",
        "diagnostic",
        "config",
    ] {
        assert!(help.contains(cmd), "help must list `{cmd}`:\n{help}");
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

// CLI-004: Project — CRUD semantics are correct (§6).
#[test]
fn cli_004_project_crud() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let id = create_project(home, "alpha");

    // list shows the created project.
    let list = classveil(home, &["--output", "json", "project", "list"]);
    assert_eq!(list.status, 0);
    list.assert_envelope("project.list");
    assert!(
        list.data()["total"].as_u64().unwrap() >= 1,
        "list {}",
        list.stdout
    );

    // show returns the same project.
    let show = classveil(home, &["--output", "json", "project", "show", &id]);
    assert_eq!(show.status, 0, "{}", show.stdout);
    assert_eq!(show.data()["id"], Value::String(id.clone()));

    // delete without --force is refused with an argument error (§6.4).
    let refused = classveil(home, &["--output", "json", "project", "delete", &id]);
    assert_eq!(refused.status, 2, "delete must refuse without --force");
    assert_eq!(refused.json()["status"], Value::String("error".into()));

    // delete --force succeeds, then show reports not-found (§15.1 general).
    let deleted = classveil(
        home,
        &["--output", "json", "project", "delete", &id, "--force"],
    );
    assert_eq!(deleted.status, 0, "{}", deleted.stdout);
    let gone = classveil(home, &["--output", "json", "project", "show", &id]);
    assert_ne!(gone.status, 0, "deleted project must not be readable");
    assert_eq!(gone.json()["status"], Value::String("error".into()));
}

// CLI-005: Input Inspect — input structure is reported accurately (§7.1).
#[test]
fn cli_005_input_inspect_reports_structure() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "inputs");
    let class = corpus_class("Constants");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "input",
            "inspect",
            "--project",
            &project,
            class.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("input.inspect");
    let data = r.data();
    assert!(
        data["scan"]["class_entries"].as_u64().unwrap() >= 1,
        "expected ≥1 class entry: {}",
        r.stdout
    );
}

// CLI-006: Decompile Class — a single class produces a task, result and artifact.
#[test]
fn cli_006_decompile_class_produces_result_and_artifact() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "single");
    let (task_id, artifact_ids) = decompile_class(home, &project, &corpus_class("Constants"));
    assert!(!task_id.is_empty());
    assert!(!artifact_ids.is_empty(), "decompile must publish artifacts");

    // The task reaches a terminal state and a matching result exists.
    let show = classveil(home, &["--output", "json", "task", "show", &task_id]);
    assert_eq!(show.status, 0, "{}", show.stdout);
    let shown = show.data();
    let status = shown["status"].as_str().unwrap();
    assert!(
        matches!(status, "Completed" | "Partial" | "Failed" | "Cancelled"),
        "task {task_id} should be terminal, got {status}"
    );
}

// CLI-007: Decompile JAR — multiple classes in an archive are handled.
#[test]
fn cli_007_decompile_jar_handles_multiple_classes() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "archived");

    // Build a real JAR containing two class files.
    let jar_path = home.join("app.jar");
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
        home,
        &[
            "--output",
            "json",
            "decompile",
            "jar",
            jar_path.to_str().unwrap(),
            "--project",
            &project,
        ],
    );
    assert!(
        r.status == 0,
        "decompile jar exit {}: {}",
        r.status,
        r.stdout
    );
    let count = r.data()["result"]["class_count"].as_u64().unwrap();
    assert!(
        count >= 2,
        "JAR should yield ≥2 classes, got {count}: {}",
        r.stdout
    );
}

// CLI-008: Task Query — status queries resolve a real task.
#[test]
fn cli_008_task_query() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "queried");
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));

    let list = classveil(
        home,
        &["--output", "json", "task", "list", "--project", &project],
    );
    assert_eq!(list.status, 0, "{}", list.stdout);
    list.assert_envelope("task.list");
    let found = list.data()["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["id"] == Value::String(task_id.clone()));
    assert!(found, "list must contain task {task_id}: {}", list.stdout);

    let show = classveil(home, &["--output", "json", "task", "show", &task_id]);
    assert_eq!(show.status, 0, "{}", show.stdout);
    assert_eq!(show.data()["id"], Value::String(task_id));
}

// CLI-009: Task Cancel — cancellation is idempotent for terminal tasks and
// reports the actual state (§9.3).
#[test]
fn cli_009_task_cancel_is_idempotent() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "cancelme");
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));

    // Cancelling an already-terminal task succeeds and leaves it terminal (§8.4).
    let r = classveil(home, &["--output", "json", "task", "cancel", &task_id]);
    assert_eq!(
        r.status, 0,
        "cancel of terminal task must be a no-op: {}",
        r.stdout
    );
    r.assert_envelope("task.cancel");
    assert_ne!(r.data()["status"], Value::String("running".into()));

    // Cancelling an unknown task is a general error (§15.1 code 1).
    let missing = classveil(
        home,
        &["--output", "json", "task", "cancel", "task-does-not-exist"],
    );
    assert_eq!(missing.status, 10, "{}", missing.stdout);
    assert_eq!(missing.json()["status"], Value::String("error".into()));
}

// CLI-010: Result Query — structured result data is returned for a task.
#[test]
fn cli_010_result_query() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "res");
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));

    let inspect = classveil(
        home,
        &["--output", "json", "result", "inspect", "--task", &task_id],
    );
    assert_eq!(inspect.status, 0, "{}\n{}", inspect.stdout, inspect.stderr);
    inspect.assert_envelope("result.inspect");

    let list = classveil(
        home,
        &["--output", "json", "result", "list", "--task", &task_id],
    );
    assert_eq!(list.status, 0, "{}", list.stdout);
    let listed = list.data();
    let classes = listed["classes"].as_array().expect("classes array");
    assert!(
        !classes.is_empty(),
        "result must list ≥1 class: {}",
        list.stdout
    );
}

// CLI-011: Artifact Export — an artifact is written to a caller path (§11.3).
#[test]
fn cli_011_artifact_export_writes_file() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "exp");
    let (_, artifact_ids) = decompile_class(home, &project, &corpus_class("Constants"));
    let artifact = &artifact_ids[0];

    let dest = home.join("Exported.java");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "artifact",
            "export",
            artifact,
            "--output-file",
            dest.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("artifact.export");
    let bytes = std::fs::read(&dest).expect("exported file must exist");
    assert!(!bytes.is_empty(), "exported file must be non-empty");
    assert!(
        String::from_utf8_lossy(&bytes).contains("class"),
        "exported Java source"
    );
}

// CLI-012: Artifact Verify — integrity check runs through the service (§11.4).
#[test]
fn cli_012_artifact_verify() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "ver");
    let (_, artifact_ids) = decompile_class(home, &project, &corpus_class("Constants"));

    let r = classveil(
        home,
        &["--output", "json", "artifact", "verify", &artifact_ids[0]],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("artifact.verify");

    // Verifying an unknown artifact fails as an artifact error (code 8, §15.1).
    let missing = classveil(
        home,
        &["--output", "json", "artifact", "verify", "art-unknown"],
    );
    assert_ne!(missing.status, 0, "unknown artifact verify must fail");
}

// CLI-013: Diagnostic Query — conditional queries are accepted (§12.1).
#[test]
fn cli_013_diagnostic_query() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "diag");
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));

    let list = classveil(
        home,
        &["--output", "json", "diagnostic", "list", "--task", &task_id],
    );
    assert_eq!(list.status, 0, "{}", list.stdout);
    list.assert_envelope("diagnostic.list");

    let count = classveil(
        home,
        &[
            "--output",
            "json",
            "diagnostic",
            "count",
            "--task",
            &task_id,
        ],
    );
    assert_eq!(count.status, 0, "{}", count.stdout);
    assert!(
        count.data()["total"].is_number(),
        "count.total numeric: {}",
        count.stdout
    );
}

// CLI-014: Diagnostic Export — a report is produced and optionally materialised (§12.4).
#[test]
fn cli_014_diagnostic_export() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "diagx");
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));

    let dest = home.join("diagnostics.json");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "diagnostic",
            "export",
            "--task",
            &task_id,
            "--format",
            "json",
            "--output-file",
            dest.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("diagnostic.export");
    assert!(dest.exists(), "diagnostic report file must be written");
}

// CLI-015: JSON Output — every documented command yields parseable JSON.
#[test]
fn cli_015_json_output_is_parseable() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    create_project(home, "json");
    for (label, args) in [
        ("project.list", &["project", "list"][..]),
        ("config.show", &["config", "show"][..]),
        ("config.validate", &["config", "validate"][..]),
        ("doctor", &["doctor"][..]),
    ] {
        let mut argv = vec!["--output", "json"];
        argv.extend_from_slice(args);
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
    let project = create_project(home, "code");

    // Missing input path → INPUT_ERROR (3) with a JSON error envelope.
    let missing = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            "/no/such/file.class",
            "--project",
            &project,
        ],
    );
    assert_eq!(missing.status, 3, "{}", missing.stdout);
    assert_eq!(missing.json()["status"], Value::String("error".into()));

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
            "--project",
            &project,
            "--require-complete",
        ],
    );
    assert_eq!(partial.status, 9, "{}", partial.stdout);
    assert_eq!(partial.json()["status"], Value::String("partial".into()));

    // A malformed enum argument is rejected by the parser → Invalid args (2).
    let bad_arg = classveil(
        home,
        &[
            "--output",
            "json",
            "diagnostic",
            "list",
            "--task",
            "t",
            "--severity",
            "bogus",
        ],
    );
    assert_eq!(bad_arg.status, 2, "{}", bad_arg.stdout);
}

// CLI-017: Progress — progress comes from the Task Runtime and is not fabricated.
#[test]
fn cli_017_progress_is_not_fabricated() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "prog");
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));

    // The reported progress reflects the runtime counters, never invented values.
    let show = classveil(home, &["--output", "json", "task", "show", &task_id]);
    let shown = show.data();
    let progress = &shown["progress"];
    assert!(
        progress.get("total_units").is_some(),
        "progress must come from runtime"
    );
    let completed = progress["completed_units"].as_u64().unwrap_or(0);
    let total = progress["total_units"].as_u64().unwrap_or(0);
    assert!(
        completed <= total,
        "completed ({completed}) must not exceed total ({total})"
    );
}

// CLI-018: Cancellation & recovery — persisted state survives a process restart.
#[test]
fn cli_018_recovery_across_processes() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "recover");

    // A *separate* invocation (fresh bootstrap) must still resolve the project,
    // proving startup recovery reads committed state from disk.
    let show = classveil(home, &["--output", "json", "project", "show", &project]);
    assert_eq!(show.status, 0, "recovered project: {}", show.stdout);
    assert_eq!(show.data()["id"], Value::String(project.clone()));

    // And a decompile in a third process references the recovered project.
    let (task_id, _) = decompile_class(home, &project, &corpus_class("Constants"));
    assert!(!task_id.is_empty());
}

// CLI-019: Agent Skill contract — the envelope is stable and self-describing.
#[test]
fn cli_019_agent_skill_contract_is_stable() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let r = classveil(home, &["--output", "json", "project", "list"]);
    let doc = r.assert_envelope("project.list");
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
    let project = create_project(home, "streams");
    let class = corpus_class("Constants").to_str().unwrap().to_string();

    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            &class,
            "--project",
            &project,
        ],
    );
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
