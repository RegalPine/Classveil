//! CLI contract freeze tests (M6-WF-04, JRX-TECH-014).
//!
//! These black-box tests pin the *published* surface: the §4.2/§4.3 command
//! tree, the §8.2 exit-code table, the §7.3 JSON envelope shape, the §7.4
//! JSONL event stream and the §7.5 schema versioning. If one of these fails,
//! the contract shipped to scripts and the Agent Skill changed — treat it as
//! a breaking change requiring a contract amendment, not a test to relax.
//!
//! The tree is the post-simplification set: everything that turns class bytes
//! into Java runs one-shot, so no command here needs a project and no
//! decompilation leaves any store behind (CT-007).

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

/// A class that declares `package com.example`, so its export path proves the
/// writer builds one folder per package segment instead of flattening.
fn packaged_class() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/pkg/com/example/Greeter.class")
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

/// The first-level commands the published CLI accepts, and nothing else.
const COMMANDS: [&str; 7] = [
    "version",
    "doctor",
    "inspect",
    "decompile",
    "analyze",
    "config",
    "skill",
];

/// Command families that were removed with the store-backed project/input/task
/// model. They must stay absent: a help tree that quietly grows them back is a
/// breaking contract change in the other direction.
const RETIRED: [&str; 9] = [
    "init",
    "project",
    "import",
    "input",
    "task",
    "result",
    "artifact",
    "diagnostic",
    "report",
];

// --- CT-001: the frozen top-level command tree (§4.2) ---

#[test]
fn ct001_top_level_command_tree_is_frozen() {
    let out = Command::new(bin())
        .arg("--help")
        .output()
        .expect("help must run");
    assert_eq!(out.status.code(), Some(0));
    let help = String::from_utf8_lossy(&out.stdout);
    let listed = listed_commands(&help);
    // The published set, exactly: `help` is clap's own built-in.
    let mut expected = COMMANDS.to_vec();
    expected.push("help");
    expected.sort_unstable();
    assert_eq!(
        listed, expected,
        "the first-level command tree changed:\n{help}"
    );

    // Each retired family is rejected by the parser rather than shadowed by a
    // `help`-style fallback: 2 ARGUMENT_ERROR is the published parser code.
    let tmp = tempfile::tempdir().expect("temp");
    for retired in RETIRED {
        let r = classveil(tmp.path(), &[retired, "list"]);
        assert_eq!(
            r.status, 2,
            "retired command '{retired}' still resolves:\n{}",
            r.stdout
        );
    }
}

/// The names clap lists under `Commands:`, one per indented entry line.
fn listed_commands(help: &str) -> Vec<&str> {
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
        // Entry lines are indented; the section ends at the next blank line.
        if !line.starts_with(' ') {
            break;
        }
        if let Some(name) = line.split_whitespace().next() {
            names.push(name);
        }
    }
    names.sort_unstable();
    names
}

// --- CT-002: every command family answers --help with exit 0 ---

#[test]
fn ct002_help_works_for_every_command_family() {
    let tmp = tempfile::tempdir().expect("temp");
    // A home that does not exist yet: answering `--help` must not create it.
    let home = tmp.path().join("unused-home");
    for family in [
        vec!["version"],
        vec!["doctor"],
        vec!["inspect"],
        vec!["decompile"],
        vec!["decompile", "class"],
        vec!["decompile", "jar"],
        vec!["decompile", "directory"],
        vec!["analyze"],
        vec!["analyze", "class"],
        vec!["analyze", "directory"],
        vec!["config"],
        vec!["config", "show"],
        vec!["skill"],
        vec!["skill", "install"],
        vec!["skill", "list"],
        vec!["skill", "uninstall"],
    ] {
        let mut args = family.clone();
        args.push("--help");
        let r = classveil(&home, &args);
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
    // `--help` never needs the store, so a home that cannot be created is fine.
    assert!(!home.exists(), "--help created a data root: {home:?}");
}

// --- CT-003: one-shot commands answer without a project ---

#[test]
fn ct003_inspect_and_decompile_round_trip_with_no_project() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
    let out_dir = tmp.path().join("src-out");
    let class = packaged_class();
    let path = class.to_str().expect("utf8");

    // inspect: the structure summary comes from a scan and writes nothing.
    let inspect = classveil(home, &["--output", "json", "inspect", path]);
    assert_eq!(inspect.status, 0, "{}\n{}", inspect.stdout, inspect.stderr);
    let doc = inspect.json();
    assert_eq!(doc["command"], Value::String("inspect".into()));
    let data = inspect.data();
    assert_eq!(data["input"], Value::String(path.to_string()));
    assert_eq!(data["class_entries"], Value::from(1));
    assert_eq!(data["total_entries"], Value::from(1));

    // decompile: runs, exports under the package the source declares.
    let run = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            path,
            "-o",
            &out_dir.to_string_lossy(),
        ],
    );
    assert_eq!(run.status, 0, "{}\n{}", run.stdout, run.stderr);
    let doc = run.json();
    assert_eq!(doc["command"], Value::String("decompile.class".into()));
    let data = doc["data"].clone();
    assert!(
        data["run_id"]
            .as_str()
            .is_some_and(|s| s.starts_with("run-"))
    );
    assert_eq!(data["kind"], Value::String("class".into()));
    assert_eq!(data["classes"]["total"], Value::from(1));
    assert_eq!(data["exported_count"], Value::from(1));
    let unit = &data["units"][0];
    assert_eq!(unit["package"], Value::String("com.example".into()));
    assert!(unit["file"].as_str().is_some_and(|f| f.ends_with(".java")));

    let exported = out_dir.join("com").join("example").join("Greeter.java");
    assert!(
        exported.exists(),
        "export must build one folder per package segment, not flatten: {}",
        list_tree(&out_dir)
    );
    let text = std::fs::read_to_string(&exported).expect("exported source");
    assert!(
        text.contains("package com.example;"),
        "exported source lost its package declaration:\n{text}"
    );
}

