//! Cross-entry consistency + crash-recovery integration tests
//! (JRX-M5-WF-112 §15 cross-entry, §16 fault injection / recovery).
//!
//! WF-101…111 already prove each layer in isolation (bootstrap BOOT-*, services
//! APP-SVC-*, pipeline PIPE-*, task TASK-*, result RES-*, artifact ART-*,
//! diagnostics DIA-*, CLI CLI-*, desktop DT-*, skill SK-*). This file is the
//! one place that proves the *whole* Application Ready stack hangs together as
//! a single product:
//!
//! * §15.2 — the same business case driven through the in-process Application
//!   Services harness (the exact path the Desktop uses) and through the shipped
//!   CLI binary (the exact path the Agent Skill uses) yields *identical*
//!   persisted business semantics: same task status, same class aggregation,
//!   and the same Source Artifact (verified by content hash).
//! * §15.3 — no entry re-implements business logic: the frozen dependency
//!   matrix keeps CLI/Desktop off the engine, the SQLite driver and the
//!   platform layer, and the Skill only drives the CLI, never the database.
//! * §16.2/§16.3 — an accepted task is never silently lost across a restart:
//!   a task left `Running` by an unclean shutdown is reconciled to a definite,
//!   inspectable terminal state and is never fabricated as `Completed`.
//! * M6-WF-07 / JRX-PLAN-001 §10.4 — the three product forms agree on the
//!   *stream* as well as the final state: the JSONL events the CLI publishes are
//!   the Services record of the same run (CE-005), and every `Executable:` /
//!   `Arguments:` block in the seven Skill workflow documents runs against the
//!   real binary and reproduces that same business outcome (CE-006).
//!
//! Nothing is mocked for the product path: real SQLite, real artifact storage,
//! real task/pipeline runtimes and the real Core Engine.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use classveil_application::artifact::{ArtifactQuery, ArtifactStatus, ArtifactType};
use classveil_application::bootstrap::{BootstrapOptions, ShutdownPolicy};
use classveil_application::common::{
    InputId, PartialGenerationPolicy, ProjectId, TaskId, TaskStatus, Timestamp,
};
use classveil_application::diagnostics::{DiagnosticFilter, DiagnosticQuery};
use classveil_application::dto::{
    CreateProjectRequest, DecompileOptions, DecompileRequest, InputOptions, InputSource,
    RegisterInputRequest,
};
use classveil_application::repo::{TaskEventRepository, TaskRecord, TaskRepository};
use classveil_application::task::{TaskType, event_type_for_status};
use classveil_infrastructure::ApplicationBootstrap;
use classveil_infrastructure::task::{SqliteTaskEventRepository, SqliteTaskRepository};
use serde_json::Value;

/// The compiled CLI binary — the shared entry the Skill and end users drive.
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
/// unrecovered (§11.1, AC-021), so the outcome is a property of the input and not
/// of the engine's current fidelity. A class chosen for its fidelity gaps turns
/// `Complete` the day one is fixed, which is what `java8/Switches.class` did.
fn nodebug_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8-nodebug")
        .join(format!("{name}.class"))
}

/// The `ResultStatus` one terminal `TaskStatus` projects onto (§3.5, the mapping
/// `ResultStatus::from_task_status` implements in the Application Layer).
///
/// The two vocabularies share every word but the success case, where the task
/// lifecycle says `Completed` and the result roll-up says `Complete`.
fn result_status_of_task(status: &str) -> &str {
    match status {
        "Completed" => "Complete",
        "CompletedWithWarnings" => "CompleteWithWarnings",
        other => other,
    }
}

/// The normalized business outcome both entries must agree on (§15.2). The
/// identifiers are deliberately excluded: they are process-scoped and differ
/// across homes, but the *semantics* they point at must be identical.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    task_status: String,
    class_count: u64,
    successful_class_count: u64,
    partial_class_count: u64,
    failed_class_count: u64,
    /// SHA-256 of the published Java source, hex, or `None` if unpublished.
    source_sha256: Option<String>,
}

// --- Shared Application Services harness -----------------------------------

/// Runs the whole "decompile one class" business case through the in-process
/// Application Services stack (the identical path the Desktop drives). Returns
/// the normalized outcome. Polls the shared Task Service exactly as the CLI's
/// own decompile handler does, so both entries exercise the same runtime.
fn harness_decompile(home: &Path, class: &Path) -> Outcome {
    let context = ApplicationBootstrap::build(BootstrapOptions::for_test(home.to_path_buf()))
        .expect("bootstrap must reach Ready");
    let services = &context.services;

    let project = services
        .project
        .create_project(CreateProjectRequest {
            name: "consistency".into(),
            description: None,
            workspace_path: None,
        })
        .expect("create project");

    let input = services
        .input
        .register_input(RegisterInputRequest {
            project_id: project.id.clone(),
            source: InputSource::ClassFile(class.to_path_buf()),
            options: InputOptions::default(),
        })
        .expect("register input");
    services
        .input
        .validate_input(&input.id)
        .expect("validate input");

    let submission = services
        .decompile
        .submit_decompile(DecompileRequest {
            project_id: project.id.clone(),
            input_id: input.id.clone(),
            options: DecompileOptions {
                target_java_version: None,
                generate_source: true,
                generate_source_map: true,
                generate_quality_report: true,
                partial_generation_policy: PartialGenerationPolicy::AllowPartial,
            },
        })
        .expect("submit decompile");
    let task_id = submission.task_id.clone();

    let final_task = poll_terminal(services, &task_id);

    let result = services
        .result
        .get_result_for_task(&task_id)
        .expect("result query")
        .expect("a result must be persisted for a terminal task");

    let source_sha256 = published_source_hash(services, &task_id);

    let outcome = Outcome {
        task_status: format!("{:?}", final_task.status),
        class_count: result.class_count,
        successful_class_count: result.successful_class_count,
        partial_class_count: result.partial_class_count,
        failed_class_count: result.failed_class_count,
        source_sha256,
    };

    context
        .shutdown(ShutdownPolicy::Graceful)
        .expect("graceful shutdown");
    outcome
}

