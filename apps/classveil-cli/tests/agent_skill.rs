//! Agent Skill contract tests (JRX-M5-WF-111 §14, SK-001..SK-024).
//!
//! The Skill is Markdown + JSON that instructs an Agent to drive the real
//! `classveil` binary. These tests prove the two things that make the Skill a
//! faithful, safe contract rather than prose: (1) its metadata / directory /
//! references are complete and valid, and (2) every command, flag, envelope
//! field and exit code the Skill promises is exactly what the shipped CLI
//! does — the CLI is the authoritative source (§13.1). Nothing is mocked; the
//! binary is executed the same way an Agent would invoke it, via an argv array.
//!
//! SK-007..SK-013 were written against the project/input/task object layer.
//! That layer is gone: a decompilation is now a one-shot command and the run
//! carries its own result. The requirement ids stay (they are the published
//! acceptance list), but each of these tests now verifies the one-shot form of
//! the same promise — that the Agent reads the truth out of the run it made,
//! instead of making a second query that could disagree with the first.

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
///
/// Line endings are normalised because `core.autocrlf` is a checkout setting, not a
/// property of the Skill: the frontmatter and the declared sections have to parse
/// the same from an LF tree on Linux and a CRLF tree on Windows.
fn skill_read(rel: &str) -> String {
    let path = skill_dir().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("skill file {rel} must be readable ({path:?}): {e}"))
        .replace("\r\n", "\n")
}

/// Absolute path to a Java 8 corpus class at the repository root.
fn corpus_class(name: &str) -> PathBuf {
    repo_root()
        .join("tests/corpus/java8")
        .join(format!("{name}.class"))
}

