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
//!   Services harness (the exact path the Desktop uses, with its persisted task)
//!   and through the shipped CLI binary (the exact path the Agent Skill uses,
//!   which persists nothing) yields *identical* business semantics: same terminal
//!   run status, same class aggregation, and the same recovered Java text —
//!   proven by hashing the file the CLI exported against the content hash of the
//!   artifact the Services path published.
//! * §15.3 — no entry re-implements business logic: the frozen dependency
//!   matrix keeps CLI/Desktop off the engine, the SQLite driver and the
//!   platform layer, and the Skill only drives the CLI, never the database.
//! * §16.2/§16.3 — an accepted task is never silently lost across a restart:
//!   a task left `Running` by an unclean shutdown is reconciled to a definite,
//!   inspectable terminal state and is never fabricated as `Completed`.
//! * M6-WF-07 / JRX-PLAN-001 §10.4 — the two entry forms agree on the *stream*
//!   as well as the final state: the JSONL events the CLI publishes carry the
//!   same terminal status and the same findings the Services record holds for
//!   that run (CE-005), and every `Executable:` / `Arguments:` block in the
//!   seven Skill workflow documents runs against the real binary and reproduces
//!   that same business outcome (CE-006).
//!
//! Nothing is mocked for the product path: real SQLite, real artifact storage,
//! real task/pipeline runtimes and the real Core Engine. The CLI side is driven
//! as a child process, exactly as an Agent would drive it.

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
    /// The terminal status word of the run (`Completed`, `Partial`, …).
    run_status: String,
    class_count: u64,
    successful_class_count: u64,
    partial_class_count: u64,
    failed_class_count: u64,
    /// SHA-256 of the Java source the entry delivered, hex, or `None` when the
    /// entry produced no file (the one-shot CLI only writes sources with `-o`).
    source_sha256: Option<String>,
}

/// The authoritative Services view of one finished task: the append-only
/// lifecycle history, the stored task state and the persisted findings. Read
/// through the same services and repositories the Desktop uses, so it is the
/// product's own record rather than a test-side reconstruction.
struct ServicesRecord {
    /// Lifecycle event kinds in sequence order.
    lifecycle: Vec<String>,
    /// The stored task's terminal status.
    status: String,
    /// The persisted result's status, on the result vocabulary (§3.5).
    result_status: String,
    /// Stored progress counts, as the runtime left them.
    completed: Option<u64>,
    total: Option<u64>,
    /// Persisted findings as `(code, severity)`.
    findings: Vec<(String, String)>,
    /// SHA-256 of the published SourceCode artifact, if one was published.
    source_sha256: Option<String>,
}

// --- Shared Application Services harness -----------------------------------

