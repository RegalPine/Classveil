//! Agent Skill contract tests (JRX-M5-WF-111 §14, SK-001..SK-024).
//!
//! The Skill is Markdown + JSON that instructs an Agent to drive the real
//! `classveil` binary. These tests prove the two things that make the Skill a
//! faithful, safe contract rather than prose: (1) its metadata / directory /
//! references are complete and valid, and (2) every command, flag, envelope
//! field and exit code the Skill promises is exactly what the shipped CLI
//! does — the CLI is the authoritative source (§13.1). Nothing is mocked; the
//! binary is executed the same way an Agent would invoke it, via an argv array.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The compiled CLI binary the Skill wraps.
fn bin() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_classveil"))
}

/// The repository-root Skill directory.
fn skill_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/classveil-java-analysis")
}

/// Reads a Skill file to a string, panicking with context if absent.
fn skill_read(rel: &str) -> String {
    let path = skill_dir().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("skill file {rel} must be readable ({path:?}): {e}"))
}

/// Absolute path to a Java 8 corpus class at the repository root.
fn corpus_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8")
        .join(format!("{name}.class"))
}

/// A class compiled without `-g`, so recovery can never report it as complete.
///
/// The honesty tests below need a run that stays `Partial`; choosing a class by
/// its fidelity gaps instead makes the sample expire the day one of them is
/// fixed, which is what `java8/Switches.class` did.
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
    /// stdout must be exactly one JSON document (§5.3 stream isolation).
    fn json(&self) -> Value {
        serde_json::from_str(&self.stdout).unwrap_or_else(|e| {
            panic!("stdout is not a single JSON document: {e}\n{}", self.stdout)
        })
    }

    fn data(&self) -> Value {
        self.json()["data"].clone()
    }

    /// Asserts the shared envelope shape with the expected command label.
    fn assert_envelope(&self, expected_command: &str) -> Value {
        let doc = self.json();
        validate_envelope(&doc);
        assert_eq!(
            doc["command"],
            Value::String(expected_command.into()),
            "{doc}"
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

/// Validates one JSON value against the published envelope contract (§6.1).
/// Shared by live output and the on-disk examples so both are held to the same
/// rule: required keys, `status` enum, and the data/error consistency rule.
fn validate_envelope(doc: &Value) {
    assert_eq!(doc["schema_version"], Value::String("1".into()));
    for key in [
        "schema_version",
        "command",
        "status",
        "data",
        "error",
        "meta",
    ] {
        assert!(doc.get(key).is_some(), "envelope must carry `{key}`: {doc}");
    }
    let status = doc["status"].as_str().expect("status is a string");
    assert!(
        matches!(status, "success" | "partial" | "error"),
        "unknown status {status:?}"
    );
    assert!(
        doc["meta"]["request_id"].is_string(),
        "meta.request_id must be a string: {doc}"
    );
    if status == "error" {
        assert!(
            doc["data"].is_null(),
            "error envelopes carry null data: {doc}"
        );
        let err = &doc["error"];
        assert!(err.is_object(), "error object required: {doc}");
        assert!(err["code"].as_str().is_some_and(|c| c.starts_with("CV-")));
        assert!(err["message"].is_string());
        assert!(err["retryable"].is_boolean());
    } else {
        assert!(
            doc["error"].is_null(),
            "non-error envelopes have error: null: {doc}"
        );
    }
}

/// Creates a project and returns its id.
fn create_project(home: &Path, name: &str) -> String {
    let r = classveil(
        home,
        &["--output", "json", "project", "create", "--name", name],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.data()["id"].as_str().expect("project id").to_string()
}

/// Runs a synchronous decompile of a class and returns the run + task id.
fn decompile(home: &Path, project: &str, class: &Path) -> (Run, String) {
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
    let task_id = r.data()["task"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no task id in {}", r.stdout))
        .to_string();
    (r, task_id)
}

/// Extracts a `key: value` scalar from the SKILL.md YAML frontmatter.
fn frontmatter_value(key: &str) -> Option<String> {
    let text = skill_read("SKILL.md");
    let fm = text.strip_prefix("---\n")?;
    let fm = fm.split("\n---").next()?;
    for line in fm.lines() {
        let mut parts = line.splitn(2, ':');
        if parts.next().map(str::trim) == Some(key) {
            return parts
                .next()
                .map(str::trim)
                .map(|v| v.trim_matches('"').to_string());
        }
    }
    None
}

/// Parses a dotted `major.minor.patch` triple.
fn parse_version(s: &str) -> [u32; 3] {
    let mut it = s.split('.').map(|p| p.trim().parse::<u32>().unwrap_or(0));
    [
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
        it.next().unwrap_or(0),
    ]
}

// --- SK-001: Skill Metadata — frontmatter is complete and valid (§4.1). -----

#[test]
fn sk001_skill_metadata_is_valid() {
    let text = skill_read("SKILL.md");
    assert!(
        text.starts_with("---\n"),
        "SKILL.md must begin with YAML frontmatter"
    );
    assert_eq!(
        frontmatter_value("name").as_deref(),
        Some("classveil-java-analysis")
    );
    assert!(frontmatter_value("description").is_some_and(|d| !d.is_empty()));
    assert_eq!(
        frontmatter_value("json_schema_version").as_deref(),
        Some("1")
    );
    assert_eq!(
        frontmatter_value("cli_command").as_deref(),
        Some("classveil")
    );
    // A declared minimum CLI version exists and is parseable (§3.3).
    let min = frontmatter_value("min_cli_version").expect("min_cli_version declared");
    let v = parse_version(&min);
    assert!(
        v[0] + v[1] + v[2] > 0,
        "min_cli_version must be a real version: {min}"
    );
}

// --- SK-002: Skill Directory — every promised file exists and is non-empty. --

#[test]
fn sk002_skill_directory_is_complete() {
    let required = [
        "SKILL.md",
        "references/cli-command-reference.md",
        "references/json-output-contract.md",
        "references/workflow-guide.md",
        "references/result-interpretation.md",
        "references/diagnostic-reference.md",
        "references/artifact-reference.md",
        "references/safety-and-limitations.md",
        "workflows/environment-check.md",
        "workflows/inspect-input.md",
        "workflows/decompile-class.md",
        "workflows/decompile-archive.md",
        "workflows/analyze-results.md",
        "workflows/inspect-diagnostics.md",
        "workflows/export-artifacts.md",
        "examples/inspect-example.json",
        "examples/task-example.json",
        "examples/result-example.json",
        "examples/diagnostic-example.json",
        "examples/environment-check-example.json",
        "schemas/envelope.schema.json",
    ];
    for rel in required {
        let path = skill_dir().join(rel);
        let meta = std::fs::metadata(&path)
            .unwrap_or_else(|e| panic!("required skill file missing {rel}: {e}"));
        assert!(meta.len() > 0, "{rel} must not be empty");
    }
}

// --- SK-003: CLI Discovery — the CLI is detected and its help is usable. ------

#[test]
fn sk003_cli_is_discoverable() {
    let out = Command::new(bin()).arg("--help").output().expect("run");
    assert_eq!(out.status.code(), Some(0));
    let help = String::from_utf8_lossy(&out.stdout).into_owned();
    for cmd in [
        "version",
        "init",
        "doctor",
        "project",
        "import",
        "inspect",
        "input",
        "decompile",
        "analyze",
        "task",
        "result",
        "report",
        "artifact",
        "diagnostic",
        "config",
    ] {
        assert!(help.contains(cmd), "help must advertise `{cmd}`");
    }
}

// --- SK-004 / SK-020: Version Check + compatibility gate. ---------------------

#[test]
fn sk004_version_check_detects_the_cli_and_compatibility() {
    let tmp = tempfile::tempdir().expect("temp");
    let r = classveil(tmp.path(), &["--output", "json", "version"]);
    assert_eq!(r.status, 0, "{}", r.stdout);
    let doc = r.assert_envelope("version");
    let product = doc["data"]["product_version"]
        .as_str()
        .expect("product_version");
    let min = frontmatter_value("min_cli_version").expect("min_cli_version");
    // SK-020: the declared minimum must be satisfiable by the shipped CLI.
    assert!(
        parse_version(product) >= parse_version(&min),
        "CLI {product} is older than the Skill minimum {min}; the Skill must stop"
    );
    // SK-004: doctor reports health for the startup preflight (§4.3).
    let d = classveil(tmp.path(), &["--output", "json", "doctor"]);
    assert_eq!(d.status, 0, "{}", d.stdout);
    assert_eq!(d.data()["healthy"], Value::Bool(true));
}

#[test]
fn sk020_json_schema_version_matches_the_envelope() {
    let tmp = tempfile::tempdir().expect("temp");
    let live = classveil(tmp.path(), &["--output", "json", "version"]);
    let live_schema = live.json()["schema_version"]
        .as_str()
        .expect("schema")
        .to_string();
    assert_eq!(
        frontmatter_value("json_schema_version").as_deref(),
        Some(live_schema.as_str())
    );
    let schema: Value =
        serde_json::from_str(&skill_read("schemas/envelope.schema.json")).expect("schema json");
    assert_eq!(
        schema["properties"]["schema_version"]["const"],
        Value::String("1".into())
    );
}

// --- SK-005: Inspect a class file (§7.2). -------------------------------------

#[test]
fn sk005_inspect_class_reports_structure() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let class = corpus_class("Constants");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "input",
            "inspect",
            "--project",
            &prj,
            class.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("input.inspect");
    assert_eq!(
        r.data()["input"]["source_kind"],
        Value::String("ClassFile".into())
    );
    assert_eq!(r.data()["input"]["status"], Value::String("Ready".into()));
    assert!(r.data()["scan"]["class_entries"].as_u64().unwrap() >= 1);
}

// --- SK-006: Inspect an archive (JAR/ZIP) (§7.4). -----------------------------

#[test]
fn sk006_inspect_archive_reports_entries() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    // Build a stored (uncompressed) zip of two corpus classes.
    let jar = home.join("two.zip");
    let file = std::fs::File::create(&jar).expect("create zip");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for name in ["Constants", "Minimal"] {
        let bytes = std::fs::read(corpus_class(name)).expect("read class");
        writer
            .start_file(format!("{name}.class"), options)
            .expect("start entry");
        writer.write_all(&bytes).expect("write entry");
    }
    writer.finish().expect("finish zip");

    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "input",
            "inspect",
            "--project",
            &prj,
            jar.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("input.inspect");
    assert_eq!(
        r.data()["input"]["source_kind"],
        Value::String("ZipArchive".into())
    );
    assert_eq!(r.data()["scan"]["class_entries"].as_u64(), Some(2));
}

// --- SK-007 / SK-011: Submit a decompile; a Partial stays Partial. ------------

#[test]
fn sk007_submit_decompile_creates_a_terminal_task() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, task_id) = decompile(home, &prj, &corpus_class("Minimal"));
    assert!(
        r.status == 0 || r.status == 9,
        "decompile exit {} : {}",
        r.status,
        r.stderr
    );
    r.assert_envelope("decompile.class");
    assert!(!task_id.is_empty(), "a task id must be returned");
    let data = r.data();
    let status = data["task"]["status"]
        .as_str()
        .expect("task status")
        .to_string();
    let terminal = matches!(
        status.as_str(),
        "Completed"
            | "CompletedWithWarnings"
            | "Partial"
            | "Failed"
            | "Cancelled"
            | "ResourceLimited"
    );
    assert!(terminal, "task must reach a terminal state, got {status}");
}