/// Absolute path of anything under `tests/corpus`.
fn corpus(rel: &str) -> PathBuf {
    repo_root().join("tests/corpus").join(rel)
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A class compiled without `-g`, so recovery can never report it as complete.
///
/// The honesty tests below need a run that stays `Partial`; choosing a class by
/// its fidelity gaps instead makes the sample expire the day one of them is
/// fixed, which is what `java8/Switches.class` did.
fn nodebug_class(name: &str) -> PathBuf {
    corpus(&format!("java8-nodebug/{name}.class"))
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

    fn run_status(&self) -> String {
        self.data()["status"]
            .as_str()
            .unwrap_or_default()
            .to_string()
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

/// The command labels the shipped binary actually answers to, dotted for
/// subcommands (`decompile.class`, `config.show`). Built from the real `--help`
/// output rather than a table in this file, so a command can only be taught by
/// the Skill once the CLI offers it.
fn live_labels() -> Vec<String> {
    let mut labels = Vec::new();
    for top in listed_commands(&help(&["--help"])) {
        labels.push(top.clone());
        for sub in ["decompile", "analyze", "config", "skill"] {
            if top != sub {
                continue;
            }
            for name in listed_commands(&help(&[sub, "--help"])) {
                if name == "help" {
                    continue;
                }
                labels.push(format!("{sub}.{name}"));
            }
        }
    }
    labels
}

/// Runs the binary with `args` and returns stdout as text, ignoring the exit
/// status (`--help` exits 0; this is only used for help probes).
fn help(args: &[&str]) -> String {
    let out = Command::new(bin())
        .args(args)
        .output()
        .expect("help must run");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The names clap lists under `Commands:`, one per indented entry line.
fn listed_commands(help: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut in_commands = false;
    for line in help.lines() {
        if line.trim_end() == "Commands:" {
            in_commands = true;
            continue;
        }
        if !in_commands {
            continue;
        }
        // The block ends at the first line that is not an indented entry.
        if !line.starts_with("  ") || line.trim().is_empty() {
            in_commands = false;
            continue;
        }
        if let Some(name) = line.split_whitespace().next() {
            names.push(name.to_string());
        }
    }
    names
}

/// Everything under `dir`, recursively, as POSIX-style paths relative to it. Used to
/// prove a one-shot run leaves no store residue and writes exactly the tree asked
/// for. The separator is canonicalised because the declared form — in the Skill, in
/// every manifest, and in the unit paths the CLI reports — uses `/`, while a
/// Windows directory listing uses `\`.
fn tree_entries(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .display()
                .to_string()
                .replace('\\', "/");
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(rel);
            }
        }
    }
    out.sort();
    out
}

/// Asserts the data root holds no Classveil state: no database, no artifact
/// store, no log directory. A decompilation must not need any of them.
fn assert_no_store(home: &Path) {
    let leftover = tree_entries(home);
    assert!(
        leftover.is_empty(),
        "one-shot commands must not touch the data root, found {leftover:?}"
    );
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
        "workflows/install-skill.md",
        "examples/inspect-example.json",
        "examples/task-example.json",
        "examples/result-example.json",
        "examples/diagnostic-example.json",
        "examples/environment-check-example.json",
        "examples/skill-install-example.json",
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
    let help_text = help(&["--help"]);
    let listed = listed_commands(&help_text);
    for cmd in [
        "version",
        "doctor",
        "inspect",
        "decompile",
        "analyze",
        "config",
        "skill",
    ] {
        assert!(
            listed.iter().any(|c| c == cmd),
            "help must advertise `{cmd}`, got {listed:?}"
        );
    }

    // The Skill may only teach commands the binary answers to. Checking the
    // documented invocation lines against the live tree turns "the docs drift"
    // from a silent lie into a failing test (§13.1: the CLI is authoritative).
    let labels = live_labels();
    for (rel, first) in documented_invocations() {
        let root = first.first().cloned().unwrap_or_default();
        assert!(
            labels
                .iter()
                .any(|l| *l == root || l.starts_with(&format!("{root}."))),
            "{rel} documents `{root}`, which the CLI does not offer ({labels:?})"
        );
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
    // `version` short-circuits before the application boots, so the environment
    // probe the Skill advertises as "creates nothing" must really create nothing.
    assert_no_store(tmp.path());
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
    let class = corpus_class("Constants");
    let r = classveil(
        home,
        &["--output", "json", "inspect", class.to_str().unwrap()],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("inspect");
    let data = r.data();
    assert!(data["class_entries"].as_u64().unwrap() >= 1);
    assert_eq!(data["total_entries"].as_u64(), Some(1));
    assert_eq!(data["listed"].as_u64(), Some(1));
    let entry = &data["entries"][0];
    assert_eq!(entry["binary_name"], Value::String("Constants".into()));
    assert!(entry["size"].as_u64().unwrap() > 0, "size is reported");
    assert!(
        entry["locator"]["StandaloneFile"]["path"].is_string(),
        "a loose class is located by its own path: {entry}"
    );
    // The hash identifies one file; a directory input has no single hash.
    assert_eq!(
        data["source_hash"]["algorithm"],
        Value::String("Sha256".into())
    );
    assert!(
        data["source_hash"]["value"]
            .as_str()
            .is_some_and(|h| !h.is_empty())
    );
    assert_no_store(home);
}

// --- SK-006: Inspect an archive (JAR/ZIP) (§7.4). -----------------------------

#[test]
fn sk006_inspect_archive_reports_entries() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    // The archive is staged outside the data root, so `assert_no_store` below
    // measures the CLI's writes and not the test fixture.
    let work = tempfile::tempdir().expect("work");
    let jar = work.path().join("two.zip");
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
        &["--output", "json", "inspect", jar.to_str().unwrap()],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    r.assert_envelope("inspect");
    let data = r.data();
    assert_eq!(data["class_entries"].as_u64(), Some(2));
    assert_eq!(data["rejected_entries"].as_u64(), Some(0));
    let names: Vec<&str> = data["entries"]
        .as_array()
        .expect("entries array")
        .iter()
        .map(|e| e["binary_name"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(names, vec!["Constants", "Minimal"], "entry order is stable");
    let locator = &data["entries"][0]["locator"];
    assert!(
        locator["ArchiveEntry"]["entry_name"].is_string()
            && locator["ArchiveEntry"]["archive_path"].is_string(),
        "an archived class is located inside its archive: {locator}"
    );
    assert_no_store(home);
}

// --- SK-007: A decompile runs one-shot and ends terminal (§7.3). --------------

#[test]
fn sk007_decompile_runs_one_shot_and_reports_a_terminal_state() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let out = home.join("src");
    let class = corpus_class("Minimal");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            class.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "decompile exit {}: {}",
        r.status,
        r.stderr
    );
    r.assert_envelope("decompile.class");
    let data = r.data();
    // The old contract asked for a task id a caller could poll. There is nothing
    // to poll: the run's identity is a label on the result it already returned.
    let run_id = data["run_id"].as_str().expect("run_id").to_string();
    assert!(run_id.starts_with("run-"), "run id shape: {run_id}");
    assert_eq!(data["input"], Value::String(class.display().to_string()));
    assert_eq!(data["kind"], Value::String("class".into()));
    let status = data["status"].as_str().unwrap_or_default().to_string();
    assert!(
        matches!(
            status.as_str(),
            "Completed" | "CompletedWithWarnings" | "Partial"
        ),
        "a returned run is terminal, got {status}"
    );
    let classes = &data["classes"];
    let total = classes["total"].as_u64().unwrap();
    assert!(total >= 1, "the input is one class");
    assert_eq!(
        total,
        classes["completed"].as_u64().unwrap()
            + classes["partial"].as_u64().unwrap()
            + classes["failed"].as_u64().unwrap(),
        "class counts add up"
    );
    // `-o` is the export: the sources land under the destination and nowhere else.
    assert_eq!(data["exported_count"].as_u64(), Some(1));
    assert!(
        data["export_skipped"]
            .as_array()
            .is_some_and(|s| s.is_empty())
    );
    assert_eq!(tree_entries(&out), vec!["Minimal.java"]);
    // …and the data root is untouched, which is the point of the one-shot form.
    let mut residue: Vec<String> = tree_entries(home)
        .into_iter()
        .filter(|rel| !rel.starts_with("src"))
        .collect();
    residue.sort();
    assert!(
        residue.is_empty(),
        "one-shot run wrote {residue:?} to --home"
    );
}

// --- SK-008: The run reports its own real state (§8.2). -----------------------

#[test]
fn sk008_the_report_matches_the_files_and_the_human_view() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let out = home.join("tree");
    let dir = corpus("pkg");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "directory",
            dir.to_str().unwrap(),
            "-o",
            out.to_str().unwrap(),
        ],
    );
    assert!(r.status == 0 || r.status == 9, "{}", r.stderr);
    let data = r.data();
    assert_eq!(data["kind"], Value::String("directory".into()));

    // What the run says it produced is what is on disk — no second query that
    // could disagree, because no second query exists.
    let units = data["units"].as_array().expect("units array");
    assert_eq!(
        units.len(),
        data["exported_count"].as_u64().unwrap() as usize,
        "every reported unit is a written file"
    );
    let files: Vec<&str> = units.iter().map(|u| u["file"].as_str().unwrap()).collect();
    assert!(files.contains(&"Greeter.java") && files.contains(&"Counter.java"));
    let on_disk = tree_entries(&out);
    for unit in units {
        let rel = unit_path(unit);
        assert!(
            on_disk.contains(&rel),
            "unit {unit} must be exported at {rel}, found {on_disk:?}"
        );
        assert!(
            matches!(
                unit["status"].as_str().unwrap_or_default(),
                "Completed" | "Partial" | "Failed" | "Cancelled"
            ),
            "unit status is on the published vocabulary: {unit}"
        );
        assert!(
            unit["lines"].as_u64().unwrap() > 0,
            "units report line counts"
        );
    }

    // The human summary is the same answer in prose, not a second opinion.
    let h = classveil(
        home,
        &[
            "decompile",
            "directory",
            dir.to_str().unwrap(),
            "-o",
            home.join("human").to_str().unwrap(),
        ],
    );
    assert_eq!(h.status, 0, "{}", h.stderr);
    assert!(
        h.stdout.contains(&format!("Status: {}", r.run_status())),
        "human view states the run status: {}",
        h.stdout
    );
}