/// Runs the whole "decompile one class" business case through the in-process
/// Application Services stack (the identical path the Desktop drives). Returns
/// the normalized outcome together with the record the runtime itself kept, so
/// a caller can compare either half against another entry.
fn harness_run(home: &Path, class: &Path) -> (Outcome, ServicesRecord) {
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
        run_status: format!("{:?}", final_task.status),
        class_count: result.class_count,
        successful_class_count: result.successful_class_count,
        partial_class_count: result.partial_class_count,
        failed_class_count: result.failed_class_count,
        source_sha256,
    };

    let history = SqliteTaskEventRepository::new(Arc::clone(&context.database))
        .list(&task_id)
        .expect("task history");
    // The sequence must be dense and monotonic, or "append-only history" is a
    // claim the storage does not keep (§17.4).
    let expected: Vec<u64> = (1..=history.len() as u64).collect();
    let actual: Vec<u64> = history.iter().map(|e| e.sequence).collect();
    assert_eq!(
        actual, expected,
        "task history sequences are dense and ordered"
    );
    let page = services
        .diagnostics_application
        .query(DiagnosticQuery {
            filter: DiagnosticFilter {
                task_id: Some(task_id.clone()),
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
        status: format!("{:?}", final_task.status),
        result_status: format!("{:?}", result.status),
        completed: final_task.progress.completed_units,
        total: final_task.progress.total_units,
        findings,
        source_sha256: outcome.source_sha256.clone(),
    };

    context
        .shutdown(ShutdownPolicy::Graceful)
        .expect("graceful shutdown");
    (outcome, record)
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
/// normalized outcome. The one-shot form delivers its sources as files, so the
/// content the Services path keeps as an artifact is read back off disk here.
fn cli_decompile(home: &Path, class: &Path) -> Outcome {
    let dest = home.join("src");
    let r = classveil(
        home,
        &[
            "--output",
            "json",
            "decompile",
            "class",
            class.to_str().expect("utf8 path"),
            "-o",
            dest.to_str().expect("utf8 dest"),
        ],
    );
    assert!(
        r.status == 0 || r.status == 9,
        "decompile exit {}: {}",
        r.status,
        r.stderr
    );
    let data = r.data();
    let run_status = data["status"].as_str().expect("run status").to_string();
    let classes = &data["classes"];

    // The exported file *is* the published source, so hash it with the very
    // helper the artifact service uses for its content addressing.
    let source_sha256 = exported_source_hash(&dest, &data);

    // A decompilation must not leave a database behind — that is the whole point
    // of the one-shot entry, and it is what makes the Desktop's stored path a
    // genuinely different form rather than a duplicate.
    let residue = residue_of(home);
    assert!(
        residue.iter().all(|rel| rel.starts_with("src")),
        "the CLI wrote {residue:?} into its data root"
    );

    Outcome {
        run_status,
        class_count: classes["total"].as_u64().expect("classes.total"),
        successful_class_count: classes["completed"].as_u64().unwrap_or(0),
        partial_class_count: classes["partial"].as_u64().unwrap_or(0),
        failed_class_count: classes["failed"].as_u64().unwrap_or(0),
        source_sha256,
    }
}

/// Every file under `dir`, recursively, as relative paths.
fn residue_of(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                out.push(
                    path.strip_prefix(dir)
                        .unwrap_or(&path)
                        .display()
                        .to_string(),
                );
            }
        }
    }
    out.sort();
    out
}

// --- §15.2 Cross-entry semantic equivalence --------------------------------