#[test]
fn sk011_partial_result_is_never_reported_as_complete() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, _task) = decompile(home, &prj, &nodebug_class("Minimal"));
    // The command honestly marks the outcome `partial` (not `success`), and the
    // task status is `Partial` — never `Completed` (§9.1, §11.3, DT-010). The
    // input carries no `LocalVariableTable`, so the recovery has locals left
    // unrecovered to report (§11.1, AC-021) whatever the engine improves.
    assert_eq!(
        r.json()["status"],
        Value::String("partial".into()),
        "{}",
        r.stdout
    );
    assert_eq!(r.data()["task"]["status"], Value::String("Partial".into()));
    assert_eq!(r.data()["result"]["partial_class_count"].as_u64(), Some(1));
    assert_eq!(
        r.data()["result"]["successful_class_count"].as_u64(),
        Some(0)
    );
}

// --- SK-008: Task tracking reads the real status (§8.2). ----------------------

#[test]
fn sk008_task_show_tracks_the_real_status() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, task_id) = decompile(home, &prj, &corpus_class("Minimal"));
    let submitted_status = r.data()["task"]["status"].as_str().unwrap().to_string();

    let show = classveil(home, &["--output", "json", "task", "show", &task_id]);
    assert_eq!(show.status, 0, "{}", show.stdout);
    let doc = show.assert_envelope("task.show");
    assert_eq!(doc["data"]["status"], Value::String(submitted_status));
    assert!(
        doc["data"]["progress"].is_object(),
        "progress must be present"
    );
}

