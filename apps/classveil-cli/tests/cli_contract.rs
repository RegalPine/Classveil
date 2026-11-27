//! CLI contract freeze tests (M6-WF-04, JRX-TECH-014).
//!
//! These black-box tests pin the *published* surface: the §4.2/§4.3 command
//! tree, the §8.2 exit-code table, the §7.3 JSON envelope shape, the §7.4
//! JSONL event stream and the §7.5 schema versioning. If one of these fails,
//! the contract shipped to scripts and the Agent Skill changed — treat it as
//! a breaking change requiring a schema-version bump, not a test to relax.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn bin() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_classveil"))
}

fn corpus_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8")
        .join(format!("{name}.class"))
}

/// A class compiled without `-g`, whose recovery therefore stays `Partial`.
///
/// `9 PARTIAL_SUCCESS` needs an input that is honestly partial; picking one by
/// its fidelity gaps lets the exit code turn to `0` as the engine improves, which
/// is what `java8/Switches.class` did.
fn nodebug_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8-nodebug")
        .join(format!("{name}.class"))
}

struct Run {
    status: i32,
    stdout: String,
    #[allow(dead_code)]
    stderr: String,
}

impl Run {
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|e| panic!("stdout is not one JSON document: {e}\n{}", self.stdout))
    }
    fn data(&self) -> Value {
        self.json()["data"].clone()
    }
}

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

fn create_project(home: &Path, name: &str) -> String {
    let r = classveil(
        home,
        &["--output", "json", "project", "create", "--name", name],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.data()["id"].as_str().expect("project id").to_string()
}

// --- CT-001: the frozen top-level command tree (§4.2) ---

#[test]
fn ct001_top_level_command_tree_is_frozen() {
    let out = Command::new(bin())
        .arg("--help")
        .output()
        .expect("help must run");
    assert_eq!(out.status.code(), Some(0));
    let help = String::from_utf8_lossy(&out.stdout);
    // Every first-level command of JRX-TECH-014 §4.2 must exist verbatim.
    for required in [
        "version",
        "init",
        "project",
        "import",
        "decompile",
        "analyze",
        "inspect",
        "artifact",
        "task",
        "report",
        "config",
        "doctor",
        "input",
        "result",
        "diagnostic",
    ] {
        assert!(
            help.split_whitespace().any(|word| word == required),
            "command '{required}' missing from the help tree:\n{help}"
        );
    }
}

// --- CT-002: every command family answers --help with exit 0 ---

#[test]
fn ct002_help_works_for_every_command_family() {
    let tmp = tempfile::tempdir().expect("temp");
    for family in [
        vec!["version"],
        vec!["init"],
        vec!["doctor"],
        vec!["project"],
        vec!["import"],
        vec!["import", "jar"],
        vec!["input"],
        vec!["inspect"],
        vec!["decompile"],
        vec!["decompile", "class"],
        vec!["analyze"],
        vec!["analyze", "class"],
        vec!["task"],
        vec!["task", "list"],
        vec!["result"],
        vec!["artifact"],
        vec!["artifact", "export"],
        vec!["report"],
        vec!["diagnostic"],
        vec!["config"],
    ] {
        let mut args = family.clone();
        args.push("--help");
        let r = classveil(tmp.path(), &args);
        assert_eq!(
            r.status,
            0,
            "`{}` --help failed:\n{}",
            family.join(" "),
            r.stdout
        );
        assert!(
            r.stdout.contains("Usage"),
            "`{}` help lacks Usage",
            family.join(" ")
        );
    }
}

// --- CT-003: new first-level commands are real, not stubs ---

#[test]
fn ct003_init_import_inspect_analyze_report_round_trip() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // init: environment is initialized, schema and paths reported.
    let init = classveil(home, &["--output", "json", "init"]);
    assert_eq!(init.status, 0, "{}\n{}", init.stdout, init.stderr);
    let doc = init.json();
    assert_eq!(doc["command"], Value::String("init".into()));
    assert!(doc["data"]["schema_version"].is_number());
    assert!(doc["data"]["paths"]["data_root"].is_string());

    let project = create_project(home, "contract");
    let class = corpus_class("Constants");
    let path = class.to_str().expect("utf8");

    // import class: registers + scans, returns input + scan sections.
    let import = classveil(
        home,
        &[
            "--output",
            "json",
            "import",
            "class",
            path,
            "--project",
            &project,
        ],
    );
    assert_eq!(import.status, 0, "{}\n{}", import.stdout, import.stderr);
    let data = import.data();
    assert!(data["input"]["id"].is_string());
    assert!(data["scan"]["total_entries"].is_number());

    // inspect: structure summary through the same input layer.
    let inspect = classveil(
        home,
        &["--output", "json", "inspect", path, "--project", &project],
    );
    assert_eq!(inspect.status, 0, "{}\n{}", inspect.stdout, inspect.stderr);
    assert!(inspect.data()["scan"]["class_entries"].is_number());

    // analyze --profile quick: pipeline task without generated source.
    let analyze = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            path,
            "--project",
            &project,
            "--profile",
            "quick",
        ],
    );
    assert_eq!(analyze.status, 0, "{}\n{}", analyze.stdout, analyze.stderr);
    let task_id = analyze.data()["task"]["id"]
        .as_str()
        .expect("analyze returns the task")
        .to_string();

    // report --task: composes result + counts + a published report artifact.
    let report = classveil(home, &["--output", "json", "report", "--task", &task_id]);
    assert_eq!(report.status, 0, "{}\n{}", report.stdout, report.stderr);
    let data = report.data();
    assert!(data["diagnostic_counts"]["total"].is_number());
    assert!(data["report_artifact"].is_string());
    assert!(data["artifacts"]["available"].is_number());
}