/// The `--output-dir`-relative path a reported unit is written to, derived from
/// the package the CLI read out of the source itself.
fn unit_path(unit: &Value) -> String {
    let package = unit["package"].as_str().unwrap_or_default();
    let file = unit["file"].as_str().unwrap_or_default();
    if package.is_empty() {
        return file.to_string();
    }
    format!("{}/{file}", package.replace('.', "/"))
}

// --- SK-009: A stopped run reports the stop, not a success (§8.3). ------------

#[test]
fn sk009_a_timed_out_run_never_claims_success() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    // `HugeMethod.class` is the corpus's known-slow input: it cannot finish in a
    // second, so the deadline provably fires rather than racing to completion.
    let huge = corpus("stability/HugeMethod.class");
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
    // 6 ANALYSIS_ERROR per the published TimedOut mapping (§8.2, §11.2).
    assert_eq!(r.status, 6, "{}", r.stdout);
    let doc = r.assert_envelope("decompile.class");
    assert_eq!(doc["status"], Value::String("error".into()));
    assert!(doc["data"].is_null(), "a stopped run publishes no result");
    assert!(
        doc["error"]["code"].as_str().unwrap().starts_with("CV-"),
        "the stop is explained by a stable code: {doc}"
    );
    // The Skill must report the actual state. Nothing here may read as accepted,
    // complete or partially complete.
    let text = r.stdout.to_lowercase();
    assert!(
        !text.contains("\"success\"") && !text.contains("completed"),
        "a timed-out run must not present a success or completion: {text}"
    );
}