// --- SK-009: Cancellation reports actual state, not the request (§8.3). -------

#[test]
fn sk009_cancellation_on_terminal_task_is_idempotent() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, task_id) = decompile(home, &prj, &corpus_class("Minimal"));
    let final_status = r.data()["task"]["status"].as_str().unwrap().to_string();

    let cancel = classveil(home, &["--output", "json", "task", "cancel", &task_id]);
    assert_eq!(cancel.status, 0, "{}\n{}", cancel.stdout, cancel.stderr);
    // A terminal task's cancel is a no-op: the returned status is unchanged and
    // the Skill must report that actual state, never invent "Cancelled" (§8.3).
    assert_eq!(cancel.data()["status"], Value::String(final_status));
}

// --- SK-010: Result retrieval returns the hierarchical summary (§7.5). --------

#[test]
fn sk010_result_retrieval_returns_summary() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, task_id) = decompile(home, &prj, &corpus_class("Constants"));
    assert!(r.status == 0 || r.status == 9);

    let insp = classveil(
        home,
        &["--output", "json", "result", "inspect", "--task", &task_id],
    );
    assert_eq!(insp.status, 0, "{}", insp.stdout);
    let doc = insp.assert_envelope("result.inspect");
    assert!(doc["data"]["summary"].is_object(), "summary present");
    assert!(
        doc["data"]["class_results"].is_array(),
        "class nodes present"
    );
    assert!(doc["data"]["summary"]["total_classes"].as_u64().unwrap() >= 1);
}