/// Polls the shared Task Service until the task reaches a terminal state.
fn poll_terminal(
    services: &Arc<classveil_application::assembly::ApplicationServices>,
    task_id: &TaskId,
) -> classveil_application::dto::TaskDto {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let task = services.task.get_task(task_id).expect("get task");
        if task.status.is_terminal() {
            return task;
        }
        assert!(
            Instant::now() < deadline,
            "harness task never reached terminal"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Reads back the published Java source artifact's content hash through the
/// shared Artifact Application Service (the same one every entry uses).
fn published_source_hash(
    services: &Arc<classveil_application::assembly::ApplicationServices>,
    task_id: &TaskId,
) -> Option<String> {
    let page = services
        .artifact_application
        .list(task_id, ArtifactQuery::default())
        .expect("list artifacts");
    page.items
        .iter()
        .find(|a| {
            a.artifact_type == ArtifactType::SourceCode && a.status == ArtifactStatus::Available
        })
        .and_then(|a| a.content_hash.as_ref().map(|h| h.value.clone()))
}

// --- Shared CLI process driver ---------------------------------------------

/// A captured CLI run: exit code plus the two output streams.
struct Run {
    status: i32,
    stdout: String,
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

/// Runs `classveil --home <root> <args…>`.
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

/// Runs the same business case through the shipped CLI binary and returns the
/// normalized outcome, reading the artifact hash back through `artifact list`.
fn cli_decompile(home: &Path, class: &Path) -> Outcome {
    let prj = {
        let r = classveil(
            home,
            &[
                "--output",
                "json",
                "project",
                "create",
                "--name",
                "consistency",
            ],
        );
        assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
        r.data()["id"].as_str().expect("project id").to_string()
    };

    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            class.to_str().expect("utf8 path"),
            "--project",
            &prj,
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "decompile exit {}: {}",
        r.status,
        r.stderr
    );
    let data = r.data();
    let task_status = data["task"]["status"]
        .as_str()
        .expect("task status")
        .to_string();
    let result = &data["result"];
    let task_id = data["task"]["id"].as_str().expect("task id").to_string();

    // Read the published source hash back through the Artifact listing command,
    // so the comparison uses the CLI's own authoritative artifact view.
    let listing = classveil(
        home,
        &["--output", "json", "artifact", "list", "--task", &task_id],
    );
    assert_eq!(listing.status, 0, "{}", listing.stdout);
    let source_sha256 = listing.data()["items"]
        .as_array()
        .expect("artifact items array")
        .iter()
        .find(|a| a["artifact_type"] == Value::String("SourceCode".into()))
        .and_then(|a| a["content_hash"]["value"].as_str())
        .map(str::to_string);

    Outcome {
        task_status,
        class_count: result["class_count"].as_u64().expect("class_count"),
        successful_class_count: result["successful_class_count"].as_u64().unwrap_or(0),
        partial_class_count: result["partial_class_count"].as_u64().unwrap_or(0),
        failed_class_count: result["failed_class_count"].as_u64().unwrap_or(0),
        source_sha256,
    }
}

// --- §15.2 Cross-entry semantic equivalence --------------------------------

/// CE-001: the Application Services harness (Desktop's path) and the shipped
/// CLI binary (the Skill's path) produce byte-identical business semantics for
/// the same input, because they share one Application Layer. This is the
/// central "no three implementations" proof.
#[test]
fn ce001_services_harness_and_cli_agree_on_the_same_case() {
    let class = nodebug_class("Minimal");
    assert!(
        class.exists(),
        "corpus java8-nodebug Minimal.class must exist"
    );

    let harness_home = tempfile::tempdir().expect("harness temp");
    let cli_home = tempfile::tempdir().expect("cli temp");

    let harness = harness_decompile(harness_home.path(), &class);
    let cli = cli_decompile(cli_home.path(), &class);

    // Both must reach a definite terminal state and report the honest Partial
    // outcome for an input that cannot be fully recovered (no LocalVariableTable,
    // §11.1 / AC-021) — never an inflated Complete (§9.1, DT-010, SK-011 all
    // assert the same invariant per entry).
    assert_eq!(harness.task_status, "Partial", "harness task status");
    assert_eq!(cli.task_status, "Partial", "cli task status");

    // The persisted aggregation is identical across entries.
    assert_eq!(harness.class_count, 1);
    assert_eq!(cli.class_count, 1);
    assert_eq!(
        harness, cli,
        "cross-entry outcomes must be identical (§15.2)"
    );

    // The published Java source is the *same* artifact in both: engine output is
    // deterministic, so the content hash must match across the two entries.
    let harness_hash = harness
        .source_sha256
        .expect("harness published a source artifact");
    let cli_hash = cli.source_sha256.expect("cli published a source artifact");
    assert_eq!(
        harness_hash, cli_hash,
        "the Source Artifact reference must resolve to the same content across entries (§15.2)"
    );
    assert_eq!(harness_hash.len(), 64, "sha256 hex digest");
}

// --- §16.2 / §16.3 Crash recovery over the real bootstrap -------------------

fn running_task(id: &str) -> TaskRecord {
    TaskRecord {
        id: TaskId::from(id),
        project_id: ProjectId::from("prj-crash"),
        input_id: InputId::from("in-crash"),
        status: TaskStatus::Running,
        progress: Default::default(),
        options: Default::default(),
        task_type: TaskType::DecompileClass,
        pipeline_version: "1.0.0".into(),
        failure: None,
        version: 0,
        created_at: Timestamp::from_unix_millis(1_000),
        started_at: Some(Timestamp::from_unix_millis(2_000)),
        completed_at: None,
    }
}

/// CE-002: an accepted task left `Running` by an unclean shutdown is never
/// silently lost and never fabricated as `Completed`. A fresh bootstrap over
/// the same data directory reconciles it to a definite, retryable terminal
/// state, proving the §16.2 crash window "Pipeline 执行中 / Task 进入终态前"
/// is handled end-to-end through the real composition root (not just the repo).
#[test]
fn ce002_restart_reconciles_a_running_task_and_never_marks_it_completed() {
    let home = tempfile::tempdir().expect("home");

    // Session 1: start the real stack, then persist a task mid-flight (Running)
    // as if the worker were killed while executing the pipeline.
    {
        let context =
            ApplicationBootstrap::build(BootstrapOptions::for_test(home.path().to_path_buf()))
                .expect("bootstrap ready");
        let repo = SqliteTaskRepository::new(Arc::clone(&context.database));
        repo.create(running_task("task-crash"))
            .expect("persist running task");
        context
            .shutdown(ShutdownPolicy::Graceful)
            .expect("shutdown session 1");
    }

    // Session 2: restart over the same directory. The composition root runs the
    // startup recovery scan before scheduling anything (§15.2).
    let context =
        ApplicationBootstrap::build(BootstrapOptions::for_test(home.path().to_path_buf()))
            .expect("bootstrap ready after restart");
    let repo = SqliteTaskRepository::new(Arc::clone(&context.database));
    let recovered = repo
        .find(&TaskId::from("task-crash"))
        .expect("find")
        .expect("the accepted task must survive the restart (never silently lost)");

    assert!(
        recovered.status.is_terminal(),
        "recovered task must land in a definite terminal state, got {:?}",
        recovered.status
    );
    assert_ne!(
        recovered.status,
        TaskStatus::Completed,
        "a task of unknown completion must never be reported as Completed (§16.3)"
    );
    assert_ne!(
        recovered.status,
        TaskStatus::CompletedWithWarnings,
        "an interrupted run is never a clean success"
    );
    // It is reconciled to a retryable failure carrying the interruption code.
    assert_eq!(recovered.status, TaskStatus::Failed);
    let failure = recovered.failure.expect("interruption must be recorded");
    assert_eq!(failure.code, "CV-INF-TASK-003");

    context
        .shutdown(ShutdownPolicy::Graceful)
        .expect("shutdown session 2");
}

// --- §15.3 No duplicate implementation (dependency + skill guards) ----------

/// Reads a file relative to the CLI crate root (apps/classveil-cli).
fn repo_file(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {rel}: {e}"))
}

/// CE-003 (§15.3): the entry binaries only reach the product through
/// Application + the public composition root — never the engine, the SQLite
/// driver, or the platform layer directly. This is what structurally forbids
/// three separate business implementations.
#[test]
fn ce003_cli_and_desktop_do_not_reach_into_lower_layers() {
    // `../../apps/...` from the CLI crate resolves the Desktop manifest too.
    let manifests = [
        ("classveil-cli", repo_file("Cargo.toml")),
        (
            "classveil-desktop",
            repo_file("../../apps/classveil-desktop/Cargo.toml"),
        ),
    ];
    // Dependencies a product entry is forbidden to name directly: they would
    // each enable an independent SQLite/engine/platform implementation.
    const FORBIDDEN: &[&str] = &[
        "classveil-engine",
        "classveil-domain",
        "classveil-platform",
        "rusqlite",
        "libsqlite3-sys",
        "sqlite",
    ];
    for (name, manifest) in manifests {
        let section = manifest
            .split("[dev-dependencies]")
            .next()
            .unwrap_or("")
            .to_lowercase();
        for forbidden in FORBIDDEN {
            assert!(
                !section.contains(&format!("{forbidden} "))
                    && !section.contains(&format!("{forbidden}="))
                    && !section.contains(&format!("\"{forbidden}\"")),
                "{name} must not depend on `{forbidden}` directly (§15.3)"
            );
        }
        // Every entry must go through the shared composition root.
        assert!(
            section.contains("classveil-application")
                && section.contains("classveil-infrastructure"),
            "{name} must assemble the product via Application + Infrastructure (§15.3)"
        );
    }
}

/// CE-004 (§15.3 / §18.4): the Agent Skill never bypasses the CLI. It drives
/// only the `classveil` command and never touches the database or storage
/// internals; its safety notes declare the decompiled source untrusted.
#[test]
fn ce004_skill_only_drives_the_cli_and_never_the_database() {
    let skill_root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/classveil-java-analysis");
    let mut files = Vec::new();
    collect_md(&skill_root, &mut files);
    assert!(!files.is_empty(), "skill markdown files must exist");

    let skill_md = std::fs::read_to_string(skill_root.join("SKILL.md")).expect("SKILL.md");
    assert!(
        skill_md.contains("cli_command: classveil"),
        "the skill must declare the CLI as its only command surface"
    );

    for path in &files {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let lower = text.to_lowercase();
        // The Skill must not fabricate direct data access — it goes through CLI.
        for forbidden in ["rusqlite", "select * from", "classveil.db", "sqlite3 "] {
            assert!(
                !lower.contains(forbidden),
                "skill file {} references `{forbidden}` — it must only drive the CLI (§15.3, §18.4)",
                path.display()
            );
        }
    }

    // Safety boundary: generated source is treated as untrusted, never executed.
    let safety = std::fs::read_to_string(skill_root.join("references/safety-and-limitations.md"))
        .expect("safety reference");
    let safety = safety.to_lowercase();
    assert!(
        safety.contains("untrusted")
            && (safety.contains("never execute") || safety.contains("do not execute")),
        "the skill must warn that generated source is untrusted and must not be executed (§18.4)"
    );
}

/// Recursively collects `.md` files under `dir`.
fn collect_md(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_md(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
                out.push(path);
            }
        }
    }
}