// --- SK-010: The result payload carries the hierarchy (§7.5). -----------------

#[test]
fn sk010_result_payload_carries_class_and_unit_layers() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Constants");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            class.to_str().unwrap(),
            "--profile",
            "standard",
        ],
    );
    assert!(r.status == 0 || r.status == 9, "{}", r.stdout);
    r.assert_envelope("analyze.class");
    let data = r.data();
    assert!(
        data["classes"]["total"].as_u64().unwrap() >= 1,
        "class layer"
    );
    assert!(data["classes"]["completed"].as_u64().is_some());
    assert!(data["classes"]["partial"].as_u64().is_some());
    assert!(data["classes"]["failed"].as_u64().is_some());
    let units = data["units"].as_array().expect("unit layer is an array");
    assert!(
        !units.is_empty(),
        "`standard` generates source, so units appear"
    );
    // `analyze` never exports; the fields exist and say so.
    assert!(data["exported_dir"].is_null() && data["exported_count"].is_null());
    assert_no_store(home);
}

// --- SK-011: A Partial result is never reported as complete (§9.1, AC-021). ---

#[test]
fn sk011_partial_result_is_never_reported_as_complete() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    // The input carries no `LocalVariableTable`, so the recovery has locals left
    // unrecovered to report whatever the engine improves (§11.1, AC-021).
    let nodebug = nodebug_class("Minimal");
    let path = nodebug.to_str().unwrap();
    let lenient = classveil(home, &["--output", "json", "decompile", "class", path]);
    assert_eq!(lenient.status, 0, "{}", lenient.stdout);
    assert_eq!(
        lenient.json()["status"],
        Value::String("partial".into()),
        "the command says partial, not success: {}",
        lenient.stdout
    );
    assert_eq!(lenient.data()["status"], Value::String("Partial".into()));
    assert_eq!(lenient.data()["classes"]["partial"].as_u64(), Some(1));
    assert_eq!(lenient.data()["classes"]["completed"].as_u64(), Some(0));

    // A caller that needs complete Java is told in its own currency: exit 9.
    let strict = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            path,
            "--require-complete",
        ],
    );
    assert_eq!(strict.status, 9, "{}", strict.stdout);
    assert_eq!(strict.json()["status"], Value::String("partial".into()));
}

// --- SK-012: Diagnostics ride along with the run (§7.6). ---------------------