// --- SK-012: Diagnostic analysis reads counts and lists (§7.6). ---------------

#[test]
fn sk012_diagnostic_analysis_reads_counts_and_list() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (_r, task_id) = decompile(home, &prj, &corpus_class("Constants"));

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
    let cdoc = count.assert_envelope("diagnostic.count");
    for key in ["total", "fatal", "error", "warning", "info", "trace"] {
        assert!(cdoc["data"][key].is_number(), "count.{key} must be numeric");
    }

    let list = classveil(
        home,
        &[
            "--output",
            "json",
            "diagnostic",
            "list",
            "--task",
            &task_id,
            "--severity",
            "warning,error",
        ],
    );
    assert_eq!(list.status, 0, "{}\n{}", list.stdout, list.stderr);
    let ldoc = list.assert_envelope("diagnostic.list");
    assert!(ldoc["data"]["items"].is_array());
    assert!(ldoc["data"]["total"].is_number());
}

// --- SK-013: Artifact export goes through the controlled CLI flow (§7.7). -----

#[test]
fn sk013_artifact_export_writes_a_file() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, _task) = decompile(home, &prj, &corpus_class("Constants"));
    let art = r.data()["result"]["artifact_ids"][0]
        .as_str()
        .unwrap_or_else(|| panic!("expected an artifact id: {}", r.stdout))
        .to_string();

    let dest = home.join("Constants.java");
    let export = classveil(
        home,
        &[
            "--output",
            "json",
            "artifact",
            "export",
            &art,
            "--output-file",
            dest.to_str().unwrap(),
        ],
    );
    assert_eq!(export.status, 0, "{}\n{}", export.stdout, export.stderr);
    export.assert_envelope("artifact.export");
    let bytes = std::fs::read(&dest).expect("exported file must exist");
    assert!(!bytes.is_empty(), "exported artifact must carry content");
}