// --- M6-WF-07 §15.2: the published JSONL stream vs the Services record ------

/// A JSONL event line, exactly as the CLI wrote it to stdout (§7.4).
fn jsonl_events(run: &Run) -> Vec<Value> {
    run.stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("JSONL line must be one JSON object: {e}\n{line}"))
        })
        .collect()
}

/// The authoritative Services view of one finished task, read back out of the
/// very data directory the CLI wrote: the append-only lifecycle history, the
/// stored task state and the persisted findings.
struct ServicesRecord {
    /// Lifecycle event kinds in sequence order.
    lifecycle: Vec<String>,
    /// The stored task's terminal status.
    status: String,
    /// Stored progress counts, as the runtime left them.
    completed: Option<u64>,
    total: Option<u64>,
    /// Persisted findings as `(code, severity)`.
    findings: Vec<(String, String)>,
}

/// Reopens `home` in-process (the Desktop/Services path) and reads what the
/// runtime actually recorded for `task_id`.
fn services_record(home: &Path, task_id: &str) -> ServicesRecord {
    let context = ApplicationBootstrap::build(BootstrapOptions::for_test(home.to_path_buf()))
        .expect("the CLI data directory must reopen through the same composition root");
    let services = &context.services;
    let id = TaskId::from(task_id);

    let history = SqliteTaskEventRepository::new(Arc::clone(&context.database))
        .list(&id)
        .expect("task history");
    // The sequence must be dense and monotonic, or "append-only history" is a
    // claim the storage does not keep (§17.4).
    let expected: Vec<u64> = (1..=history.len() as u64).collect();
    let actual: Vec<u64> = history.iter().map(|e| e.sequence).collect();
    assert_eq!(
        actual, expected,
        "task history sequences are dense and ordered"
    );

    let task = services.task.get_task(&id).expect("stored task");
    let page = services
        .diagnostics_application
        .query(DiagnosticQuery {
            filter: DiagnosticFilter {
                task_id: Some(id.clone()),
                ..Default::default()
            },
            ..Default::default()
        })
        .expect("diagnostics query");
    let mut findings: Vec<(String, String)> = page
        .items
        .iter()
        .map(|d| (d.code.as_str().to_string(), format!("{:?}", d.severity)))
        .collect();
    findings.sort();

    let record = ServicesRecord {
        lifecycle: history
            .iter()
            .map(|e| format!("{:?}", e.event_type))
            .collect(),
        status: format!("{:?}", task.status),
        completed: task.progress.completed_units,
        total: task.progress.total_units,
        findings,
    };
    context
        .shutdown(ShutdownPolicy::Graceful)
        .expect("graceful shutdown");
    record
}

