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
use classveil_application::dto::{
    CreateProjectRequest, DecompileOptions, DecompileRequest, InputOptions, InputSource,
    RegisterInputRequest,
};
use classveil_application::repo::{TaskRecord, TaskRepository};
use classveil_application::task::TaskType;
use classveil_infrastructure::ApplicationBootstrap;
use classveil_infrastructure::task::SqliteTaskRepository;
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
        r.status == 0 || r.status == 11,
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
    let class = corpus_class("Constants");
    assert!(class.exists(), "corpus Constants.class must exist");

    let harness_home = tempfile::tempdir().expect("harness temp");
    let cli_home = tempfile::tempdir().expect("cli temp");

    let harness = harness_decompile(harness_home.path(), &class);
    let cli = cli_decompile(cli_home.path(), &class);

    // Both must reach a definite terminal state and report the honest Partial
    // outcome for Constants (a known M4 partial case) — never an inflated
    // Complete (§9.1, DT-010, SK-011 all assert the same invariant per entry).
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