#[test]
fn sk012_diagnostics_are_read_from_the_run_itself() {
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
    assert!(r.status == 0 || r.status == 9, "{}", r.stdout);
    let payload = r.data();
    let diagnostics = payload["diagnostics"].as_array().expect("diagnostics");
    assert!(
        !diagnostics.is_empty(),
        "a no-debug class must report what it could not recover"
    );
    let severities = ["Trace", "Info", "Warning", "Error", "Fatal"];
    for d in diagnostics {
        // The published record shape, exactly seven keys (§json-output-contract).
        for key in [
            "code",
            "severity",
            "message",
            "class_id",
            "method_id",
            "stage",
            "bytecode_offset",
        ] {
            assert!(d.get(key).is_some(), "diagnostic must carry `{key}`: {d}");
        }
        assert!(
            d["code"].as_str().is_some_and(|c| c.starts_with("CV-")),
            "stable code, never invented prose: {d}"
        );
        assert!(
            severities.contains(&d["severity"].as_str().unwrap_or_default()),
            "severity is on the published scale: {d}"
        );
        assert!(d["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
    // The reference documents the same record it tells the Agent to read.
    let doc = skill_read("references/diagnostic-reference.md");
    for key in ["severity", "stage", "bytecode_offset", "method_id"] {
        assert!(doc.contains(key), "diagnostic reference documents `{key}`");
    }
}

// --- SK-013: Export goes through the controlled CLI flow (§7.7). -------------

#[test]
fn sk013_export_writes_a_package_tree() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    // `tests/corpus/pkg` declares real packages, so the tree has depth to prove.
    let dir = corpus("pkg");
    let dest = home.join("exported");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "directory",
            dir.to_str().unwrap(),
            "-o",
            dest.to_str().unwrap(),
        ],
    );
    assert!(r.status == 0 || r.status == 9, "{}", r.stderr);
    let data = r.data();
    assert_eq!(
        data["exported_dir"].as_str(),
        Some(dest.display().to_string().as_str())
    );
    // Package name drives the layout, not the class file's own location.
    assert_eq!(
        tree_entries(&dest),
        vec![
            "com/example/Greeter.java".to_string(),
            "com/example/util/Counter.java".to_string()
        ],
        "the export mirrors declared packages"
    );
    assert!(
        data["export_skipped"]
            .as_array()
            .is_some_and(|s| s.is_empty())
    );
}

// --- SK-014: JSON parsing holds for examples and live output (§6). ------------

#[test]
fn sk014_examples_conform_to_the_envelope_contract() {
    let labels = live_labels();
    for rel in [
        "examples/inspect-example.json",
        "examples/task-example.json",
        "examples/result-example.json",
        "examples/diagnostic-example.json",
        "examples/environment-check-example.json",
        "examples/skill-install-example.json",
    ] {
        let text = skill_read(rel);
        let doc: Value =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{rel} must be JSON: {e}"));
        validate_envelope(&doc);
        let command = doc["command"].as_str().unwrap_or_default();
        assert!(
            labels.iter().any(|l| l == command),
            "{rel} teaches command {command:?}, which the CLI does not offer ({labels:?})"
        );
        // A one-shot example must carry the one-shot payload keys, so an Agent
        // that copies from the example does not reach for a retired shape.
        if command.starts_with("decompile.") || command.starts_with("analyze.") {
            for key in ["run_id", "classes", "units", "diagnostics"] {
                assert!(
                    doc["data"].get(key).is_some(),
                    "{rel}: {command} data must carry `{key}`"
                );
            }
        }
    }
}

// --- SK-015: A bounded listing states that it is bounded (§6.4). --------------

#[test]
fn sk015_listing_bounds_are_honest() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    // There is no pagination any more, so the only list the CLI can truncate is
    // `inspect.entries`. Its bound must be visible in the payload itself.
    let dir = corpus("m3");
    let r = classveil(
        home,
        &["--output", "json", "inspect", dir.to_str().unwrap()],
    );
    assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
    let data = r.data();
    let total = data["total_entries"].as_u64().unwrap();
    let listed = data["listed"].as_u64().unwrap();
    assert_eq!(
        listed as usize,
        data["entries"].as_array().unwrap().len(),
        "`listed` counts the entries actually returned"
    );
    assert!(
        listed <= total,
        "listed {listed} cannot exceed total {total}"
    );
    if listed < total {
        assert_eq!(listed, 25, "the documented entry cap is 25, got {listed}");
    }
    // The run payloads (`units`, `diagnostics`) carry everything: an Agent must
    // not be told to page through them.
    let contract = skill_read("references/json-output-contract.md").to_lowercase();
    assert!(
        contract.contains("no pagination"),
        "the contract must say a run's lists come back complete"
    );
    assert!(
        !contract.contains("\"limit\"") || !contract.contains("has_more"),
        "the contract must not promise pagination fields the CLI does not send"
    );
}