/// CE-001: the Application Services harness (Desktop's path) and the shipped
/// CLI binary (the Skill's path) produce byte-identical business semantics for
/// the same input, because they share one Application Layer. This is the
/// central "no three implementations" proof — and the two paths really are
/// different: one persists a project, input, task, result and artifact; the
/// other persists nothing at all and hands the same Java over as files.
#[test]
fn ce001_services_harness_and_cli_agree_on_the_same_case() {
    let class = nodebug_class("Minimal");
    assert!(
        class.exists(),
        "corpus java8-nodebug Minimal.class must exist"
    );

    let harness_home = tempfile::tempdir().expect("harness temp");
    let cli_home = tempfile::tempdir().expect("cli temp");

    let (harness, record) = harness_run(harness_home.path(), &class);
    let cli = cli_decompile(cli_home.path(), &class);

    // Both must reach a definite terminal state and report the honest Partial
    // outcome for an input that cannot be fully recovered (no LocalVariableTable,
    // §11.1 / AC-021) — never an inflated Complete (§9.1, DT-010, SK-011 all
    // assert the same invariant per entry).
    assert_eq!(harness.run_status, "Partial", "harness task status");
    assert_eq!(cli.run_status, "Partial", "cli run status");

    // The aggregation is identical across entries.
    assert_eq!(harness.class_count, 1);
    assert_eq!(cli.class_count, 1);
    assert_eq!(
        harness, cli,
        "cross-entry outcomes must be identical (§15.2)"
    );
    // The Services half is self-consistent on its own two vocabularies, which is
    // what the deleted `result.inspect` used to be trusted to report.
    assert_eq!(
        record.result_status,
        result_status_of_task(record.status.as_str()),
        "the stored result projects the stored task status (§3.5)"
    );

    // The delivered Java is the *same* bytes in both: engine output is
    // deterministic, so the content hash must match across the two entries.
    let harness_hash = harness
        .source_sha256
        .expect("harness published a source artifact");
    let cli_hash = cli
        .source_sha256
        .expect("cli exported the recovered source file");
    assert_eq!(
        harness_hash, cli_hash,
        "the exported file must be the content the Source Artifact holds (§15.2)"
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

/// CE-005 (M6-WF-07, JRX-TECH-014 §7.4): the JSONL event sequence the CLI
/// publishes is a faithful projection of what the same business case produces on
/// the Services side — no invented events, nothing real omitted. CE-001 compares
/// the final business state; this compares the *stream*, which is what an Agent
/// consuming `--output jsonl` actually sees.
///
/// The CLI persists no task row any more, so there is no shared database to read
/// back. The Services half is an in-process run of the identical input, and what
/// is being proven is the equivalence a stream consumer cares about: the events
/// report the findings the engine produced and the status the run ended with.
#[test]
fn ce005_cli_jsonl_stream_matches_the_services_record_of_the_same_case() {
    let class = nodebug_class("Minimal");
    assert!(
        class.exists(),
        "corpus java8-nodebug Minimal.class must exist"
    );
    let home = tempfile::tempdir().expect("jsonl home");
    let services_home = tempfile::tempdir().expect("services home");
    let path = class.to_str().expect("utf8 path");
    let dest = home.path().join("stream-out");

    let run = classveil(
        home.path(),
        &[
            "--output",
            "jsonl",
            "decompile",
            "class",
            path,
            "-o",
            dest.to_str().expect("utf8 dest"),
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
        "a streaming run emits events, not an envelope"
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
    let run_id = started[0]["task_id"].as_str().expect("run id").to_string();
    for event in events
        .iter()
        .filter(|e| e["type"] != Value::String("diagnostic".into()))
    {
        assert_eq!(
            event["task_id"].as_str(),
            Some(run_id.as_str()),
            "every task-scoped event names the same run"
        );
    }
    // A one-shot run publishes no progress at all: the pipeline reports nothing
    // before it finishes, so any interim count could only be invented (§7.6).
    assert!(
        !events
            .iter()
            .any(|e| e["type"] == Value::String("progress".into())),
        "one-shot runs must not stream a progress event: {}",
        run.stdout
    );

    // --- the same case, as the Services runtime records it -------------------
    let (_, record) = harness_run(services_home.path(), &class);
    assert_eq!(
        last["status"].as_str(),
        Some(record.status.as_str()),
        "the terminal event reports the status the services path reaches"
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
    // The lifecycle history is dense: a run started exactly once and landed in
    // exactly one terminal event, and nothing the stream published is unrecorded.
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
    assert_eq!(
        record
            .lifecycle
            .iter()
            .filter(|e| **e == expected_terminal)
            .count(),
        1,
        "a task has one terminal lifecycle event"
    );
    // The Services side may keep real unit counts; they must at least be honest.
    if let (Some(completed), Some(total)) = (record.completed, record.total) {
        assert!(
            completed <= total,
            "stored progress {completed}/{total} cannot exceed its total"
        );
    }

    // The diagnostics the run produced are both streamed and persisted: same
    // codes, same severities, none invented and none omitted. Before M6-WF-07 the
    // pipeline kept only counts, so this set was empty for every real run.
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

    // And the streamed run delivered the same Java the Services run published.
    let exported = residue_of(&dest);
    assert_eq!(
        exported.len(),
        1,
        "one class exports one unit, got {exported:?}"
    );
    let bytes = std::fs::read(dest.join(&exported[0])).expect("exported source");
    assert_eq!(
        classveil_application::artifact::sha256_hex(&bytes).value,
        record
            .source_sha256
            .expect("the services path published a SourceCode artifact"),
        "a streamed run must write the content the stored path archived"
    );
    // Streaming changes nothing about persistence: still no database behind it.
    let residue = residue_of(home.path());
    assert!(
        residue.iter().all(|rel| rel.starts_with("stream-out")),
        "the jsonl run wrote {residue:?} into its data root"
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

/// Concrete values for every placeholder the workflow documents use, filled in
/// as the documented sequence produces them. An unregistered placeholder fails
/// the test, so the documents and the CLI cannot drift apart quietly.
#[derive(Debug, Clone)]
struct DocContext {
    /// The CLI data root. `doctor` and the `config` subcommands create the store
    /// there; every other documented command has to leave it alone.
    home: PathBuf,
    /// Where a documented `-o <DEST_DIR>` writes, deliberately outside `home` so
    /// an exported file can never be mistaken for persistence.
    out: PathBuf,
    class: PathBuf,
    jar: PathBuf,
    dir: PathBuf,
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
            "<PATH.jar>" => self.jar.to_string_lossy().into_owned(),
            "<PATH-dir>" => self.dir.to_string_lossy().into_owned(),
            "<PATH>" => self.path_for(built).to_string_lossy().into_owned(),
            "<DEST_DIR>" | "<DIR>" => self
                .out
                .join(format!("drop-{seq}"))
                .to_string_lossy()
                .into_owned(),
            other if other.starts_with('<') && other.ends_with('>') => {
                panic!("documented placeholder `{other}` is not registered in CE-006")
            }
            literal => literal.to_string(),
        }
    }

    /// Expands one documented block into the argv it actually runs. Every block
    /// the seven workflows carry is a single concrete command — the one-shot
    /// surface removed the `<class|jar|directory>` alternation — so there is
    /// nothing left to fan out, and a leftover placeholder is a hard failure.
    fn argv_for(&self, cmd: &DocCommand, seq: usize) -> Vec<String> {
        let mut argv = Vec::with_capacity(cmd.args.len());
        for token in &cmd.args {
            argv.push(self.resolve(token, &argv, seq));
        }
        argv
    }

    /// Runs one documented block verbatim (after placeholder substitution) and
    /// returns its envelope. Parsing failures (exit 2) fail the call site.
    fn run_documented(&self, commands: &[DocCommand], head: &[&str], seq: usize) -> Run {
        let cmd = find_block(commands, head);
        let argv = self.argv_for(cmd, seq);
        let run = classveil_args(&self.home, &argv);
        assert_ne!(
            run.status,
            2,
            "the documented argv {} was rejected by the CLI: {}",
            argv.join(" "),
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
fn archive_fixtures(root: &Path) -> (PathBuf, PathBuf) {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    let jar = root.join("two.jar");
    let file = std::fs::File::create(&jar).expect("create jar");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let dir = root.join("classes");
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

/// The path a unit's file lands at inside an export directory: the package the
/// recovered file declares for itself, turned into directories, then its name —
/// the layout `export-artifacts.md` §4 promises and `source_export` writes.
fn unit_relative_path(unit: &Value) -> Option<PathBuf> {
    let file = unit["file"].as_str()?;
    let mut path = PathBuf::new();
    for segment in unit["package"].as_str().unwrap_or_default().split('.') {
        if !segment.is_empty() {
            path.push(segment);
        }
    }
    path.push(file);
    Some(path)
}

/// SHA-256 of the first exported source, read back off disk with the same helper
/// the artifact service uses for content addressing. `None` when the run exported
/// nothing, which is what a one-shot run without `-o` does.
fn exported_source_hash(dest: &Path, data: &Value) -> Option<String> {
    let unit = data["units"].as_array()?.first()?;
    let bytes = std::fs::read(dest.join(unit_relative_path(unit)?)).ok()?;
    Some(classveil_application::artifact::sha256_hex(&bytes).value)
}

/// Reads the normalized business outcome through the exact one-shot envelope
/// fields the workflow documents name: `data.status`, the
/// `data.classes { total, completed, partial, failed }` roll-up, and — only when
/// the documented command carried `-o` — the content of the file it wrote.
fn doc_outcome(run: &Run) -> Outcome {
    let data = run.data();
    let classes = &data["classes"];
    let source_sha256 = data["exported_dir"]
        .as_str()
        .map(PathBuf::from)
        .and_then(|dest| exported_source_hash(&dest, &data));
    Outcome {
        run_status: data["status"]
            .as_str()
            .expect("decompile-class.md §3 names data.status")
            .to_string(),
        class_count: classes["total"].as_u64().expect("data.classes.total"),
        successful_class_count: classes["completed"].as_u64().unwrap_or(0),
        partial_class_count: classes["partial"].as_u64().unwrap_or(0),
        failed_class_count: classes["failed"].as_u64().unwrap_or(0),
        source_sha256,
    }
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
        commands.len() >= 11,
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
        // The removed surface must not survive anywhere in a documented command,
        // not even as a token an Agent would obediently type.
        assert!(
            !cmd.args.iter().any(|token| [
                "project",
                "task",
                "result",
                "artifact",
                "diagnostic",
                "init",
                "report"
            ]
            .contains(&token.as_str())),
            "{}: documents the removed command `{}`",
            cmd.file,
            cmd.args.join(" ")
        );
    }

    let class = nodebug_class("Minimal");
    assert!(
        class.exists(),
        "corpus java8-nodebug Minimal.class must exist"
    );
    let home = tempfile::tempdir().expect("skill doc home");
    let out = tempfile::tempdir().expect("skill doc exports");
    let fixtures = tempfile::tempdir().expect("skill doc fixtures");
    let (jar, dir) = archive_fixtures(fixtures.path());
    let ctx = DocContext {
        home: home.path().to_path_buf(),
        out: out.path().to_path_buf(),
        class: class.clone(),
        jar: jar.clone(),
        dir: dir.clone(),
    };

    // 1. environment-check.md — every field it tells the reader to inspect.
    let version = ctx.run_documented(&commands, &["version"], 1);
    assert_eq!(version.status, 0, "{}", version.stderr);
    for key in [
        "product_version",
        "component",
        "build_identifier",
        "target",
        "rustc_version",
        "git_commit",
        "channel",
    ] {
        assert!(
            version.data().get(key).is_some(),
            "`version` does not report the documented `data.{key}`"
        );
    }
    // §2 states there is no `classveil init` any more: `doctor` performs the
    // first-run setup on demand, so nothing may document the removed command.
    assert!(
        !commands
            .iter()
            .any(|cmd| cmd.args.first().map(String::as_str) == Some("init")),
        "a workflow still documents the removed `init` command"
    );
    let doctor = ctx.run_documented(&commands, &["doctor"], 2);
    assert_eq!(
        doctor.data()["healthy"],
        Value::Bool(true),
        "environment-check gates the whole Skill on data.healthy"
    );
    for key in ["os", "architecture", "target"] {
        assert!(doctor.data()["platform"][key].is_string());
    }
    // `data.schema_version` is the storage migration level (an integer) and the
    // envelope's own `schema_version` is the contract version (a string); §2 warns
    // against reading one as the other.
    assert!(doctor.data()["schema_version"].is_number());
    assert!(doctor.json()["schema_version"].is_string());
    for key in ["data_root", "config_dir", "database", "artifacts", "logs"] {
        assert!(
            doctor.data()["paths"][key].is_string(),
            "`doctor` omits the documented `data.paths.{key}`"
        );
    }
    let cfg = ctx.run_documented(&commands, &["config", "validate"], 3);
    assert_eq!(cfg.data()["valid"], Value::Bool(true));
    let paths = ctx.run_documented(&commands, &["config", "path"], 4);
    for key in ["data_root", "config_dir", "database", "artifacts", "logs"] {
        assert!(
            paths.data()[key].is_string(),
            "`config path` omits the documented `data.{key}`"
        );
    }
    // Booting the application is what creates the store, and these environment
    // commands are the only documented ones allowed to.
    assert!(
        residue_of(home.path())
            .iter()
            .any(|rel| rel.ends_with(".sqlite")),
        "the environment workflow did not create the data root it reports: {:?}",
        residue_of(home.path())
    );

    // 2. inspect-input.md — §2 lists the envelope fields, and they are the only
    //    ones an Agent is told to read.
    let inspected = ctx.run_documented(&commands, &["inspect"], 5);
    assert_eq!(inspected.status, 0, "{}", inspected.stderr);
    let input = inspected.data();
    assert_eq!(
        input["input"],
        Value::String(class.to_string_lossy().into_owned()),
        "`data.input` is the path exactly as it was given"
    );
    for key in [
        "total_entries",
        "class_entries",
        "rejected_entries",
        "listed",
    ] {
        assert!(
            input[key].is_u64(),
            "`inspect` omits the documented whole-input count `{key}`"
        );
    }
    assert_eq!(
        input["source_hash"]["algorithm"],
        Value::String("Sha256".into()),
        "§2 names source_hash {{ algorithm, value }} for a single input"
    );
    let entry = &input["entries"].as_array().expect("entries")[0];
    for key in ["binary_name", "size", "status", "locator"] {
        assert!(
            entry.get(key).is_some(),
            "`entries[]` omits the documented `{key}`"
        );
    }
    assert_eq!(entry["status"], Value::String("Accepted".into()));
    assert_eq!(
        entry["locator"].as_object().expect("locator").len(),
        1,
        "a locator names exactly one origin"
    );
    assert!(entry["locator"].get("StandaloneFile").is_some());
    assert!(
        input["listed"].as_u64().unwrap() <= input["total_entries"].as_u64().unwrap(),
        "the bounded list cannot show more entries than the input holds (§2)"
    );
    assert!(input["warnings"].is_array());

    // 3. decompile-class.md — the documented argv, continuation lines and all.
    let decompile =
        ctx.run_documented(&commands, &["decompile", "class", "<PATH>", "--timeout"], 6);
    assert!(
        decompile.status == 0 || decompile.status == 9,
        "documented decompile exited {}: {}",
        decompile.status,
        decompile.stderr
    );
    let mut doc = doc_outcome(&decompile);
    let payload = decompile.data();
    assert_eq!(payload["kind"], Value::String("class".into()));
    assert!(
        payload["run_id"]
            .as_str()
            .unwrap_or_default()
            .starts_with("run-"),
        "§3 names data.run_id as this run's identifier"
    );
    for key in ["exported_dir", "exported_count", "export_skipped"] {
        assert_eq!(
            payload[key],
            Value::Null,
            "`{key}` is null unless --output-dir was given (§3)"
        );
    }
    assert_eq!(
        doc.run_status, "Partial",
        "an input with no LocalVariableTable stays Partial (§11.1)"
    );

    // 4. analyze-results.md — the profile's roll-up is the same business truth the
    //    decompile of the same input reported, or the two documents disagree.
    let analyzed = ctx.run_documented(&commands, &["analyze", "class"], 7);
    assert!(
        analyzed.status == 0 || analyzed.status == 9,
        "documented analyze exited {}: {}",
        analyzed.status,
        analyzed.stderr
    );
    let data = analyzed.data();
    assert!(data["status"].is_string(), "§2 says to quote data.status");
    for key in ["total", "completed", "partial", "failed"] {
        assert!(
            data["classes"][key].is_u64(),
            "`data.classes` omits the documented `{key}`"
        );
    }
    let unit = &data["units"].as_array().expect("standard generates source")[0];
    for key in ["file", "package", "status", "lines"] {
        assert!(
            unit.get(key).is_some(),
            "`units[]` omits the documented `{key}`"
        );
    }
    assert_eq!(
        data["exported_dir"],
        Value::Null,
        "analyze-results.md §1: `analyze` reports, it does not deliver files"
    );
    assert_eq!(
        doc_outcome(&analyzed),
        doc,
        "the documented `analyze` and `decompile` of one input report one truth (§15.2)"
    );

    // 5. inspect-diagnostics.md — the findings travel inside the run's envelope,
    //    completely, because a one-shot run stores nothing to query afterwards.
    let findings_run =
        ctx.run_documented(&commands, &["decompile", "class", "<PATH>", "--output"], 8);
    let payload = findings_run.data();
    let findings = payload["diagnostics"]
        .as_array()
        .expect("data.diagnostics is an array");
    assert!(
        !findings.is_empty(),
        "a Partial run must carry the findings that explain it (§4)"
    );
    for finding in findings {
        for key in [
            "code",
            "severity",
            "message",
            "class_id",
            "method_id",
            "stage",
            "bytecode_offset",
        ] {
            assert!(
                finding.get(key).is_some(),
                "a diagnostic omits the documented `{key}`"
            );
        }
        assert!(
            matches!(
                finding["severity"].as_str().unwrap_or_default(),
                "Fatal" | "Error" | "Warning" | "Info" | "Trace"
            ),
            "`{}` is outside the documented severity scale",
            finding["severity"]
        );
    }
    // §3 ties each finding to the source it affects: a `class_id` names one of the
    // units the same envelope reported.
    let stems: Vec<&str> = payload["units"]
        .as_array()
        .expect("units")
        .iter()
        .filter_map(|u| u["file"].as_str())
        .map(|file| file.strip_suffix(".java").unwrap_or(file))
        .collect();
    for finding in findings {
        if let Some(class_id) = finding["class_id"].as_str() {
            assert!(
                stems.contains(&class_id),
                "a diagnostic names `{class_id}`, which no unit reports"
            );
        }
    }
    for key in ["has_more", "page", "total"] {
        assert!(
            payload.get(key).is_none(),
            "`data.diagnostics` is complete for the run, not a page (`{key}`)"
        );
    }

    // 6. export-artifacts.md — the same command that recovered the source is the
    //    only way to place it on disk, and it reports what actually landed.
    let exported = ctx.run_documented(&commands, &["decompile", "class", "<PATH>", "-o"], 9);
    assert!(
        exported.status == 0 || exported.status == 9,
        "documented export exited {}: {}",
        exported.status,
        exported.stderr
    );
    let data = exported.data();
    let dest = PathBuf::from(
        data["exported_dir"]
            .as_str()
            .expect("documented data.exported_dir"),
    );
    let on_disk = residue_of(&dest);
    assert_eq!(
        data["exported_count"].as_u64(),
        Some(on_disk.len() as u64),
        "`data.exported_count` must be the number of files actually written"
    );
    assert_eq!(
        data["export_skipped"],
        Value::Array(Vec::new()),
        "a fresh destination clashes with nothing (§3)"
    );
    assert_eq!(
        on_disk,
        ["Minimal.java".to_string()],
        "§4: a default-package file lands at the root of the tree"
    );
    doc.source_sha256 = doc_outcome(&exported).source_sha256;

    // 7. decompile-archive.md — the two documented alternatives must agree, since
    //    the document offers one or the other for the same job.
    let from_jar = ctx.run_documented(&commands, &["decompile", "jar"], 10);
    let from_dir = ctx.run_documented(&commands, &["decompile", "directory"], 11);
    let jar_outcome = doc_outcome(&from_jar);
    let dir_outcome = doc_outcome(&from_dir);
    assert_eq!(jar_outcome.class_count, 2, "the fixture holds two classes");
    assert_eq!(
        jar_outcome, dir_outcome,
        "the documented jar/directory alternatives reach the same business outcome"
    );
    // …while the envelope still says which shape each command actually read.
    assert_eq!(
        from_jar.data()["kind"],
        Value::String("archive".into()),
        "decompile-class.md §3: kind comes from the input shape"
    );
    assert_eq!(from_dir.data()["kind"], Value::String("directory".into()));

    // 8. Every documented block, executed: none may fail argument parsing.
    for (index, cmd) in commands.iter().enumerate() {
        let argv = ctx.argv_for(cmd, 100 + index);
        let run = classveil_args(&ctx.home, &argv);
        assert_ne!(
            run.status,
            2,
            "{}: `{}` is not accepted by the frozen CLI contract: {}",
            cmd.file,
            argv.join(" "),
            run.stderr
        );
    }

    // 9. The documented path lands on the same business truth as the other two
    //    product forms (CE-001 compares those to each other).
    let direct_home = tempfile::tempdir().expect("direct cli home");
    let services_home = tempfile::tempdir().expect("services home");
    let direct = cli_decompile(direct_home.path(), &class);
    let (via_services, _) = harness_run(services_home.path(), &class);
    assert!(
        doc.source_sha256.is_some(),
        "the documented `-o` run must deliver a source file to hash"
    );
    assert_eq!(
        doc, direct,
        "following the Skill documents and using the CLI directly must agree"
    );
    assert_eq!(
        doc, via_services,
        "following the Skill documents and the Desktop's Application Services path must agree"
    );

    // 10. The one-shot half of the documented surface persists nothing, which is
    //     what keeps the stored path a genuinely different form (§15.2). Run in a
    //     data root nothing has booted in yet.
    let one_shot = tempfile::tempdir().expect("one-shot doc home");
    let mut driven = 0_usize;
    for (index, cmd) in commands.iter().enumerate() {
        if !matches!(
            cmd.args.first().map(String::as_str),
            Some("inspect") | Some("decompile") | Some("analyze")
        ) {
            continue;
        }
        driven += 1;
        let argv = ctx.argv_for(cmd, 200 + index);
        let run = classveil_args(one_shot.path(), &argv);
        assert_ne!(
            run.status,
            2,
            "{}: `{}` rejected: {}",
            cmd.file,
            argv.join(" "),
            run.stderr
        );
    }
    assert!(
        driven >= 6,
        "the workflows document {driven} one-shot blocks"
    );
    assert!(
        residue_of(one_shot.path()).is_empty(),
        "the documented one-shot commands wrote {:?} into a pristine data root",
        residue_of(one_shot.path())
    );
}