// --- CT-004: JSONL contract (§7.4/§7.5) ---

#[test]
fn ct004_jsonl_stream_and_envelope_lines() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();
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

    // A one-shot run in JSONL mode: the §7.4 event stream, terminal event last,
    // and no trailing envelope because the event lines already carry the outcome.
    let run = classveil(home, &["--output", "jsonl", "decompile", "class", path]);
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
    // A one-shot run reports no interim counts: the pipeline answers once, at the
    // end, so inventing `progress` lines here would be the §7.6 violation.
    for event in &events[1..events.len() - 1] {
        assert_eq!(
            event["type"],
            Value::String("diagnostic".into()),
            "unexpected streamed event: {event}"
        );
    }
}

// --- CT-005: exit-code table spot checks (§8.2) ---

#[test]
fn ct005_exit_code_table_matches_spec() {
    let tmp = tempfile::tempdir().expect("temp");
    let home = tmp.path();

    // 2 ARGUMENT_ERROR: parser rejects an unknown profile value.
    let bad = classveil(
        home,
        &[
            "--output",
            "json",
            "analyze",
            "class",
            corpus_class("Constants").to_str().unwrap(),
            "--profile",
            "do-anything",
        ],
    );
    assert_eq!(bad.status, 2, "{}", bad.stdout);

    // 3 INPUT_ERROR: path does not exist.
    let missing = classveil(
        home,
        &["--output", "json", "decompile", "class", "/no/such.class"],
    );
    assert_eq!(missing.status, 3, "{}", missing.stdout);

    // 2 ARGUMENT_ERROR: a one-shot command no longer accepts --project at all.
    let stale = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            corpus_class("Constants").to_str().unwrap(),
            "--project",
            "p-1",
        ],
    );
    assert_eq!(stale.status, 2, "--project must be gone: {}", stale.stdout);

    // 9 PARTIAL_SUCCESS under --require-complete on partial output.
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

// --- CT-007: a one-shot run leaves nothing behind ---

#[test]
fn ct007_decompile_leaves_no_store_behind() {
    let tmp = tempfile::tempdir().expect("temp");
    // A home of its own, so anything the run writes is visible here.
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).expect("home");
    let out_dir = tmp.path().join("out");

    for (name, args) in [
        (
            "inspect",
            vec![
                "--output",
                "json",
                "inspect",
                packaged_class().to_str().unwrap(),
            ],
        ),
        (
            "decompile",
            vec![
                "--output",
                "json",
                "decompile",
                "directory",
                corpus_class("Constants")
                    .parent()
                    .unwrap()
                    .to_str()
                    .unwrap(),
                "-o",
                &out_dir.to_string_lossy(),
                "--timeout",
                "120",
            ],
        ),
        (
            "analyze",
            vec![
                "--output",
                "json",
                "analyze",
                "class",
                corpus_class("Constants").to_str().unwrap(),
                "--profile",
                "quick",
            ],
        ),
    ] {
        let r = classveil(&home, &args);
        assert_eq!(r.status, 0, "{name} exited {}: {}", r.status, r.stderr);
    }

    // Nothing under the data root: no database, no artifact store, no log file.
    let left = list_tree(&home);
    assert_eq!(
        left, "<empty>",
        "a one-shot run persisted something:\n{left}"
    );
    // And the export really did happen, so the run was not a silent no-op.
    assert!(
        std::fs::read_dir(&out_dir).is_ok_and(|mut entries| entries.next().is_some()),
        "the decompile export wrote no files: {}",
        list_tree(&out_dir)
    );
}

// --- CT-008: the skill commands deliver a payload and never touch the data root ---

/// The provenance file `skill install` leaves behind (JRX-TECH-015 §16.4).
const SKILL_MARKER: &str = ".classveil-install.json";

/// The published skill directory name (§16.1).
fn skill_source() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/classveil-java-analysis")
}

/// `status` of the first target in an envelope.
fn first_target(output: &Run) -> Value {
    output.data()["targets"][0].clone()
}