// --- SK-016: Exit codes are explained from the process status (§11.2). --------

#[test]
fn sk016_exit_codes_match_the_published_policy() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // Missing input path → INPUT (3) (§15.1, TECH-014 §8.2).
    let bad_input = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            "/nope/absent.class",
        ],
    );
    assert_eq!(bad_input.status, 3, "{}", bad_input.stdout);
    let doc = bad_input.assert_envelope("decompile.class");
    assert_eq!(doc["status"], Value::String("error".into()));
    assert!(doc["error"]["code"].as_str().unwrap().starts_with("CV-"));

    // Malformed invocation (missing subcommand) → INVALID_ARGS (2), by clap.
    let no_sub = classveil(home, &["analyze"]);
    assert_eq!(no_sub.status, 2, "clap should reject with exit 2");

    // A successful one-shot run answers 0, whatever its recovery status was.
    let ok = classveil(
        home,
        &[
            "--output",
            "json",
            "inspect",
            corpus_class("Minimal").to_str().unwrap(),
        ],
    );
    assert_eq!(ok.status, 0, "{}", ok.stdout);
}

// --- SK-017: Shell-injection attempts are inert (§10.2). ----------------------

#[test]
fn sk017_malicious_args_cannot_execute_commands() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // A marker the injected `touch` would create if the CLI used a shell.
    let marker = home.join("injected.marker");
    let evil = format!("nonexistent.class; touch {}", marker.display());
    let r = classveil(home, &["--output", "json", "decompile", "class", &evil]);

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

    let spaced = home.join("with space/My Class.class");
    std::fs::create_dir_all(spaced.parent().unwrap()).expect("create nested dir");
    std::fs::copy(corpus_class("Minimal"), &spaced).expect("copy class");
    let path = spaced.to_str().unwrap();

    let inspect = classveil(home, &["--output", "json", "inspect", path]);
    assert_eq!(inspect.status, 0, "{}\n{}", inspect.stdout, inspect.stderr);
    assert_eq!(inspect.data()["class_entries"].as_u64(), Some(1));

    let dest = home.join("out dir");
    let decompile = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            path,
            "-o",
            dest.to_str().unwrap(),
        ],
    );
    assert!(
        decompile.status == 0 || decompile.status == 9,
        "{}",
        decompile.stdout
    );
    assert_eq!(tree_entries(&dest), vec!["Minimal.java"]);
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
    let dest = home.join("src");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            corpus_class("Constants").to_str().unwrap(),
            "-o",
            dest.to_str().unwrap(),
        ],
    );
    assert!(r.status == 0 || r.status == 9, "{}", r.stdout);
    let written = dest.join("Constants.java");
    let text = std::fs::read_to_string(&written).expect("exported text");
    assert!(
        text.contains("class") || text.contains("package"),
        "recovered source is data"
    );
    // The Java text is echoed back in the payload too, so an Agent that only
    // reads the JSON still handles it as untrusted data and never a directive.
    assert!(
        !r.stdout.to_lowercase().contains("run this"),
        "the payload must not invite execution"
    );
}

// --- SK-021: Environment-check workflow executes end-to-end (M6-WF-05). -------