// --- SK-014: JSON parsing holds for examples and live output (§6). ------------

#[test]
fn sk014_examples_conform_to_the_envelope_contract() {
    for rel in [
        "examples/inspect-example.json",
        "examples/task-example.json",
        "examples/result-example.json",
        "examples/diagnostic-example.json",
        "examples/environment-check-example.json",
    ] {
        let doc: Value = serde_json::from_str(&skill_read(rel))
            .unwrap_or_else(|e| panic!("{rel} must be valid JSON: {e}"));
        validate_envelope(&doc);
    }
}

// --- SK-015: Pagination fields are stable (§6.4). -----------------------------

#[test]
fn sk015_list_commands_expose_pagination() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, task_id) = decompile(home, &prj, &corpus_class("Minimal"));
    assert!(r.status == 0 || r.status == 9);

    let projects = classveil(home, &["--output", "json", "project", "list"]);
    let pdata = projects.data();
    for key in ["items", "limit", "offset", "total", "has_more"] {
        assert!(
            pdata.get(key).is_some(),
            "project.list page must carry `{key}`"
        );
    }

    let artifacts = classveil(
        home,
        &["--output", "json", "artifact", "list", "--task", &task_id],
    );
    let adata = artifacts.data();
    assert!(adata["items"].is_array() && adata["total"].is_number());
}

// --- SK-016: Exit codes are explained from the process status (§11.2). --------

#[test]
fn sk016_exit_codes_match_the_published_policy() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");

    // Missing artifact → NotFound → NOT_FOUND (10, TECH-014 §8.2) with a CV- code.
    let missing = classveil(
        home,
        &["--output", "json", "artifact", "show", "art-does-not-exist"],
    );
    assert_eq!(missing.status, 10, "{}", missing.stdout);
    let doc = missing.json();
    assert_eq!(doc["status"], Value::String("error".into()));
    assert!(doc["error"]["code"].as_str().unwrap().starts_with("CV-"));

    // Missing input path → INPUT (3) (§15.1, TECH-014 §8.2).
    let bad_input = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            "/nope/absent.class",
            "--project",
            &prj,
        ],
    );
    assert_eq!(
        bad_input.status, 3,
        "{}\n{}",
        bad_input.stdout, bad_input.stderr
    );

    // Malformed invocation (missing subcommand) → INVALID_ARGS (2), by clap.
    let no_sub = classveil(home, &["result"]);
    assert_eq!(no_sub.status, 2, "clap should reject with exit 2");
}

// --- SK-017: Shell-injection attempts are inert (§10.2). ----------------------

#[test]
fn sk017_malicious_args_cannot_execute_commands() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");

    // A marker the injected `touch` would create if the CLI used a shell.
    let marker = home.join("injected.marker");
    let evil = format!("nonexistent.class; touch {}", marker.display());
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            &evil,
            "--project",
            &prj,
        ],
    );

    // The whole string is treated as a single literal path → input error (exit 3),
    // and the embedded command was never interpreted: no marker file.
    assert_eq!(r.status, 3, "path must be data, not shell: {}", r.stdout);
    assert!(!marker.exists(), "the injected command must not have run");
    assert_eq!(r.json()["status"], Value::String("error".into()));
}