#[test]
fn ct008_skill_install_list_uninstall_round_trip() {
    let tmp = tempfile::tempdir().expect("temp");
    // A home that no skill command may create: they answer without a composition
    // root, so the data root stays untouched (§4.3 lightweight mode).
    let home = tmp.path().join("unused-home");
    let root = tmp.path().join("skills");
    let root_text = root.to_string_lossy().into_owned();
    let source_text = skill_source().to_string_lossy().into_owned();
    let install = [
        "skill",
        "install",
        "--dir",
        &root_text,
        "--source",
        &source_text,
    ];

    // A plan writes nothing, anywhere.
    let mut args = vec!["--output", "json"];
    args.extend_from_slice(&install);
    args.push("--dry-run");
    let planned = classveil(&home, &args);
    assert_eq!(planned.status, 0, "{}\n{}", planned.stdout, planned.stderr);
    assert_eq!(
        planned.json()["command"],
        Value::String("skill.install".into())
    );
    assert_eq!(planned.data()["dry_run"], Value::Bool(true));
    assert_eq!(
        first_target(&planned)["status"],
        Value::String("would_install".into())
    );
    assert!(
        !root.exists(),
        "--dry-run wrote a skill tree:\n{}",
        list_tree(&root)
    );

    let mut plain = vec!["--output", "json"];
    plain.extend_from_slice(&install);
    let installed = classveil(&home, &plain);
    assert_eq!(
        installed.status, 0,
        "{}\n{}",
        installed.stdout, installed.stderr
    );
    assert_eq!(
        first_target(&installed)["status"],
        Value::String("installed".into())
    );
    let dest = root.join("classveil-java-analysis");
    assert!(
        dest.join("SKILL.md").is_file(),
        "no SKILL.md: {}",
        list_tree(&dest)
    );
    assert!(
        dest.join(SKILL_MARKER).is_file(),
        "no provenance marker, so §16.4 cannot be enforced"
    );

    // Re-running says so instead of rewriting every file.
    let again = classveil(&home, &plain);
    assert_eq!(
        first_target(&again)["status"],
        Value::String("unchanged".into()),
        "{}",
        again.stdout
    );
    assert_eq!(first_target(&again)["written"], Value::from(0));

    // A file the user edited is theirs: it survives, and the run fails loudly
    // rather than silently keeping or replacing it (§16.4).
    std::fs::write(dest.join("SKILL.md"), "# hand-tuned\n").expect("edit");
    let conflicted = classveil(&home, &plain);
    assert_eq!(conflicted.status, 1, "{}", conflicted.stdout);
    assert_eq!(
        conflicted.json()["error"]["code"],
        Value::String("CV-CLI-SKL-003".into())
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("SKILL.md")).expect("read"),
        "# hand-tuned\n"
    );

    // --force is the only way over it, and it reports the override separately.
    let mut forced = vec!["--output", "json"];
    forced.extend_from_slice(&install);
    forced.push("--force");
    let replaced = classveil(&home, &forced);
    assert_eq!(replaced.status, 0, "{}", replaced.stdout);
    assert_eq!(
        first_target(&replaced)["status"],
        Value::String("updated".into())
    );
    assert_eq!(first_target(&replaced)["replaced"], Value::from(1));

    let listed = classveil(&home, &["--output", "json", "skill", "list"]);
    assert_eq!(listed.status, 0, "{}", listed.stdout);
    // Every mapped agent is reported whether or not it is installed here (§16.3).
    assert_eq!(listed.data()["agents"].as_array().map(Vec::len), Some(4));
    assert_eq!(
        listed.data()["skill"],
        Value::String("classveil-java-analysis".into())
    );

    let removed = classveil(
        &home,
        &[
            "--output",
            "json",
            "skill",
            "uninstall",
            "--dir",
            &root_text,
        ],
    );
    assert_eq!(removed.status, 0, "{}\n{}", removed.stdout, removed.stderr);
    assert_eq!(
        first_target(&removed)["status"],
        Value::String("removed".into())
    );
    assert!(
        !dest.exists(),
        "uninstall left a tree behind:\n{}",
        list_tree(&dest)
    );

    // An agent this build does not map is a parser error, never a guess (§16.3).
    let unknown = classveil(&home, &["skill", "install", "--agent", "cursor"]);
    assert_eq!(unknown.status, 2, "{}", unknown.stdout);
    // And no skill command resolved a data root on the way past any of this.
    assert!(
        !home.exists(),
        "a skill command created the data root:\n{}",
        list_tree(&home)
    );
}

/// Renders a directory tree as a sorted, indented listing for assertion text.
fn list_tree(root: &Path) -> String {
    if !root.exists() {
        return "<absent>".to_string();
    }
    let mut lines = Vec::new();
    walk(root, 0, &mut lines);
    if lines.is_empty() {
        "<empty>".to_string()
    } else {
        lines.join("\n")
    }
}

fn walk(dir: &Path, depth: usize, lines: &mut Vec<String>) {
    let mut entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries.filter_map(Result::ok).collect::<Vec<_>>(),
        Err(_) => return,
    };
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        lines.push(format!("{}{name}", "  ".repeat(depth)));
        if entry.path().is_dir() {
            walk(&entry.path(), depth + 1, lines);
        }
    }
}