// --- CT-004: JSONL contract (§7.4/§7.5) ---

#[test]
fn ct004_jsonl_stream_and_envelope_lines() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "jsonl");
    let path = corpus_class("Constants");
    let path = path.to_str().expect("utf8");

    // A quick command in JSONL mode: exactly one compact line, valid envelope.
    let version = classveil(home, &["--output", "jsonl", "version"]);
    assert_eq!(version.status, 0, "{}", version.stdout);
    let lines: Vec<&str> = version.stdout.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "simple commands emit exactly one JSONL line"
    );
    let doc: Value = serde_json::from_str(lines[0]).expect("line is valid JSON");
    assert_eq!(doc["schema_version"], Value::String("1".into()));
    assert_eq!(doc["status"], Value::String("success".into()));

    // A long task in JSONL mode: the §7.4 event stream, terminal event last.
    let run = classveil(
        home,
        &[
            "--output",
            "jsonl",
            "decompile",
            "class",
            path,
            "--project",
            &project,
        ],
    );
    assert!(
        run.status == 0 || run.status == 9,
        "decompile exited {}: {}",
        run.status,
        run.stdout
    );
    let events: Vec<Value> = run
        .stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("every JSONL line is valid JSON"))
        .collect();
    assert!(!events.is_empty());
    assert_eq!(events[0]["type"], Value::String("task_started".into()));
    let last = events.last().expect("terminal event");
    assert_eq!(last["type"], Value::String("task_completed".into()));
    assert!(last["task_id"].is_string());
    assert!(last["status"].is_string());
    assert!(last["success"].is_boolean());
    // Middle events are only ever progress or diagnostic (§7.4 closed set here).
    for event in &events[1..events.len() - 1] {
        let kind = event["type"].as_str().unwrap_or_default();
        assert!(
            kind == "progress" || kind == "diagnostic",
            "unexpected streamed event: {event}"
        );
    }
}

// --- CT-005: exit-code table spot checks (§8.2) ---

#[test]
fn ct005_exit_code_table_matches_spec() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let project = create_project(home, "codes");

    // 2 ARGUMENT_ERROR: parser rejects an unknown profile value.
    let bad = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            corpus_class("Constants").to_str().unwrap(),
            "--project",
            &project,
            "--profile",
            "do-anything",
        ],
    );
    assert_eq!(bad.status, 2, "{}", bad.stdout);

    // 3 INPUT_ERROR: path does not exist.
    let missing = classveil(
        home,
        &[
            "--output",
            "json",
            "import",
            "class",
            "/no/such.class",
            "--project",
            &project,
        ],
    );
    assert_eq!(missing.status, 3, "{}", missing.stdout);

    // 10 NOT_FOUND: unknown object ids.
    let ghost = classveil(home, &["--output", "json", "artifact", "show", "art-ghost"]);
    assert_eq!(ghost.status, 10, "{}", ghost.stdout);

    // 9 PARTIAL_SUCCESS under --require-complete on partial output.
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
}

// --- CT-006: envelope key set is closed and versioned (§7.3/§7.5) ---

#[test]
fn ct006_envelope_key_set_is_frozen() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let r = classveil(home, &["--output", "json", "version"]);
    assert_eq!(r.status, 0);
    let doc = r.json();
    let keys: Vec<&String> = doc.as_object().expect("object").keys().collect();
    let mut expected = vec![
        "command",
        "data",
        "error",
        "meta",
        "schema_version",
        "status",
    ];
    expected.sort();
    let mut actual = keys.iter().map(|k| k.as_str()).collect::<Vec<_>>();
    actual.sort();
    assert_eq!(
        actual, expected,
        "envelope key set changed — bump schema_version"
    );
    assert_eq!(doc["schema_version"], Value::String("1".into()));
}