// --- SK-018: Path handling is argument-faithful (§5.1). -----------------------

#[test]
fn sk018_paths_with_spaces_are_handled() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");

    let spaced = home.join("My Class.class");
    std::fs::copy(corpus_class("Minimal"), &spaced).expect("copy class");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "input",
            "inspect",
            "--project",
            &prj,
            spaced.to_str().unwrap(),
        ],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    assert_eq!(r.data()["scan"]["class_entries"].as_u64(), Some(1));
}

// --- SK-019: Recovered source is treated as untrusted data (§10.4). -----------

#[test]
fn sk019_source_is_data_and_skill_forbids_executing_it() {
    // The Skill docs must carry the explicit prohibition, and the exported
    // source must be inert text the tests never compile or run.
    let safety = skill_read("references/safety-and-limitations.md").to_lowercase();
    assert!(
        safety.contains("untrusted"),
        "safety doc must label source untrusted"
    );
    assert!(
        safety.contains("never execute")
            || safety.contains("must not")
            || safety.contains("do not"),
        "safety doc must forbid executing recovered source"
    );
    let skill = skill_read("SKILL.md").to_lowercase();
    assert!(
        skill.contains("untrusted"),
        "SKILL.md must warn source is untrusted"
    );

    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let (r, _t) = decompile(home, &prj, &corpus_class("Constants"));
    let art = r.data()["result"]["artifact_ids"][0]
        .as_str()
        .expect("artifact id")
        .to_string();
    let dest = home.join("src.java");
    let export = classveil(
        home,
        &[
            "--output",
            "json",
            "artifact",
            "export",
            &art,
            "--output-file",
            dest.to_str().unwrap(),
        ],
    );
    assert_eq!(export.status, 0, "{}", export.stderr);
    let text = std::fs::read_to_string(&dest).expect("exported text");
    assert!(
        text.contains("class") || text.contains("package"),
        "recovered source is data"
    );
}

// --- SK-021: Environment-check workflow executes end-to-end (M6-WF-05). -------

#[test]
fn sk021_environment_check_workflow_runs() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // The workflow's five documented steps, in order, against the real binary.
    let version = classveil(home, &["--output", "json", "version"]);
    assert_eq!(version.status, 0, "{}", version.stderr);
    version.assert_envelope("version");

    let init = classveil(home, &["--output", "json", "init"]);
    assert_eq!(init.status, 0, "{}", init.stdout);
    let idoc = init.assert_envelope("init");
    assert_eq!(idoc["data"]["initialized"], Value::Bool(true));
    assert!(idoc["data"]["schema_version"].is_number());
    assert!(idoc["data"]["paths"]["data_root"].is_string());

    let doctor = classveil(home, &["--output", "json", "doctor"]);
    assert_eq!(doctor.status, 0, "{}", doctor.stdout);
    let ddoc = doctor.assert_envelope("doctor");
    assert_eq!(ddoc["data"]["healthy"], Value::Bool(true));

    let validate = classveil(home, &["--output", "json", "config", "validate"]);
    assert_eq!(validate.status, 0, "{}", validate.stdout);
    let cpath = classveil(home, &["--output", "json", "config", "path"]);
    assert_eq!(cpath.status, 0, "{}", cpath.stdout);
    let pdoc = cpath.assert_envelope("config.path");
    for key in ["data_root", "config_dir", "database", "artifacts", "logs"] {
        assert!(pdoc["data"][key].is_string(), "config path reports `{key}`");
    }

    // The workflow document must actually teach this verified sequence; its
    // fenced `Arguments:` lines are the token stream an Agent would run.
    let wf = skill_read("workflows/environment-check.md");
    let documented: Vec<Vec<String>> = wf
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("Arguments:"))
        .map(|l| l.split_whitespace().map(str::to_string).collect())
        .collect();
    let steps: &[&[&str]] = &[
        &["version"],
        &["init"],
        &["doctor"],
        &["config", "validate"],
        &["config", "path"],
    ];
    for step in steps {
        let head: Vec<String> = step.iter().map(|s| s.to_string()).collect();
        assert!(
            documented.iter().any(|args| args.starts_with(&head)),
            "environment-check must document `{step:?}`, got {documented:?}"
        );
    }
    let skill = skill_read("SKILL.md");
    assert!(
        skill.contains("environment-check.md"),
        "SKILL.md workflow selection must map the environment check"
    );
}