/// CE-005 (M6-WF-07, JRX-TECH-014 §7.4): the JSONL event sequence the CLI
/// publishes is a faithful projection of the Services-side record of the *same*
/// run — no invented events, nothing real omitted. CE-001 compares the final
/// business state; this compares the *stream*, which is what an Agent consuming
/// `--output jsonl` actually sees.
#[test]
fn ce005_cli_jsonl_stream_matches_the_services_record_of_the_same_run() {
    let class = nodebug_class("Minimal");
    assert!(
        class.exists(),
        "corpus java8-nodebug Minimal.class must exist"
    );
    let home = tempfile::tempdir().expect("jsonl home");
    let path = class.to_str().expect("utf8 path");

    let project = {
        let r = classveil(
            home.path(),
            &["--output", "json", "project", "create", "--name", "stream"],
        );
        assert_eq!(r.status, 0, "{}\n{}", r.stdout, r.stderr);
        r.data()["id"].as_str().expect("project id").to_string()
    };
    let run = classveil(
        home.path(),
        &[
            "--output",
            "jsonl",
            "decompile",
            "class",
            path,
            "--project",
            &project,
            "--timeout",
            "300",
        ],
    );
    assert!(
        run.status == 0 || run.status == 9,
        "decompile exited {}: {}",
        run.status,
        run.stdout
    );
    let events = jsonl_events(&run);
    assert!(
        !events.is_empty(),
        "a long task streams events, not an envelope"
    );

    // --- the frozen per-type key sets (§7.4, jsonl-event.schema.json) --------
    // The schema declares `additionalProperties: false` over one flat property
    // set and pins the required keys per discriminator in `oneOf`; `progress`
    // carries the optional `stage`/`completed`/`total` triple, which is omitted
    // rather than estimated when the runtime does not know it.
    const KEYS: &[(&str, &[&str])] = &[
        ("task_started", &["task_id", "input"]),
        ("progress", &["task_id", "stage", "completed", "total"]),
        ("diagnostic", &["code", "severity", "message"]),
        ("task_completed", &["task_id", "status", "success"]),
    ];
    const REQUIRED: &[(&str, &[&str])] = &[
        ("task_started", &["task_id", "input"]),
        ("progress", &["task_id"]),
        ("diagnostic", &["code", "severity", "message"]),
        ("task_completed", &["task_id", "status", "success"]),
    ];
    for event in &events {
        let kind = event["type"].as_str().unwrap_or_default();
        let allowed = KEYS
            .iter()
            .find(|(name, _)| *name == kind)
            .unwrap_or_else(|| panic!("event type `{kind}` is outside the closed set"))
            .1;
        let object = event.as_object().expect("event object");
        assert!(
            object.contains_key("type"),
            "every event carries its discriminator"
        );
        for key in object.keys() {
            assert!(
                key == "type" || allowed.contains(&key.as_str()),
                "event `{kind}` carries undeclared field `{key}`"
            );
        }
        for key in REQUIRED
            .iter()
            .find(|(name, _)| *name == kind)
            .map(|(_, keys)| *keys)
            .unwrap_or(&[])
        {
            assert!(
                object.contains_key(*key),
                "event `{kind}` is missing its required field `{key}`"
            );
        }
    }

    // --- ordering and identity ----------------------------------------------
    let started = events
        .iter()
        .filter(|e| e["type"] == "task_started")
        .collect::<Vec<_>>();
    assert_eq!(started.len(), 1, "exactly one task_started, first");
    assert_eq!(events[0]["type"], Value::String("task_started".into()));
    assert_eq!(
        events[0]["input"].as_str(),
        Some(path),
        "the stream names the input it was given"
    );
    let last = events.last().expect("stream is not empty");
    assert_eq!(
        last["type"],
        Value::String("task_completed".into()),
        "the stream ends with its terminal event"
    );
    let task_id = started[0]["task_id"].as_str().expect("task id").to_string();
    for event in events
        .iter()
        .filter(|e| e["type"] != Value::String("diagnostic".into()))
    {
        assert_eq!(
            event["task_id"].as_str(),
            Some(task_id.as_str()),
            "every task-scoped event names the same task"
        );
    }
    // Progress is real and never walks backwards (§7.6: no estimated counts).
    let mut last_completed: Option<u64> = None;
    for event in events.iter().filter(|e| e["type"] == "progress") {
        if let Some(completed) = event["completed"].as_u64() {
            if let Some(previous) = last_completed {
                assert!(
                    completed >= previous,
                    "progress went backwards: {previous} → {completed}"
                );
            }
            last_completed = Some(completed);
            if let Some(total) = event["total"].as_u64() {
                assert!(completed <= total, "completed exceeds the unit total");
            }
        }
    }

    // --- the same run, as the Services layer recorded it --------------------
    let record = services_record(home.path(), &task_id);
    assert_eq!(
        last["status"].as_str(),
        Some(record.status.as_str()),
        "the terminal event reports the stored task status"
    );
    assert_eq!(
        record.status, "Partial",
        "an input with no LocalVariableTable is a known partial case"
    );
    assert_eq!(
        last["success"],
        Value::Bool(true),
        "`success` mirrors the status, and a published partial result is usable"
    );
    // The lifecycle history agrees with the stream: a run started exactly once
    // and landed in exactly one terminal event, and no lifecycle transition the
    // stream published was never recorded.
    assert_eq!(
        record
            .lifecycle
            .iter()
            .filter(|e| *e == "TaskStarted")
            .count(),
        1,
        "one start is recorded for one streamed task_started"
    );
    let expected_terminal = format!("{:?}", event_type_for_status(TaskStatus::Partial));
    assert_eq!(
        record.lifecycle.last().map(String::as_str),
        Some(expected_terminal.as_str()),
        "the history's last event is the terminal one matching the status (§17.4)"
    );
    assert!(
        record.lifecycle.first().map(String::as_str) == Some("TaskCreated"),
        "history begins with the task's creation, got {:?}",
        record.lifecycle
    );
    assert!(
        record
            .lifecycle
            .iter()
            .any(|e| e == &expected_terminal && e != "TaskCreated"),
        "the terminal transition is in the history exactly once at the end"
    );
    assert_eq!(
        record
            .lifecycle
            .iter()
            .filter(|e| **e == expected_terminal)
            .count(),
        1,
        "a task has one terminal lifecycle event"
    );

    // The last progress the CLI published equals what the runtime stored.
    let streamed_progress: Vec<&Value> =
        events.iter().filter(|e| e["type"] == "progress").collect();
    if let Some(final_progress) = streamed_progress.last() {
        assert_eq!(
            final_progress["completed"].as_u64(),
            record.completed,
            "the stream's last progress is the stored progress"
        );
        assert_eq!(
            final_progress["total"].as_u64(),
            record.total,
            "the stream's unit total is the stored one"
        );
    } else {
        assert!(
            record.completed.is_none() && record.total.is_none(),
            "a stream that published no progress must not hide real counts"
        );
    }

    // The diagnostics the run produced are all three: persisted, counted and
    // streamed. Before M6-WF-07 the pipeline kept only counts, so this set was
    // empty for every real run and the `diagnostic` event could never fire.
    assert!(
        !record.findings.is_empty(),
        "a run's engine findings must reach the diagnostics store (§15.2)"
    );
    let mut streamed_findings: Vec<(String, String)> = events
        .iter()
        .filter(|e| e["type"] == "diagnostic")
        .map(|e| {
            (
                e["code"].as_str().unwrap_or_default().to_string(),
                e["severity"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    streamed_findings.sort();
    assert_eq!(
        streamed_findings, record.findings,
        "the streamed findings are exactly the persisted ones — no extras, none omitted"
    );

    // And the same business state CE-001 compares still holds for this run.
    let listing = classveil(
        home.path(),
        &["--output", "json", "artifact", "list", "--task", &task_id],
    );
    assert_eq!(listing.status, 0, "{}", listing.stdout);
    assert!(
        listing.data()["items"]
            .as_array()
            .expect("artifact items")
            .iter()
            .any(|a| a["artifact_type"] == Value::String("SourceCode".into())),
        "the streamed run published its source artifact"
    );
}

// --- M6-WF-07 §10.4(3)+(5): the documented Skill path really runs -----------

/// One `Executable:` / `Arguments:` block of a workflow document, with
/// continuation lines already merged into a single argv.
#[derive(Debug)]
struct DocCommand {
    /// Workflow file the block came from, for failure messages.
    file: String,
    /// The `Executable:` in force for the block.
    executable: String,
    /// Raw argument tokens, placeholders still unresolved.
    args: Vec<String>,
}

/// The seven workflows whose `Executable:` blocks an Agent is told to run.
const WORKFLOWS: &[&str] = &[
    "analyze-results",
    "decompile-archive",
    "decompile-class",
    "environment-check",
    "export-artifacts",
    "inspect-diagnostics",
    "inspect-input",
];

/// Splits one documented argument line into argv tokens, stopping at a trailing
/// `#` comment.
fn doc_tokens(line: &str) -> Vec<String> {
    line.split_whitespace()
        .take_while(|token| !token.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Collects every structured command block from the seven workflow documents.
///
/// A block counts as *structured* when its fenced body carries at least one
/// `Arguments:` line: those are the blocks the Skill instructs an Agent to
/// execute verbatim, as opposed to illustrative one-liners inside prose
/// fences. Inside a structured block `Executable:` sets the program for the
/// `Arguments:` lists that follow, a `#`-only line marks an alternation, and
/// any other line continues the previous `Arguments:` list — the aligned
/// multi-line shape `decompile-class.md` uses.
fn documented_commands() -> Vec<DocCommand> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills/classveil-java-analysis/workflows");
    let mut files = Vec::new();
    collect_md(&dir, &mut files);
    files.sort();

    let mut out: Vec<DocCommand> = Vec::new();
    let mut program = String::new();
    for file in &files {
        let text = std::fs::read_to_string(file).expect("workflow document");
        let name = file
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("utf8 file name")
            .to_string();
        let mut in_fence = false;
        let mut body: Vec<String> = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("```") {
                if in_fence {
                    take_block(&mut out, &name, &body, &mut program);
                }
                in_fence = !in_fence;
                body.clear();
            } else if in_fence {
                body.push(trimmed.to_string());
            }
        }
        assert!(!in_fence, "{name}: unterminated code fence");
    }
    out
}

/// Appends the commands of one fenced block, when the block is a command
/// contract rather than prose.
fn take_block(out: &mut Vec<DocCommand>, file: &str, body: &[String], program: &mut String) {
    if !body.iter().any(|line| line.starts_with("Arguments:")) {
        return;
    }
    let mut commands: Vec<DocCommand> = Vec::new();
    for line in body {
        if let Some(rest) = line.strip_prefix("Executable:") {
            *program = rest.trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("Arguments:") {
            commands.push(DocCommand {
                file: file.to_string(),
                executable: program.clone(),
                args: doc_tokens(rest),
            });
            continue;
        }
        if line.starts_with('#') {
            continue; // documented "do this *or* that" separator
        }
        match commands.last_mut() {
            Some(command) => command.args.extend(doc_tokens(line)),
            None => {
                panic!("{file}: line `{line}` continues a block with no `Arguments:` yet")
            }
        }
    }
    out.extend(commands);
}

/// `<class|jar|directory>` → the listed alternatives; anything else → `None`.
fn split_alternatives(token: &str) -> Option<Vec<String>> {
    if !token.starts_with('<') || !token.ends_with('>') {
        return None;
    }
    let inner = &token[1..token.len() - 1];
    inner
        .contains('|')
        .then(|| inner.split('|').map(str::to_string).collect())
}

/// Concrete values for every placeholder the workflow documents use, filled in
/// as the documented sequence produces them. An unregistered placeholder fails
/// the test, so the documents and the CLI cannot drift apart quietly.
#[derive(Debug, Clone)]
struct DocContext {
    home: PathBuf,
    class: PathBuf,
    jar: PathBuf,
    dir: PathBuf,
    project: String,
    task: String,
    artifact: String,
    diagnostic: String,
}

impl DocContext {
    /// The path a bare `<PATH>` stands for, decided by the subcommand token that
    /// precedes it (`decompile class|jar|directory`).
    fn path_for(&self, built: &[String]) -> &Path {
        built
            .iter()
            .rev()
            .find_map(|token| match token.as_str() {
                "jar" => Some(self.jar.as_path()),
                "directory" => Some(self.dir.as_path()),
                "class" => Some(self.class.as_path()),
                _ => None,
            })
            .unwrap_or(self.class.as_path())
    }

    /// Maps a documented placeholder onto its concrete value for this run.
    fn resolve(&self, token: &str, built: &[String], seq: usize) -> String {
        match token {
            "<NAME>" => "skill-doc".to_string(),
            "<PROJECT_ID>" | "<ID>" => self.project.clone(),
            "<TASK_ID>" => self.task.clone(),
            "<ARTIFACT_ID>" => self.artifact.clone(),
            "<DIAGNOSTIC_ID>" => self.diagnostic.clone(),
            "<PATH.jar>" => self.jar.to_string_lossy().into_owned(),
            "<PATH-dir>" => self.dir.to_string_lossy().into_owned(),
            "<PATH>" => self.path_for(built).to_string_lossy().into_owned(),
            "<DEST_PATH>" => self
                .home
                .join(format!("export-{seq}.out"))
                .to_string_lossy()
                .into_owned(),
            "<DEST_DIR>" | "<DIR>" => self
                .home
                .join(format!("drop-{seq}"))
                .to_string_lossy()
                .into_owned(),
            "<SECONDS>" => "120".to_string(),
            other if other.starts_with('<') && other.ends_with('>') => {
                panic!("documented placeholder `{other}` is not registered in CE-006")
            }
            literal => literal.to_string(),
        }
    }

    /// Expands one documented block into runnable argv lists; `<a|b|c>`
    /// alternatives fan out into one command each.
    fn expand(&self, cmd: &DocCommand, seq: usize) -> Vec<Vec<String>> {
        let alternatives = cmd.args.iter().find_map(|token| split_alternatives(token));
        let choices = alternatives.unwrap_or_else(|| vec![String::new()]);
        choices
            .into_iter()
            .map(|choice| {
                let mut argv: Vec<String> = Vec::with_capacity(cmd.args.len());
                for token in &cmd.args {
                    if split_alternatives(token).is_some() {
                        argv.push(choice.clone());
                    } else {
                        argv.push(self.resolve(token, &argv, seq));
                    }
                }
                argv
            })
            .collect()
    }

    /// Expands one documented block, pinned to one alternative of an `<a|b|c>`
    /// placeholder. Used where each run needs its own destination directory.
    fn expand_variant(&self, cmd: &DocCommand, seq: usize, variant: usize) -> Vec<String> {
        let options = cmd
            .args
            .iter()
            .find_map(|token| split_alternatives(token))
            .unwrap_or_default();
        let choice = options.get(variant).cloned().unwrap_or_default();
        let mut argv = Vec::with_capacity(cmd.args.len());
        for token in &cmd.args {
            if split_alternatives(token).is_some() {
                argv.push(choice.clone());
            } else {
                argv.push(self.resolve(token, &argv, seq));
            }
        }
        argv
    }

    /// Runs one documented block verbatim (after placeholder substitution) and
    /// returns its envelope. Parsing failures (exit 2) fail the call site.
    fn run_documented(&self, commands: &[DocCommand], head: &[&str], seq: usize) -> Run {
        let cmd = find_block(commands, head);
        let expanded = self.expand(cmd, seq);
        assert_eq!(
            expanded.len(),
            1,
            "{}: expected exactly one command",
            cmd.file
        );
        let run = classveil_args(&self.home, &expanded[0]);
        assert_ne!(
            run.status,
            2,
            "the documented argv {} was rejected by the CLI: {}",
            expanded[0].join(" "),
            run.stderr
        );
        run
    }
}

/// Finds the documented block whose arguments start with `head`.
fn find_block<'a>(commands: &'a [DocCommand], head: &[&str]) -> &'a DocCommand {
    let want: Vec<String> = head.iter().map(|s| (*s).to_string()).collect();
    commands
        .iter()
        .find(|cmd| cmd.args.starts_with(&want))
        .unwrap_or_else(|| panic!("no documented block starts with {head:?}"))
}

/// Runs `classveil --home <root> <argv…>` from an owned argv vector.
fn classveil_args(home: &Path, args: &[String]) -> Run {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    classveil(home, &refs)
}

/// Builds the documented archive fixtures: one jar and one directory holding the
/// same two corpus classes, which `decompile-archive.md` treats as equivalent
/// input shapes.
fn archive_fixtures(home: &Path) -> (PathBuf, PathBuf) {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    let jar = home.join("two.jar");
    let file = std::fs::File::create(&jar).expect("create jar");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let dir = home.join("classes");
    std::fs::create_dir_all(&dir).expect("create class dir");
    for name in ["Constants", "Minimal"] {
        let bytes = std::fs::read(corpus_class(name)).expect("read corpus class");
        writer
            .start_file(format!("{name}.class"), options)
            .expect("start entry");
        writer.write_all(&bytes).expect("write entry");
        std::fs::write(dir.join(format!("{name}.class")), &bytes).expect("write class");
    }
    writer.finish().expect("finish zip");
    (jar, dir)
}

/// Reads the normalized business outcome through the exact envelope fields the
/// workflow documents name: `data.task.id`, `data.task.status`, `data.result.*`,
/// and the source hash via the documented `artifact list` command.
fn doc_outcome(home: &Path, run: &Run) -> (Outcome, String) {
    let data = run.data();
    let task_id = data["task"]["id"]
        .as_str()
        .expect("decompile-class.md §4 names data.task.id as the join key")
        .to_string();
    let result = &data["result"];
    let listing = classveil(
        home,
        &["--output", "json", "artifact", "list", "--task", &task_id],
    );
    assert_eq!(listing.status, 0, "{}", listing.stdout);
    let source_sha256 = listing.data()["items"]
        .as_array()
        .expect("artifact items")
        .iter()
        .find(|a| a["artifact_type"] == Value::String("SourceCode".into()))
        .and_then(|a| a["content_hash"]["value"].as_str())
        .map(str::to_string);
    (
        Outcome {
            task_status: data["task"]["status"]
                .as_str()
                .expect("data.task.status")
                .to_string(),
            class_count: result["class_count"].as_u64().expect("class_count"),
            successful_class_count: result["successful_class_count"].as_u64().unwrap_or(0),
            partial_class_count: result["partial_class_count"].as_u64().unwrap_or(0),
            failed_class_count: result["failed_class_count"].as_u64().unwrap_or(0),
            source_sha256,
        },
        task_id,
    )
}

/// CE-006 (M6-WF-07, JRX-PLAN-001 §10.4 criteria 3 and 5): an Agent that only
/// follows the workflow documents reaches the same business truth as a user who
/// drives the CLI directly and as the Desktop, which drives Application
/// Services. Every documented `Executable:`/`Arguments:` block is parsed out of
/// the markdown, executed against the real binary, and its documented readback
/// fields are asserted — a stale flag, a renamed field or a placeholder the CLI
/// cannot parse fails here rather than in front of a user.
#[test]
fn ce006_skill_documented_commands_drive_the_real_binary_end_to_end() {
    let commands = documented_commands();
    assert!(
        commands.len() >= 15,
        "the workflows document {n} executable blocks",
        n = commands.len()
    );
    for name in WORKFLOWS {
        assert!(
            commands.iter().any(|cmd| cmd.file == *name),
            "{name}.md documents no executable command"
        );
    }
    for cmd in &commands {
        assert_eq!(
            cmd.executable, "classveil",
            "{}: the Skill may only drive the CLI, got `{}`",
            cmd.file, cmd.executable
        );
        assert!(
            !cmd.args.is_empty(),
            "{}: an `Arguments:` line with no arguments",
            cmd.file
        );
    }

    let class = nodebug_class("Minimal");
    assert!(
        class.exists(),
        "corpus java8-nodebug Minimal.class must exist"
    );
    let home = tempfile::tempdir().expect("skill doc home");
    let (jar, dir) = archive_fixtures(home.path());
    let mut ctx = DocContext {
        home: home.path().to_path_buf(),
        class: class.clone(),
        jar,
        dir,
        project: String::new(),
        task: String::new(),
        artifact: String::new(),
        diagnostic: String::new(),
    };

    // 1. environment-check.md — every field it tells the reader to inspect.
    let version = ctx.run_documented(&commands, &["version"], 1);
    assert_eq!(version.status, 0, "{}", version.stderr);
    for key in ["product_version", "target", "rustc_version", "git_commit"] {
        assert!(
            version.data().get(key).is_some(),
            "`version` does not report the documented `data.{key}`"
        );
    }
    let init = ctx.run_documented(&commands, &["init"], 2);
    assert_eq!(init.data()["initialized"], Value::Bool(true));
    // `data.schema_version` is the storage migration level (the envelope's own
    // `schema_version` is the contract version), so it must be a number.
    assert!(init.data()["schema_version"].is_number());
    assert!(init.data()["paths"].is_object());
    let doctor = ctx.run_documented(&commands, &["doctor"], 3);
    assert_eq!(
        doctor.data()["healthy"],
        Value::Bool(true),
        "environment-check gates the whole Skill on data.healthy"
    );
    for key in ["os", "architecture", "target"] {
        assert!(doctor.data()["platform"][key].is_string());
    }
    assert!(doctor.data()["schema_version"].is_number());
    let cfg = ctx.run_documented(&commands, &["config", "validate"], 4);
    assert_eq!(cfg.data()["valid"], Value::Bool(true));
    let paths = ctx.run_documented(&commands, &["config", "path"], 5);
    assert!(paths.data()["data_root"].is_string());

    // 2. inspect-input.md — the document says to save `data.id`.
    let project = ctx.run_documented(&commands, &["project", "create"], 6);
    assert_eq!(project.status, 0, "{}", project.stderr);
    ctx.project = project.data()["id"]
        .as_str()
        .expect("inspect-input.md §1 names data.id as the project id")
        .to_string();
    let inspected = ctx.run_documented(&commands, &["input", "inspect"], 7);
    assert_eq!(inspected.status, 0, "{}", inspected.stderr);
    assert_eq!(
        inspected.data()["input"]["status"],
        Value::String("Ready".into()),
        "decompile-class.md only proceeds when the input is Ready"
    );
    assert_eq!(
        inspected.data()["input"]["source_kind"],
        Value::String("ClassFile".into())
    );

    // 3. decompile-class.md — the documented argv, flags and all.
    let decompile = ctx.run_documented(&commands, &["decompile", "class"], 8);
    assert!(
        decompile.status == 0 || decompile.status == 9,
        "documented decompile exited {}: {}",
        decompile.status,
        decompile.stderr
    );
    let (doc, task_id) = doc_outcome(home.path(), &decompile);
    ctx.task = task_id;

    // 4. analyze-results.md — status/summary/class_results are the contract.
    let result = ctx.run_documented(&commands, &["result", "inspect"], 9);
    assert_eq!(result.status, 0, "{}", result.stderr);
    let data = result.data();
    assert_eq!(
        data["status"].as_str(),
        Some(result_status_of_task(doc.task_status.as_str())),
        "the result status is the recovery truth the envelope reported"
    );
    assert!(
        data["summary"].is_object(),
        "`data.summary` must carry the counts"
    );
    let first_class = &data["class_results"].as_array().expect("class_results")[0];
    for key in [
        "class_name",
        "status",
        "method_summary",
        "diagnostics",
        "quality",
        "artifacts",
    ] {
        assert!(
            first_class.get(key).is_some(),
            "`class_results[]` omits the documented `{key}`"
        );
    }
    assert_eq!(first_class["class_name"], Value::String("Minimal".into()));

    // 5. inspect-diagnostics.md — count, filtered list, then one finding.
    let count = ctx.run_documented(&commands, &["diagnostic", "count"], 10);
    let counts = count.data();
    for key in ["total", "fatal", "error", "warning", "info", "trace"] {
        assert!(
            counts[key].is_u64(),
            "`diagnostic count` does not report the documented `{key}`"
        );
    }
    assert!(
        counts["total"].as_u64().unwrap_or(0) > 0,
        "a Partial run must have something to cite (§step 1)"
    );
    let filtered = ctx.run_documented(&commands, &["diagnostic", "list"], 11);
    assert_eq!(
        filtered.data()["total"].as_u64(),
        counts["warning"]
            .as_u64()
            .map(|w| w + counts["error"].as_u64().unwrap_or(0)),
        "the documented warning/error page must agree with the reported counts"
    );
    // Step 3 needs a `<DIAGNOSTIC_ID>`. For this input every finding is Info, so
    // the documented warning/error view is legitimately empty; the id is
    // therefore threaded from the *same* documented list command with its filter
    // widened — never dropped, which the documents forbid.
    let all = classveil(
        home.path(),
        &[
            "--output",
            "json",
            "diagnostic",
            "list",
            "--task",
            &ctx.task,
            "--severity",
            "trace,info,warning,error,fatal",
            "--limit",
            "50",
        ],
    );
    assert_eq!(all.status, 0, "{}", all.stderr);
    ctx.diagnostic = all.data()["items"][0]["id"]
        .as_str()
        .expect("a diagnostic id")
        .to_string();
    let shown = ctx.run_documented(&commands, &["diagnostic", "show"], 12);
    assert_eq!(shown.status, 0, "{}", shown.stderr);
    for key in [
        "category", "title", "message", "context", "location", "evidence",
    ] {
        assert!(
            shown.data().get(key).is_some(),
            "`diagnostic show` omits the documented `{key}`"
        );
    }
    for key in ["bytecode_offset", "source_span", "line"] {
        assert!(
            shown.data()["location"].get(key).is_some(),
            "`location` omits the documented `{key}`"
        );
    }
    assert_eq!(shown.data()["id"], Value::String(ctx.diagnostic.clone()));

    // 6. export-artifacts.md — list, verify, export, and the drop-directory form.
    let artifacts = ctx.run_documented(&commands, &["artifact", "list"], 13);
    let payload = artifacts.data();
    let items = payload["items"].as_array().expect("artifact items");
    let source = items
        .iter()
        .find(|a| {
            a["artifact_type"] == Value::String("SourceCode".into())
                && a["status"] == Value::String("Available".into())
        })
        .expect("only Available artifacts may be exported (§step 3)");
    ctx.artifact = source["id"].as_str().expect("artifact id").to_string();
    let verified = ctx.run_documented(&commands, &["artifact", "verify"], 14);
    assert_eq!(verified.data()["status"], Value::String("Valid".into()));
    assert_eq!(
        verified.data()["observed_hash"]["value"],
        source["content_hash"]["value"],
        "verify must re-observe the hash the listing reported"
    );
    let exported = ctx.run_documented(&commands, &["artifact", "export"], 15);
    let written = PathBuf::from(
        exported.data()["output"]
            .as_str()
            .expect("documented data.output"),
    );
    let bytes = std::fs::read(&written).expect("the documented export must write the file");
    assert_eq!(
        bytes.len() as u64,
        exported.data()["bytes"].as_u64().unwrap()
    );
    assert_eq!(
        classveil_application::artifact::sha256_hex(&bytes).value,
        source["content_hash"]["value"]
            .as_str()
            .expect("content hash"),
        "the exported bytes must be the artifact the CLI hashed"
    );
    let diag_report = ctx.run_documented(&commands, &["diagnostic", "export"], 16);
    assert!(
        diag_report.data()["artifact"]["artifact_type"] == Value::String("DiagnosticReport".into()),
        "inspect-diagnostics.md cites the returned artifact"
    );
    // The whole-source drop, in each documented input shape.
    let drop = find_block(&commands, &["decompile", "<class|jar|directory>"]);
    let expanded = ctx.expand(drop, 17);
    assert_eq!(expanded.len(), 3, "the block documents three input shapes");
    for index in 0..expanded.len() {
        // A distinct `--output-dir` per shape, so "files written" is attributable.
        let argv = ctx.expand_variant(drop, 170 + index, index);
        let run = classveil_args(home.path(), &argv);
        assert_ne!(
            run.status,
            2,
            "documented argv `{}` rejected",
            argv.join(" ")
        );
        assert!(
            run.status == 0 || run.status == 9,
            "documented drop argv `{}` exited {}: {}",
            argv.join(" "),
            run.status,
            run.stderr
        );
        let data = run.data();
        let dest = PathBuf::from(data["exported_dir"].as_str().expect("data.exported_dir"));
        let on_disk = std::fs::read_dir(&dest)
            .expect("the documented output dir must exist")
            .flatten()
            .count();
        assert_eq!(
            data["exported_count"].as_u64(),
            Some(on_disk as u64),
            "`data.exported_count` must be the number of files actually written"
        );
        assert!(on_disk > 0, "shape {} exported nothing", argv[1]);
    }

    // 7. decompile-archive.md — the two documented alternatives must agree, since
    //    the document offers one or the other for the same job.
    let from_jar = ctx.run_documented(&commands, &["decompile", "jar"], 18);
    let from_dir = ctx.run_documented(&commands, &["decompile", "directory"], 19);
    let (jar_outcome, _) = doc_outcome(home.path(), &from_jar);
    let (dir_outcome, _) = doc_outcome(home.path(), &from_dir);
    assert_eq!(jar_outcome.class_count, 2, "the fixture holds two classes");
    assert_eq!(
        jar_outcome.task_status, dir_outcome.task_status,
        "the documented jar/directory alternatives reach the same status"
    );
    assert_eq!(
        (
            jar_outcome.successful_class_count,
            jar_outcome.partial_class_count,
            jar_outcome.failed_class_count
        ),
        (
            dir_outcome.successful_class_count,
            dir_outcome.partial_class_count,
            dir_outcome.failed_class_count
        ),
        "the documented jar/directory alternatives report the same counts"
    );

    // 8. Every documented block, executed: none may fail argument parsing.
    for (index, cmd) in commands.iter().enumerate() {
        for argv in ctx.expand(cmd, 100 + index) {
            let run = classveil_args(home.path(), &argv);
            assert_ne!(
                run.status,
                2,
                "{}: `{}` is not accepted by the frozen CLI contract: {}",
                cmd.file,
                argv.join(" "),
                run.stderr
            );
        }
    }

    // 9. The documented path lands on the same business truth as the other two
    //    product forms (CE-001 compares those to each other).
    let direct_home = tempfile::tempdir().expect("direct cli home");
    let services_home = tempfile::tempdir().expect("services home");
    let direct = cli_decompile(direct_home.path(), &class);
    let via_services = harness_decompile(services_home.path(), &class);
    assert!(
        doc.source_sha256.is_some(),
        "the documented path must publish a SourceCode artifact"
    );
    assert_eq!(
        doc, direct,
        "following the Skill documents and using the CLI directly must agree"
    );
    assert_eq!(
        doc, via_services,
        "following the Skill documents and the Desktop's Application Services path must agree"
    );
}