#[test]
fn sk021_environment_check_workflow_runs() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // The workflow's documented steps, in order, against the real binary. There
    // is no `init` step: `doctor` performs first-run setup when it is asked to.
    let version = classveil(home, &["--output", "json", "version"]);
    assert_eq!(version.status, 0, "{}", version.stderr);
    version.assert_envelope("version");

    let doctor = classveil(home, &["--output", "json", "doctor"]);
    assert_eq!(doctor.status, 0, "{}", doctor.stdout);
    let ddoc = doctor.assert_envelope("doctor");
    assert_eq!(ddoc["data"]["healthy"], Value::Bool(true));
    // `doctor` reports what the environment holds: an in-memory store, nothing
    // persisted, so no schema version can be read back on a later run.
    assert_eq!(ddoc["data"]["store"], Value::String("memory".into()));
    assert_eq!(ddoc["data"]["persistent"], Value::Bool(false));
    assert!(ddoc["data"]["paths"]["data_root"].is_string());

    let validate = classveil(home, &["--output", "json", "config", "validate"]);
    assert_eq!(validate.status, 0, "{}", validate.stdout);
    let cpath = classveil(home, &["--output", "json", "config", "path"]);
    assert_eq!(cpath.status, 0, "{}", cpath.stdout);
    let pdoc = cpath.assert_envelope("config.path");
    for key in ["data_root", "config_dir", "logs"] {
        assert!(pdoc["data"][key].is_string(), "config path reports `{key}`");
    }

    // The workflow document must actually teach this verified sequence; its
    // fenced `Arguments:` lines are the token stream an Agent would run.
    let wf = skill_read("workflows/environment-check.md");
    let documented: Vec<Vec<String>> = documented_arguments(&wf);
    let steps: &[&[&str]] = &[
        &["version"],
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
    assert!(
        !documented
            .iter()
            .any(|args| args.contains(&"init".to_string())),
        "the removed `init` command must not survive in the workflow: {documented:?}"
    );
    let skill = skill_read("SKILL.md");
    assert!(
        skill.contains("environment-check.md"),
        "SKILL.md workflow selection must map the environment check"
    );
}

// --- SK-022: inspect → decompile → analyze round-trip on one input. -----------

#[test]
fn sk022_one_shot_round_trip() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus("pkg/com/example/Greeter.class");
    let path = class.to_str().unwrap();

    // Nothing has to be registered before a decompilation: the same path feeds
    // all three commands and no step depends on the previous one's identity.
    let inspect = classveil(home, &["--output", "json", "inspect", path]);
    assert_eq!(inspect.status, 0, "{}\n{}", inspect.stdout, inspect.stderr);
    inspect.assert_envelope("inspect");

    let dest = home.join("round");
    let decompile = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            path,
            "-o",
            dest.to_str().unwrap(),
        ],
    );
    assert!(
        decompile.status == 0 || decompile.status == 9,
        "{}",
        decompile.stdout
    );
    let ddoc = decompile.assert_envelope("decompile.class");
    assert_eq!(
        ddoc["data"]["units"][0]["package"].as_str(),
        Some("com.example"),
        "the package is read from the class, not the path"
    );

    let analyze = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            path,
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
    assert_eq!(
        adoc["data"]["classes"]["total"].as_u64(),
        ddoc["data"]["classes"]["total"].as_u64(),
        "the two commands must see the same input size"
    );

    // The whole round trip leaves no database behind; only the export exists.
    let residue: Vec<String> = tree_entries(home)
        .into_iter()
        .filter(|rel| !rel.starts_with("round"))
        .collect();
    assert!(residue.is_empty(), "round trip wrote {residue:?} to --home");
}

// --- SK-023: JSONL event stream is consumable line by line (§7.4). ------------