// --- SK-022: import / inspect / analyze / report round-trip (WF-04 contract). --

#[test]
fn sk022_new_command_round_trip() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let class = corpus_class("Constants");
    let path = class.to_str().unwrap();

    let import = classveil(
        home,
        &[
            "--output",
            "json",
            "import",
            "class",
            path,
            "--project",
            &prj,
        ],
    );
    assert_eq!(import.status, 0, "{}\n{}", import.stdout, import.stderr);
    let idoc = import.assert_envelope("import.class");
    assert_eq!(
        idoc["data"]["input"]["source_kind"],
        Value::String("ClassFile".into())
    );
    assert!(idoc["data"]["scan"]["class_entries"].is_number());

    let inspect = classveil(
        home,
        &["--output", "json", "inspect", path, "--project", &prj],
    );
    assert_eq!(inspect.status, 0, "{}\n{}", inspect.stdout, inspect.stderr);
    inspect.assert_envelope("inspect");

    let analyze = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            path,
            "--project",
            &prj,
            "--profile",
            "standard",
        ],
    );
    assert!(
        analyze.status == 0 || analyze.status == 9,
        "analyze exit {}: {}",
        analyze.status,
        analyze.stdout
    );
    let adoc = analyze.assert_envelope("analyze.class");
    let task_id = adoc["data"]["task"]["id"]
        .as_str()
        .expect("analyze returns a task")
        .to_string();

    let report = classveil(home, &["--output", "json", "report", "--task", &task_id]);
    assert_eq!(report.status, 0, "{}\n{}", report.stdout, report.stderr);
    let rdoc = report.assert_envelope("report");
    for key in [
        "task",
        "result",
        "diagnostic_counts",
        "artifacts",
        "report_artifact",
    ] {
        assert!(
            rdoc["data"].get(key).is_some(),
            "report data carries `{key}`"
        );
    }
    let dest = home.join("report.json");
    let written = classveil(
        home,
        &[
            "--output",
            "json",
            "report",
            "--task",
            &task_id,
            "--output-file",
            dest.to_str().unwrap(),
        ],
    );
    assert_eq!(written.status, 0, "{}", written.stdout);
    assert!(!std::fs::read(&dest).expect("report file").is_empty());
}

// --- SK-023: JSONL event stream is consumable line by line (§7.4). ------------

#[test]
fn sk023_jsonl_stream_consumes_as_closed_event_set() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let prj = create_project(home, "skill");
    let r = classveil(
        home,
        &[
            "--output",
            "jsonl",
            "decompile",
            "class",
            corpus_class("Constants").to_str().unwrap(),
            "--project",
            &prj,
        ],
    );
    assert!(
        r.status == 0 || r.status == 9 || r.status == 6,
        "decompile jsonl exit {}: {}",
        r.status,
        r.stderr
    );
    let lines: Vec<Value> = r
        .stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("every stdout line is valid JSON"))
        .collect();
    assert!(!lines.is_empty(), "jsonl must emit event lines");
    assert_eq!(lines[0]["type"], Value::String("task_started".into()));
    let envelope_idx = lines.iter().position(|l| l.get("schema_version").is_some());
    let events: &[Value] = match envelope_idx {
        // A trailing single-line error envelope is legal after the terminal event.
        Some(i) => {
            assert_eq!(lines[i]["status"], Value::String("error".into()));
            &lines[..i]
        }
        None => &lines,
    };
    assert_eq!(
        events.last().expect("at least one event")["type"],
        Value::String("task_completed".into())
    );
    for event in &events[1..events.len() - 1] {
        let ty = event["type"].as_str().unwrap_or_default();
        assert!(
            matches!(ty, "progress" | "diagnostic"),
            "mid-stream events are progress/diagnostic only, got {event}"
        );
    }
    // Progress counts are real or omitted, never fabricated percentages.
    for event in events
        .iter()
        .filter(|e| e["type"] == Value::String("progress".into()))
    {
        assert!(event.get("progress").is_none(), "no percentage field");
        if event.get("completed").is_some() {
            assert!(event.get("total").is_some(), "counts come in pairs");
        }
    }
    // The skill reference documents exactly this closed set.
    let jsonl_ref = skill_read("references/json-output-contract.md");
    for ty in ["task_started", "progress", "diagnostic", "task_completed"] {
        assert!(jsonl_ref.contains(ty), "jsonl contract lists `{ty}`");
    }
}