#[test]
fn sk023_jsonl_stream_consumes_as_closed_event_set() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let r = classveil(
        home,
        &[
            "--output",
            "jsonl",
            "decompile",
            "class",
            nodebug_class("Minimal").to_str().unwrap(),
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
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
    let last = events.last().expect("at least one event");
    assert_eq!(last["type"], Value::String("task_completed".into()));
    assert_eq!(
        last["task_id"], lines[0]["task_id"],
        "the stream must describe one run throughout"
    );
    for event in &events[1..events.len() - 1] {
        let ty = event["type"].as_str().unwrap_or_default();
        assert_eq!(
            ty, "diagnostic",
            "a one-shot stream carries diagnostics between its boundary events, got {event}"
        );
    }
    // No progress line may appear: the pipeline reports nothing until it ends, so
    // an interim count could only be invented (§7.6).
    assert!(
        !events
            .iter()
            .any(|e| e["type"] == Value::String("progress".into())),
        "one-shot runs must not emit a progress event: {}",
        r.stdout
    );
    // `task_completed.success` mirrors the run status, never the exit code.
    assert_eq!(last["status"], Value::String("Partial".into()));
    assert_eq!(last["success"], Value::Bool(true));

    // The skill reference documents exactly this closed set — and says plainly
    // that the schema's fourth event kind is not emitted here.
    let jsonl_ref = skill_read("references/json-output-contract.md");
    for ty in ["task_started", "diagnostic", "task_completed"] {
        assert!(jsonl_ref.contains(ty), "jsonl contract lists `{ty}`");
    }
    assert!(
        jsonl_ref.contains("no **`progress`** line")
            || jsonl_ref.contains("emits **no** `progress`"),
        "jsonl contract must state that a one-shot run emits no progress line"
    );
}

// --- SK-024: documented command lines exist on the real binary (§13.1). --------

#[test]
fn sk024_documented_commands_are_executable() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let class = corpus_class("Minimal");

    for rel in [
        "workflows/environment-check.md",
        "workflows/inspect-input.md",
        "workflows/decompile-class.md",
        "workflows/decompile-archive.md",
        "workflows/analyze-results.md",
        "workflows/inspect-diagnostics.md",
        "workflows/export-artifacts.md",
        "workflows/install-skill.md",
    ] {
        let text = skill_read(rel);
        let blocks = documented_arguments(&text);
        assert!(!blocks.is_empty(), "{rel} must document its invocations");
        for tokens in blocks {
            // Resolve placeholders: `<PATH>` runs against the real corpus class;
            // every other placeholder gets a neutral temp value so the docs are
            // exercised without touching read-only files or live ids.
            let mut saw_command = false;
            let args: Vec<String> = tokens
                .iter()
                .map(|t| {
                    if !t.starts_with('<') {
                        saw_command = true;
                        return t.clone();
                    }
                    let inner = t.trim_matches(|c| c == '<' || c == '>');
                    // `<a|b|c>` documents a *choice* among real values — a
                    // subcommand or an enum member — not a path. Take the first
                    // member verbatim, so the command is executed rather than
                    // rejected for the wrong reason.
                    if inner.contains('|') {
                        return inner.split('|').next().unwrap_or(inner).to_string();
                    }
                    match inner {
                        "PATH" => class.to_str().unwrap().to_string(),
                        "NAME" => "doc".to_string(),
                        // The real payload, so the documented install line can be run.
                        "SKILL_DIR" => skill_dir().display().to_string(),
                        "SKILLS_DIR" | "PATH.jar" | "PATH-dir" | "DEST_PATH" | "DEST_DIR"
                        | "DIR" => home
                            .join(format!("doc-{}", sanitize(rel)))
                            .display()
                            .to_string(),
                        _ => format!("doc-{inner}"),
                    }
                })
                .collect();
            assert!(saw_command, "{rel}: empty Arguments block in {tokens:?}");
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

/// Collects every `Arguments:` line in a workflow document, joining the wrapped
/// continuation lines (a bare `--flag` or `<PLACEHOLDER>` on its own line) into
/// the same token stream, exactly as an Agent reading the block would.
fn documented_arguments(text: &str) -> Vec<Vec<String>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let Some(args_line) = lines[index].trim_start().strip_prefix("Arguments:") else {
            index += 1;
            continue;
        };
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
        blocks.push(tokens);
    }
    blocks
}

/// `(file, first-token)` pairs for every documented invocation across workflows.
fn documented_invocations() -> Vec<(String, Vec<String>)> {
    [
        "workflows/environment-check.md",
        "workflows/inspect-input.md",
        "workflows/decompile-class.md",
        "workflows/decompile-archive.md",
        "workflows/analyze-results.md",
        "workflows/inspect-diagnostics.md",
        "workflows/export-artifacts.md",
        "workflows/install-skill.md",
    ]
    .into_iter()
    .flat_map(|rel| {
        documented_arguments(&skill_read(rel))
            .into_iter()
            .map(move |args| (rel.to_string(), args))
    })
    .collect()
}

/// Makes a path-like string safe to embed in a file name.
fn sanitize(rel: &str) -> String {
    rel.replace(['/', '.'], "-")
}