// --- SK-024: documented command lines exist on the real binary (§13.1). --------

#[test]
fn sk024_documented_commands_are_executable() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Minimal");
    let prj = create_project(home, "doc-check");

    for rel in [
        "workflows/environment-check.md",
        "workflows/inspect-input.md",
        "workflows/decompile-class.md",
        "workflows/decompile-archive.md",
        "workflows/analyze-results.md",
        "workflows/inspect-diagnostics.md",
        "workflows/export-artifacts.md",
    ] {
        let text = skill_read(rel);
        let lines: Vec<&str> = text.lines().collect();
        let mut index = 0;
        while index < lines.len() {
            let Some(args_line) = lines[index].trim_start().strip_prefix("Arguments:") else {
                index += 1;
                continue;
            };
            // A command may wrap onto the following indented lines of the same
            // fenced block; gather the whole token stream before executing.
            let mut tokens: Vec<String> = args_line
                .split_whitespace()
                .filter(|t| !t.starts_with('#'))
                .map(str::to_string)
                .collect();
            index += 1;
            while index < lines.len() {
                let cont = lines[index].trim_start();
                // Continuation lines are the wrapped flags/values only.
                if !(cont.starts_with("--") || cont.starts_with('<')) {
                    break;
                }
                tokens.extend(
                    cont.split_whitespace()
                        .filter(|t| !t.starts_with('#'))
                        .map(str::to_string),
                );
                index += 1;
            }
            // Resolve placeholders: `<PATH>` runs against the real corpus class;
            // every other placeholder gets a neutral temp value so the docs are
            // exercised without touching read-only files or live ids.
            let mut saw_command = false;
            let mut args: Vec<String> = tokens
                .iter()
                .map(|t| {
                    if !t.starts_with('<') {
                        saw_command = true;
                        return t.clone();
                    }
                    let inner = t.trim_matches(|c| c == '<' || c == '>');
                    let value = inner.split('|').next().unwrap_or(inner);
                    match value {
                        "PATH" => class.to_str().unwrap().to_string(),
                        "NAME" => "doc".to_string(),
                        "PROJECT_ID" | "ID" => prj.clone(),
                        "PATH.jar" | "PATH-dir" | "DEST_PATH" | "DEST_DIR" | "DIR" => home
                            .join(format!("doc-{rel}-{index}"))
                            .display()
                            .to_string(),
                        _ => format!("doc-{value}"),
                    }
                })
                .collect();
            assert!(saw_command, "{rel}: empty Arguments block at line {index}");
            // A documented subcommand *alternation* (`<class|jar|directory>`)
            // is a choice, not a value — take a real member so the command
            // itself is executed rather than rejected for the wrong reason.
            if args.get(1).is_some_and(|a| a == "doc-class") {
                args[1] = "class".to_string();
            }
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let r = classveil(home, &refs);
            // Exit 2 means the documented command/flag does not exist at all.
            assert_ne!(
                r.status, 2,
                "{rel}: `classveil {refs:?}` rejected by the parser (exit 2): {}",
                r.stderr
            );
        }
    }
}
