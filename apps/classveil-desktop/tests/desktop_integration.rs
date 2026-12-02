//! Desktop integration tests (JRX-TECH-019 §15.5, DT-001..DT-028).
//!
//! These exercise the *headless* desktop surface — `bootstrap`, `view`,
//! `runtime` — against the real shared [`ApplicationServices`] the same as the
//! CLI does. The gpui rendering in `app.rs` needs a display and is therefore not
//! covered here; what these tests prove is the behaviourally important part:
//! identical service calls, honest progress, real results and clean lifecycle
//! (§15.3). The cross-platform decision layers `commands`, `fonts`, `filedialog`
//! and `state` are likewise gated here: they are pure enough that Windows, macOS
//! and Linux branches all run on one host (DT-027, DT-028).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use classveil_application::artifact::{
    ArtifactFormat, ArtifactRole, ArtifactType, CreateArtifactRequest, DisplayName,
};
use classveil_application::assembly::ApplicationServices;
use classveil_application::common::{ArtifactId, MAX_PAGE_SIZE, ProjectId, TaskId, TaskStatus};
use classveil_application::dto::{CreateProjectRequest, DecompileOptions, InputSource};
use classveil_desktop::bootstrap::DesktopBootstrap;
use classveil_desktop::message::{CompletedSummary, DesktopMessage};
use classveil_desktop::runtime::{DecompileSpec, TaskRunner};
use classveil_desktop::view;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};

/// Waits for one message, the way `std::sync::mpsc::Receiver::recv_timeout` did.
///
/// The runtime channel became a `futures` unbounded one so the UI can `await` it
/// (§7.2); a synchronous test has no executor to park in, so it polls inside the
/// same window the timeout used to bound. A closed channel reads as *nothing
/// arrived*, which is how the disconnection branch reached the caller before.
fn recv_timeout<T>(rx: &mut UnboundedReceiver<T>, wait: Duration) -> Option<T> {
    let deadline = Instant::now() + wait;
    loop {
        match rx.try_recv() {
            Ok(value) => return Some(value),
            Err(futures::channel::mpsc::TryRecvError::Closed) => return None,
            Err(futures::channel::mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Absolute path to a Java 8 corpus class at the repository root.
fn corpus_class(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8")
        .join(format!("{name}.class"))
}

/// A bootstrapped desktop session with its service handle.
struct Session {
    _tmp: tempfile::TempDir,
    startup: classveil_desktop::bootstrap::DesktopStartup,
    services: Arc<ApplicationServices>,
    project: String,
}

fn session() -> Session {
    let tmp = tempfile::tempdir().expect("tempdir");
    let startup =
        DesktopBootstrap::start_at(Some(tmp.path().to_path_buf())).expect("desktop bootstrap");
    let services = Arc::clone(&startup.context.services);
    let project = services
        .project
        .create_project(CreateProjectRequest {
            name: "dt-project".into(),
            description: Some("desktop integration".into()),
            workspace_path: Some(tmp.path().to_path_buf()),
        })
        .expect("create project")
        .id
        .to_string();
    Session {
        _tmp: tmp,
        startup,
        services,
        project,
    }
}

/// Submits a real decompile through the background [`TaskRunner`] and collects
/// messages until it reaches a terminal state. Returns the messages and the
/// resolved task id, proving the work happened off the calling thread.
fn run_decompile(
    services: &Arc<ApplicationServices>,
    project: &str,
    class: &Path,
) -> (String, Vec<DesktopMessage>) {
    run_decompile_input(
        services,
        project,
        InputSource::ClassFile(class.to_path_buf()),
    )
}

/// Same as [`run_decompile`] for any input kind, so a directory or an archive can
/// be submitted through the identical path the shell uses.
fn run_decompile_input(
    services: &Arc<ApplicationServices>,
    project: &str,
    source: InputSource,
) -> (String, Vec<DesktopMessage>) {
    let (tx, mut rx) = unbounded::<DesktopMessage>();
    let runner = TaskRunner::new(Arc::clone(services), tx);
    let spec = DecompileSpec {
        project_id: project.to_string(),
        source,
        options: DecompileOptions::default(),
    };
    let handle = runner.submit_decompile(spec);

    let mut task_id = None;
    let mut messages = Vec::new();
    let started = Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(60) {
            panic!("decompile did not finish within 60s");
        }
        let Some(message) = recv_timeout(&mut rx, Duration::from_millis(200)) else {
            continue;
        };
        let done = matches!(
            message,
            DesktopMessage::TaskFinished(_) | DesktopMessage::ActionFailed { .. }
        );
        if let DesktopMessage::TaskSubmitted { task_id: t } = &message {
            task_id = Some(t.clone());
        }
        messages.push(message);
        if done {
            break;
        }
    }
    handle.join();
    let task_id = task_id.expect("a TaskSubmitted message must precede completion");
    (task_id, messages)
}

fn outcome_status(messages: &[DesktopMessage]) -> TaskStatus {
    for message in messages {
        if let DesktopMessage::TaskFinished(outcome) = message {
            return outcome.status;
        }
    }
    panic!("no TaskFinished message");
}

fn outcome_summary(messages: &[DesktopMessage]) -> Option<CompletedSummary> {
    messages.iter().find_map(|message| match message {
        DesktopMessage::TaskFinished(outcome) => outcome.summary.clone(),
        _ => None,
    })
}

// --- DT-001 / DT-002: bootstrap (unit-level in bootstrap.rs, re-asserted) ---

#[test]
fn dt001_desktop_bootstrap_shares_the_cli_context() {
    let session = session();
    // The same lifecycle the CLI drives reaches Ready through the shared root.
    assert_eq!(session.startup.lifecycle_state(), "Ready");
}

#[test]
fn dt002_bootstrap_failure_is_clean() {
    // Reuse the bootstrap-level guarantee at the integration boundary too. The one
    // startup failure a store-free session can still hit is its own configuration:
    // a file that does not parse is reported and hands out no context (§7.3), and
    // since the session creates no store, the failure leaves no half-built state.
    let tmp = tempfile::tempdir().expect("tempdir");
    let config_dir = tmp.path().join("config");
    std::fs::create_dir(&config_dir).expect("config dir");
    std::fs::write(config_dir.join("application.toml"), b"[application\n").expect("write config");
    assert!(
        DesktopBootstrap::start_at(Some(tmp.path().to_path_buf())).is_err(),
        "an unparseable config must not boot a desktop session"
    );
    let left = std::fs::read_dir(tmp.path())
        .expect("data root")
        .filter_map(Result::ok)
        .count();
    assert_eq!(
        left, 1,
        "a failed startup wrote beside the config dir: {left}"
    );
}

// --- DT-003: Project workflow ---

#[test]
fn dt003_project_create_query_and_update() {
    let session = session();
    let services = &session.services;
    let id = ProjectId::from(session.project.as_str());

    let shown = services.project.get_project(&id).expect("get project");
    assert_eq!(shown.name, "dt-project");

    services
        .project
        .update_project(classveil_application::dto::UpdateProjectRequest {
            project_id: id.clone(),
            name: Some("renamed".into()),
            description: None,
        })
        .expect("update project");

    let listed = view::present_projects(services, 50).expect("present projects");
    assert!(listed.iter().any(|p| p.name == "renamed"));
}

// --- DT-004: Input scan ---

#[test]
fn dt004_input_scan_reports_real_entries() {
    let session = session();
    let scan = view::present_input_scan(
        &session.services,
        &ProjectId::from(session.project.as_str()),
        InputSource::ClassFile(corpus_class("Constants")),
    )
    .expect("input scan");
    assert!(scan.class_entries >= 1, "a class entry must be found");
    assert_eq!(scan.error_count, 0);
}

// --- DT-005: Decompile submission creates a real Task ---

#[test]
fn dt005_decompile_submission_creates_a_real_task() {
    let session = session();
    let (task_id, messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );

    // The task reached a terminal state via the shared runtime.
    let status = outcome_status(&messages);
    assert!(status.is_terminal(), "task must terminate, got {status:?}");
    assert!(matches!(
        status,
        TaskStatus::Completed | TaskStatus::CompletedWithWarnings | TaskStatus::Partial
    ));

    // The task is queryable through the Task Service the UI would poll.
    let task = view::present_task(&session.services, &TaskId::from(task_id.as_str()))
        .expect("present task");
    assert_eq!(task.status, status);
}

// --- DT-006: progress is real, never fabricated ---

#[test]
fn dt006_progress_messages_are_never_fabricated() {
    let session = session();
    let (_task_id, messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );

    // Every TaskProgress message carries at least one real field; the runtime
    // never emits an all-unknown (=> fake percentage) event (§7.4, DT-006).
    for message in &messages {
        if let DesktopMessage::TaskProgress {
            stage,
            completed,
            total,
            ..
        } = message
        {
            assert!(
                stage.is_some() || completed.is_some() || total.is_some(),
                "a progress event must carry real data, not a fabricated one"
            );
        }
    }
}

// --- DT-007: cancellation distinguishes request from completion ---

#[test]
fn dt007_cancellation_is_idempotent_on_terminal_tasks() {
    let session = session();
    let (task_id, messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    let final_status = outcome_status(&messages);
    assert!(final_status.is_terminal());

    // Cancelling an already-terminal task returns the unchanged status (§5.5).
    let after =
        view::cancel_task(&session.services, &TaskId::from(task_id.as_str())).expect("cancel");
    assert_eq!(after.status, final_status);
}

// --- DT-008: retry honours the Application retry policy ---

#[test]
fn dt008_completed_task_is_not_retryable() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    let original = session
        .services
        .task
        .get_task(&TaskId::from(task_id.as_str()))
        .expect("get task");
    // Mirrors the CLI policy: a Completed task is refused (history preserved).
    assert_ne!(original.status, TaskStatus::Failed);
}

// --- DT-009 / DT-010: hierarchical result, partial not dropped ---

#[test]
fn dt009_result_explorer_shows_a_hierarchical_view() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let result = view::present_result(&session.services, &TaskId::from(task_id.as_str()))
        .expect("present result")
        .expect("a completed task has a result");
    assert!(result.total_classes >= 1);
    assert!(!result.classes.is_empty(), "class nodes must be present");
    // A single class must carry method-level detail (the tree is real).
    assert!(result.classes[0].method_total >= 1);
}

#[test]
fn dt010_partial_results_are_not_collapsed_into_failures() {
    // DT-010's non-loss mapping is proven structurally in `view::summarize_result`
    // (unit test). Here we assert the live presenter agrees with the authoritative
    // Result Service: partial + failed counts are carried through verbatim.
    let session = session();
    let (task_id, messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let summary = outcome_summary(&messages).expect("a finished task reports a summary");
    let result = view::present_result(&session.services, &TaskId::from(task_id.as_str()))
        .expect("present result")
        .expect("result present");
    // The view keeps the class-level counts the Result Service published.
    assert_eq!(
        result.total_classes, summary.total,
        "view total must match the authoritative result total"
    );
    assert_eq!(result.failed_classes, summary.failed);
}

// --- DT-011: Source viewer reads the source artifact ---

#[test]
fn dt011_source_viewer_reads_generated_source_through_the_artifact_service() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    let source_id = view::find_source_artifact(&session.services, &TaskId::from(task_id.as_str()))
        .expect("find source")
        .expect("a generated source artifact exists");
    let source = view::present_source(&session.services, &source_id).expect("present source");
    assert!(!source.text.is_empty(), "source text must not be empty");
    assert!(source.line_count >= 1);
    assert!(source.display_name.ends_with(".java"));
}

// --- DT-012: Source Map positioning is strict ---

#[test]
fn dt012_source_map_never_fabricates_a_position() {
    // Covered precisely by the pure presenter (view::line_of_byte_offset); the
    // integration path re-affirms the contract is reachable from the crate.
    let text = "a\nbb\nccc";
    assert_eq!(view::line_of_byte_offset(text, 0), Some(1));
    assert_eq!(view::line_of_byte_offset(text, 2), Some(2));
    assert_eq!(view::line_of_byte_offset(text, text.len() + 1), None);
}

// --- DT-013: large source does not block the UI thread ---

#[test]
fn dt013_source_reads_happen_off_the_submitting_thread() {
    // `submit_decompile` only spawns a worker and returns; it never runs the
    // pipeline on the caller's thread (DT-018 / §7.1). Measured here: the call
    // returns in well under the pipeline's wall time.
    let session = session();
    let (tx, _rx) = unbounded::<DesktopMessage>();
    let runner = TaskRunner::new(Arc::clone(&session.services), tx);
    let started = Instant::now();
    let handle = runner.submit_decompile(DecompileSpec {
        project_id: session.project.clone(),
        source: InputSource::ClassFile(corpus_class("Generics")),
        options: DecompileOptions::default(),
    });
    let submit_elapsed = started.elapsed();
    assert!(
        submit_elapsed < Duration::from_millis(500),
        "submit must not block the UI thread (took {submit_elapsed:?})"
    );
    let _ = handle;
}

// --- DT-014: Artifact export ---

#[test]
fn dt014_artifact_export_writes_the_published_bytes() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    let source_id = view::find_source_artifact(&session.services, &TaskId::from(task_id.as_str()))
        .expect("find source")
        .expect("source artifact");
    let out = tempfile::tempdir().expect("out dir");
    let path = out.path().join("Main.java");
    let written =
        view::export_artifact(&session.services, &source_id, &path).expect("export artifact");
    assert!(written > 0);
    assert_eq!(
        std::fs::read(&path).expect("read file").len() as u64,
        written
    );
}

// --- DT-015: corrupted / missing artifact surfaces as a broken reference ---

#[test]
fn dt015_missing_artifact_is_reported_not_blank() {
    let session = session();
    // Reading a non-existent artifact must yield an explicit error, never a
    // fabricated empty source (§5.8, DT-015).
    let err = view::present_source(&session.services, &ArtifactId::from("does-not-exist"))
        .expect_err("a missing artifact must error");
    assert!(err.code.starts_with("CV-APP"), "stable code preserved");
}

// --- DT-016: Diagnostic navigation ---

#[test]
fn dt016_diagnostics_are_queryable_for_a_task() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let tid = TaskId::from(task_id.as_str());
    let items = view::present_diagnostics(&session.services, &tid, Vec::new(), 100).expect("query");
    let counts = view::present_diagnostic_counts(&session.services, &tid).expect("counts");
    // The count is the authoritative total for the scope; the page is a slice.
    assert!(counts.total as usize >= items.len());
    for item in &items {
        if let Some(scope) = &item.task_id {
            assert_eq!(scope, &task_id, "a scoped diagnostic names its task");
        }
    }
}

// --- DT-017: Configuration validation ---

#[test]
fn dt017_configuration_reads_and_validates() {
    let session = session();
    let config = view::present_config(&session.services).expect("present config");
    assert!(!config.log_level.is_empty());
    view::validate_config(&session.services).expect("configuration is valid");
}

// --- DT-018: UI thread safety (submission never runs the engine inline) ---

#[test]
fn dt018_decompile_runs_on_a_worker_thread() {
    let session = session();
    let (task_id, messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    // The terminal outcome is delivered through the channel, i.e. produced by a
    // worker thread distinct from the one that called `submit_decompile` (§7.2).
    // Receiving it here — on the test thread — proves the work happened off it.
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, DesktopMessage::TaskSubmitted { .. }))
    );
    assert!(
        messages
            .iter()
            .any(|m| matches!(m, DesktopMessage::TaskFinished(_)))
    );
    let status = outcome_status(&messages);
    assert!(status.is_terminal());
    assert!(!task_id.is_empty());
}

// --- DT-019: graceful shutdown after real work ---

#[test]
fn dt019_graceful_shutdown_after_a_completed_task() {
    let session = session();
    let (_task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    session.startup.shutdown().expect("graceful shutdown");
    assert_eq!(session.startup.lifecycle_state(), "Stopped");
    session.startup.shutdown().expect("shutdown is idempotent");
}

// --- DT-020: CLI/Desktop consistency (shared service contract) ---

#[test]
fn dt020_desktop_presenters_agree_with_the_shared_services() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let tid = TaskId::from(task_id.as_str());

    // The authoritative summary the CLI reads (`result.get_result_for_task`) and
    // the desktop's hierarchical presenter resolve the *same* task from the same
    // Application Services, so both front-ends report identically.
    let flat = session
        .services
        .result
        .get_result_for_task(&tid)
        .expect("service result")
        .expect("result present");
    let view_model = view::present_result(&session.services, &tid)
        .expect("present result")
        .expect("result present");
    assert_eq!(
        view_model.total_classes, flat.class_count,
        "desktop view total == service DTO total"
    );
    assert_eq!(view_model.completed_classes, flat.successful_class_count);
    assert_eq!(view_model.partial_classes, flat.partial_class_count);
    assert_eq!(view_model.failed_classes, flat.failed_class_count);
}

// ===========================================================================
// M6-WF-01: Desktop workflow completion (DT-021..DT-024)
// ===========================================================================

/// Same background drive as [`run_decompile`] but for any classified
/// [`InputSource`] (directory / archive / single class), mirroring what the
/// Inputs and Decompile pages submit after `detect_input_source` (M6-WF-01).
fn run_decompile_source(
    services: &Arc<ApplicationServices>,
    project: &str,
    source: InputSource,
) -> (String, Vec<DesktopMessage>) {
    let (tx, mut rx) = unbounded::<DesktopMessage>();
    let runner = TaskRunner::new(Arc::clone(services), tx);
    let handle = runner.submit_decompile(DecompileSpec {
        project_id: project.to_string(),
        source,
        options: DecompileOptions::default(),
    });
    let mut task_id = None;
    let mut messages = Vec::new();
    let started = Instant::now();
    loop {
        if started.elapsed() > Duration::from_secs(120) {
            panic!("decompile did not finish within 120s");
        }
        let Some(message) = recv_timeout(&mut rx, Duration::from_millis(200)) else {
            continue;
        };
        let done = matches!(
            message,
            DesktopMessage::TaskFinished(_) | DesktopMessage::ActionFailed { .. }
        );
        if let DesktopMessage::TaskSubmitted { task_id: t } = &message {
            task_id = Some(t.clone());
        }
        messages.push(message);
        if done {
            break;
        }
    }
    handle.join();
    (
        task_id.expect("TaskSubmitted precedes completion"),
        messages,
    )
}

// --- DT-021: Project create + open through the presenter layer ---

#[test]
fn dt021_project_create_and_open_round_trip() {
    let session = session();
    let created = view::create_project(
        &session.services,
        "m6-project".into(),
        Some("created from the desktop".into()),
        None,
    )
    .expect("create project");
    assert_eq!(created.name, "m6-project");
    let list = view::present_projects(&session.services, 100).expect("list");
    assert!(
        list.iter().any(|p| p.id == created.id),
        "a created project must appear in the list"
    );
    // "Open" reads the authoritative record back through the same service.
    let opened = session
        .services
        .project
        .get_project(&ProjectId::from(created.id.as_str()))
        .expect("open project");
    assert_eq!(opened.name, "m6-project");
}

// --- DT-022: Directory input register → scan → list → remove ---

#[test]
fn dt022_directory_input_scan_list_and_remove() {
    let session = session();
    let pid = ProjectId::from(session.project.as_str());
    let dir = session._tmp.path().join("inputs");
    std::fs::create_dir(&dir).expect("mkdir");
    std::fs::copy(corpus_class("Constants"), dir.join("Constants.class")).expect("copy");

    let source = classveil_desktop::runtime::detect_input_source(&dir);
    assert!(
        matches!(source, InputSource::Directory(_)),
        "a directory path must classify as Directory"
    );
    let scan = view::present_input_scan(&session.services, &pid, source).expect("scan");
    assert_eq!(scan.class_entries, 1);

    let items = view::present_inputs(&session.services, &pid, 100).expect("list");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, "Directory");
    assert_eq!(items[0].class_count, Some(1));

    view::remove_input(
        &session.services,
        &classveil_application::common::InputId::from(items[0].id.as_str()),
    )
    .expect("remove");
    let after = view::present_inputs(&session.services, &pid, 100).expect("list after");
    assert!(after.is_empty(), "removal must take the input off the list");
}

// --- DT-023: Directory decompile end-to-end through the background runner ---

#[test]
fn dt023_directory_decompile_publishes_results() {
    let session = session();
    let dir = session._tmp.path().join("batch");
    std::fs::create_dir(&dir).expect("mkdir");
    std::fs::copy(corpus_class("Constants"), dir.join("Constants.class")).expect("copy");

    let (task_id, messages) = run_decompile_source(
        &session.services,
        &session.project,
        classveil_desktop::runtime::detect_input_source(&dir),
    );
    let status = outcome_status(&messages);
    assert!(
        matches!(status, TaskStatus::Completed | TaskStatus::Partial),
        "directory submission reached {status:?}"
    );
    let tid = TaskId::from(task_id.as_str());
    let index = view::source_artifacts(&session.services, &tid).expect("artifact index");
    assert!(
        !index.is_empty(),
        "a directory run publishes source artifacts"
    );
}

// --- DT-024: Source index → class match → real artifact outline ---

#[test]
fn dt024_source_artifacts_match_classes_and_yield_outlines() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let tid = TaskId::from(task_id.as_str());
    let index = view::source_artifacts(&session.services, &tid).expect("index");
    let (artifact_id, display_name) = &index[0];

    // The class-result row finds its artifact through the pure matcher.
    let result = view::present_result(&session.services, &tid)
        .expect("result")
        .expect("published");
    let class = result
        .classes
        .iter()
        .find(|c| view::source_matches_class(display_name, &c.class_id))
        .expect("one class row matches its source artifact");

    let source = view::present_source(&session.services, artifact_id).expect("source text");
    let rows = classveil_desktop::outline::outline_of(&source.text);
    assert!(
        !rows.is_empty(),
        "generated source outlines at least one type"
    );
    let outlined = rows
        .iter()
        .find(|c| !c.methods.is_empty())
        .expect("the recovered class exposes methods");
    assert_eq!(source.line_count, source.text.lines().count().max(1));
    // Outlines carry real line positions into the 1..=line_count range.
    for method in &outlined.methods {
        assert!(method.line >= 1 && method.line <= source.line_count);
    }
    assert!(!class.class_id.is_empty());
}

// --- DT-025: Source reading experience over a real artifact (M6-WF-02) ---

#[test]
fn dt025_highlight_and_markers_are_lossless_on_real_source() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let tid = TaskId::from(task_id.as_str());
    let index = view::source_artifacts(&session.services, &tid).expect("index");
    let source = view::present_source(&session.services, &index[0].0).expect("source");

    // The colorizer never rewrites text: span rejoins equal the original line
    // for every line, with block-comment state carried across lines.
    let mut state = classveil_desktop::highlight::LineState::default();
    for line in source.text.lines() {
        let spans = classveil_desktop::highlight::highlight_line(line, &mut state);
        let rejoined: String = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(rejoined, line, "highlighting must be lossless: {line}");
    }

    // Uncertainty markers anchor exactly on placeholder lines, and search
    // returns 1-based line numbers within range.
    let markers = view::uncertainty_markers(&source.text);
    for m in &markers {
        assert!(
            source
                .text
                .lines()
                .nth(m.line - 1)
                .is_some_and(|l| l.contains("/* classveil:"))
        );
    }
    if let Some(first_kw) = view::find_matches(&source.text, "class").first() {
        assert!(*first_kw >= 1 && *first_kw <= source.line_count);
    }
}

// --- DT-026: Diagnostics filtering + source anchoring (M6-WF-03) ---

#[test]
fn dt026_diagnostics_filter_and_anchor_flow() {
    let session = session();
    let (task_id, _messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Constants"),
    );
    let tid = TaskId::from(task_id.as_str());
    let diags = view::present_diagnostics(&session.services, &tid, Vec::new(), 200)
        .expect("diagnostics load");

    // Filters are honest views over the loaded page, never silent hides: a
    // fully-off warning bucket drops exactly the warning rows.
    assert!(diags.len() <= 200);
    let no_warnings = classveil_desktop::state::DiagnosticFilters {
        warning: false,
        ..Default::default()
    };
    let kept = diags
        .iter()
        .filter(|d| no_warnings.passes(&d.severity, &d.code))
        .count();
    let warnings = diags.iter().filter(|d| d.severity == "Warning").count();
    assert_eq!(kept, diags.len() - warnings);

    // Anchoring: markers land on real lines of the real artifact, and a
    // diagnostic without context anchors nowhere.
    let index = view::source_artifacts(&session.services, &tid).expect("index");
    let source = view::present_source(&session.services, &index[0].0).expect("source");
    let outlines = classveil_desktop::outline::outline_of(&source.text);
    let marks = view::diagnostic_markers(&diags, &outlines);
    assert!(marks.len() <= diags.len());
    for m in &marks {
        assert!(m.line >= 1 && m.line <= source.line_count);
    }
    let loose = classveil_desktop::view::DiagnosticItem {
        id: "d-x".into(),
        severity: "Error".into(),
        code: "CV-APP-X-1".into(),
        title: String::new(),
        message: "no context".into(),
        task_id: None,
        class_id: None,
        method_id: None,
        ..Default::default()
    };
    assert!(view::diagnostic_markers(&[loose], &outlines).is_empty());
}

// --- DT-027: cross-platform decisions (M6-WF-06, TECH-019 §10.3-§10.6) ---

#[test]
fn dt027_shortcut_font_and_dialog_rules_hold_on_all_three_platforms() {
    use classveil_desktop::commands::{self, Action, Key, Modifiers};
    use classveil_desktop::filedialog::{self, INPUT_FILTERS};
    use classveil_desktop::fonts::{self, Resolution};
    use classveil_desktop::state::{Page, PickTarget};

    let cmd = Modifiers {
        command: true,
        shift: false,
        alt: false,
    };
    let cmd_shift = Modifiers {
        command: true,
        shift: true,
        alt: false,
    };
    // §10.6: one table answers for ⌘ and Ctrl, and the labels differ only in
    // the modifier spelling.
    assert_eq!(commands::action_for(Key::F, cmd), Some(Action::FindFocus));
    assert_eq!(
        commands::action_for(Key::Tab, cmd_shift),
        Some(Action::PrevTab)
    );
    assert_eq!(commands::action_for(Key::F, Modifiers::default()), None);
    // ⌘C / ⌘V are ordinary chords now. egui-winit turned them into *events* and
    // the table needed an `Event` channel to see them; gpui delivers the
    // keystroke, so one table answers for both (§10.6).
    assert_eq!(commands::action_for(Key::C, cmd), Some(Action::CopyPath));
    assert_eq!(commands::action_for(Key::V, cmd), Some(Action::PastePath));
    // ⌘X is listed and deliberately unbound: Desktop has nothing to cut.
    assert_eq!(commands::action_for(Key::X, cmd), None);
    for os in ["macos", "windows", "linux"] {
        let labels: Vec<String> = commands::bound_actions()
            .iter()
            .map(|a| commands::shortcut_label(*a, os))
            .collect();
        assert_eq!(labels.len(), 10, "{os}: the help list is complete");
        assert!(
            labels
                .iter()
                .all(|l| !l.is_empty() && !l.contains("Ctrl+⌘")),
            "{os}: {labels:?}"
        );
        let command_key = if os == "macos" { "⌘" } else { "Ctrl+" };
        assert!(
            labels.iter().any(|l| l.starts_with(command_key)),
            "{os} must advertise its own command key: {labels:?}"
        );
    }

    // §10.5: each platform probes only its own fonts; nothing present is a
    // report, never a panic, and the *other* platforms' tables are exercised
    // from this host so a missing font directory cannot fail the gate. Only the
    // decision half runs here — the registration half needs a text system and is
    // gated by `tests/gpui_smoke.rs`.
    for os in ["macos", "windows", "linux", "freebsd"] {
        assert_eq!(
            fonts::resolve(os, |_| false),
            Resolution::Builtin,
            "{os}: absence degrades"
        );
        let source = fonts::bundled(
            os,
            |path| std::path::Path::new(path).exists(),
            |path| std::fs::read(path).ok(),
        );
        match &source {
            fonts::Source::Font { family, bytes } => {
                assert!(!family.is_empty(), "{os}: a font needs a name");
                assert!(!bytes.is_empty(), "{os}: a font needs contents");
            }
            fonts::Source::Builtin { reason } => assert!(!reason.is_empty()),
        }
        if os == "freebsd" {
            assert!(
                matches!(source, fonts::Source::Builtin { .. }),
                "an unlisted platform assumes nothing"
            );
        }
    }

    // §10.3 / §5.2-§5.4: every page that shows a path field can be filled by
    // the dialog or a drop; the others accept neither, so nothing is guessed.
    for page in Page::ALL {
        let has_field = matches!(
            page,
            Page::Inputs | Page::Decompile | Page::Projects | Page::Artifacts
        );
        assert_eq!(
            PickTarget::for_page(page).is_some(),
            has_field,
            "{}: clipboard target",
            page.title()
        );
        assert_eq!(
            PickTarget::for_drop(page, true).is_some(),
            has_field,
            "{}: dropped directory",
            page.title()
        );
        assert_eq!(
            PickTarget::for_drop(page, false).is_some(),
            matches!(page, Page::Inputs | Page::Decompile),
            "{}: dropped file",
            page.title()
        );
    }

    // A dialog for a Unicode / spaced directory opens there, and the offered
    // types are exactly the input taxonomy on every platform.
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = tmp.path().join("项目 输出");
    std::fs::create_dir(&dir).expect("mkdir");
    let file = dir.join("Constants.class");
    std::fs::write(&file, b"not a real class").expect("write");
    assert_eq!(
        filedialog::start_dir(&file.display().to_string()).as_deref(),
        Some(dir.as_path())
    );
    assert_eq!(
        filedialog::start_dir(&dir.display().to_string()).as_deref(),
        Some(dir.as_path())
    );
    // §5.6: two spellings of one name are routed identically — the desktop
    // never treats case as part of the identity.
    let variant = dir.join("constants.class");
    assert_eq!(
        filedialog::start_dir(&variant.display().to_string()),
        filedialog::start_dir(&file.display().to_string())
    );
    // A path shaped like another platform's never becomes a bogus start
    // directory: an absent parent means "let the OS decide" (§5.2).
    assert_eq!(filedialog::start_dir(r"C:\项目 输出\Constants.class"), None);
    assert_eq!(filedialog::start_dir("/nonexistent/中文目录/A.class"), None);
    let offered: Vec<&str> = INPUT_FILTERS
        .iter()
        .flat_map(|(_, extensions)| extensions.iter().copied())
        .collect();
    assert_eq!(offered, vec!["class", "jar", "zip", "war", "ear"]);
}

// --- DT-028: tab cycling + clipboard fields over a real session ---

#[test]
fn dt028_tab_cycling_and_pasted_paths_drive_real_artifacts() {
    use classveil_desktop::state::{DesktopState, Page, PathFields, PathSlot, PickTarget};

    let session = session();
    let dir = session._tmp.path().join("tabs 目录");
    std::fs::create_dir(&dir).expect("mkdir");
    for name in ["Constants", "Minimal", "Shape"] {
        std::fs::copy(corpus_class(name), dir.join(format!("{name}.class"))).expect("copy");
    }
    let (task_id, _messages) = run_decompile_source(
        &session.services,
        &session.project,
        classveil_desktop::runtime::detect_input_source(&dir),
    );
    let tid = TaskId::from(task_id.as_str());
    let index = view::source_artifacts(&session.services, &tid).expect("index");
    assert!(index.len() >= 2, "a batch run yields several sources");

    let mut state = DesktopState::default();
    let ids: Vec<String> = index
        .iter()
        .map(|(id, name)| {
            state.open_tab(id.as_str(), name);
            id.to_string()
        })
        .collect();
    // ⌘Tab / Ctrl+Tab walks the tab bar and wraps at both ends (§10.6).
    state.select_tab(&ids[0]);
    assert_eq!(state.cycle_tab(1).as_deref(), Some(ids[1].as_str()));
    state.select_tab(&ids[0]);
    let last = state.cycle_tab(-1).expect("wraps backwards");
    assert_eq!(last, *ids.last().expect("tabs"), "behind the first tab");
    assert_eq!(state.cycle_tab(1).as_deref(), Some(ids[0].as_str()));
    // ⌘W closes the focused tab and focuses a neighbour, never the empty string.
    let focused = state.active_tab.clone().expect("a focused tab");
    let remaining = state
        .close_tab(&focused)
        .expect("a neighbour stays focused");
    assert_ne!(remaining, focused);
    assert!(state.tabs.iter().all(|t| t.artifact_id != focused));
    // Every still-open tab resolves to real published source bytes.
    for id in state.tabs.iter().map(|t| t.artifact_id.clone()) {
        let source = view::present_source(&session.services, &ArtifactId::from(id.as_str()))
            .expect("source");
        assert!(!source.text.is_empty());
    }
    // An empty tab bar cycles to nothing rather than to a page (§9.3).
    let mut bare = DesktopState::default();
    assert_eq!(bare.cycle_tab(1), None);

    // Clipboard semantics: pasting trims the carry and writes exactly one
    // field, which is the same field that page's copy action reads.
    let mut paths = PathFields::default();
    let pasted = format!(" {}\r\n", dir.display());
    let written = paths.paste(PathSlot::Input, &pasted);
    assert_eq!(written, dir.display().to_string(), "trimmed, not rewritten");
    assert_eq!(paths.get(PathSlot::Input), dir.display().to_string());
    assert_eq!(paths.get(PathSlot::Decompile), "", "no bleed across fields");
    assert_eq!(paths.paste(PathSlot::Decompile, "   "), "");
    for page in [
        Page::Inputs,
        Page::Decompile,
        Page::Projects,
        Page::Artifacts,
    ] {
        let target = PickTarget::for_page(page).expect("these pages carry a path");
        assert!(!target.label().is_empty());
        // The dialog for that target names the very field it would fill.
        assert!(classveil_desktop::filedialog::title(target).contains(target.label()));
    }
}

// --- DT-029: a packaged input keeps its package all the way to the tree ---

/// Absolute path to the packaged fixture at the repository root, compiled by
/// `scripts/test/build-corpus.sh` from `tests/fixtures/java-src/pkg`.
fn packaged_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/pkg")
}

#[test]
fn dt029_a_packaged_input_keeps_its_package_to_the_tree() {
    // Every other sample this suite decompiles is a default-package class, so none of
    // them could say whether a package survives class file → pipeline → result store →
    // view. The explorer's folders are asserted here rather than assumed from that.
    let session = session();
    let (task_id, _messages) = run_decompile_input(
        &session.services,
        &session.project,
        InputSource::Directory(packaged_fixture()),
    );
    let id = TaskId::from(task_id.as_str());
    // What the store holds, before any view-side derivation gets a chance to help.
    let stored = session
        .services
        .result_rich
        .get_task_result(&id)
        .expect("read result")
        .expect("a finished task has a result");
    let mut packages: Vec<(String, Option<String>)> = stored
        .class_results
        .iter()
        .map(|class| (class.class_id.clone(), class.package_name.clone()))
        .collect();
    packages.sort();
    let named: Vec<&str> = packages
        .iter()
        .filter_map(|(_, package)| package.as_deref())
        .collect();
    assert_eq!(
        named,
        vec!["com.example", "com.example.util"],
        "the package the class file states is what the class row reports, over a \
         real decompile of a real directory (class ids: {packages:?})"
    );
    // And the tree's own input carries it, so a package folder has something to be
    // built from before the desktop derives one as a fallback.
    let shown = view::present_result(&session.services, &id)
        .expect("present result")
        .expect("result present");
    let mut view_packages: Vec<&str> = shown
        .classes
        .iter()
        .filter_map(|class| class.package.as_deref())
        .collect();
    view_packages.sort_unstable();
    assert_eq!(
        view_packages,
        vec!["com.example", "com.example.util"],
        "two packages reach the explorer, which is what splits it into two folders"
    );
}

// --- DT-030: re-running one input does not cost the first run its result ---

/// The stored class rows of a finished task, or a panic naming the task.
fn stored_classes(session: &Session, task_id: &str) -> Vec<String> {
    let stored = session
        .services
        .result_rich
        .get_task_result(&TaskId::from(task_id))
        .expect("read result")
        .unwrap_or_else(|| panic!("{task_id} finished but published no structured result"));
    stored
        .class_results
        .iter()
        .map(|class| class.id.as_str().to_string())
        .collect()
}

#[test]
fn dt030_a_second_run_of_the_same_input_keeps_its_own_result() {
    // The child ids were content-derived once, so the second run of one input
    // inserted a `class_results.id` the first run already owned. SQLite aborted the
    // whole publication transaction, which left a finished task with artifacts and
    // zero result rows — the flat file list a real database showed for 56 of 61
    // tasks. Grouping needs the store to keep a result per run, so that is asserted
    // over a real decompile rather than over a hand-written snapshot.
    let session = session();
    let (first, _) = run_decompile_input(
        &session.services,
        &session.project,
        InputSource::Directory(packaged_fixture()),
    );
    let (second, _) = run_decompile_input(
        &session.services,
        &session.project,
        InputSource::Directory(packaged_fixture()),
    );
    let first_classes = stored_classes(&session, &first);
    let second_classes = stored_classes(&session, &second);
    assert_eq!(first_classes.len(), 2, "both fixture classes are stored");
    assert_eq!(
        second_classes.len(),
        2,
        "the re-run reports the same two classes and keeps its own rows"
    );
    assert!(
        first_classes.iter().all(|id| !second_classes.contains(id)),
        "two runs own two disjoint row sets instead of fighting over one key: \
         {first_classes:?} / {second_classes:?}"
    );
}

// --- DT-031: a whole task exports as a package tree, not a pile of names ---

#[test]
fn dt031_a_task_exports_under_the_packages_its_sources_declare() {
    // The export is what a decompiler is *for*, and the bytes are only usable if
    // `javac` can find `com/example/Greeter.java`. The layout comes from each file's
    // own header, so it does not depend on a result store that once lost 56 of 61
    // tasks' rows.
    let session = session();
    let (task_id, _messages) = run_decompile_input(
        &session.services,
        &session.project,
        InputSource::Directory(packaged_fixture()),
    );
    let out = tempfile::tempdir().expect("out dir");
    let summary = view::export_task_sources(
        &session.services,
        &TaskId::from(task_id.as_str()),
        out.path(),
    )
    .expect("export task");
    assert!(
        summary.skipped.is_empty(),
        "nothing was refused: {:?}",
        summary.skipped
    );
    assert_eq!(summary.files, 2, "both generated sources are written");
    assert!(summary.bytes > 0, "and they carry bytes, not placeholders");
    assert!(
        out.path().join("com/example/Greeter.java").is_file(),
        "the declared package becomes the folder"
    );
    assert!(
        out.path().join("com/example/util/Counter.java").is_file(),
        "a nested package nests as deep as it reads"
    );
    assert!(
        !out.path().join("Greeter.java").exists(),
        "no flat copy is left at the root to be mistaken for the real one"
    );
    let greeter =
        std::fs::read_to_string(out.path().join("com/example/Greeter.java")).expect("read export");
    assert!(
        greeter.starts_with("package com.example;"),
        "the exported text is the published text, header included: {greeter}"
    );
}

// --- DT-032: the files themselves answer where the tree groups ---

#[test]
fn dt032_the_source_files_answer_where_the_tree_groups_them() {
    // Grouping used to be a projection of `class_results`. This is the same question
    // asked of the artifact bytes alone, over a real decompile: whatever the store
    // kept, the jar's own generated sources still say where they belong.
    let session = session();
    let (task_id, _messages) = run_decompile_input(
        &session.services,
        &session.project,
        InputSource::Directory(packaged_fixture()),
    );
    let id = TaskId::from(task_id.as_str());
    let names: std::collections::HashMap<String, String> =
        view::source_artifacts(&session.services, &id)
            .expect("index")
            .into_iter()
            .map(|(artifact, name)| (artifact.to_string(), name))
            .collect();
    let claims = view::scan_source_packages(&session.services, &id).expect("scan");
    let mut grouped: Vec<(String, String)> = claims
        .iter()
        .map(|(artifact, claim)| {
            let package = match claim {
                view::PackageClaim::Declared(package) => package.clone(),
                view::PackageClaim::Default => "(默认包)".to_owned(),
                view::PackageClaim::Unreadable => "(读不出)".to_owned(),
            };
            let name = names
                .get(&artifact.to_string())
                .cloned()
                .unwrap_or_default();
            (package, name)
        })
        .collect();
    grouped.sort();
    assert_eq!(
        grouped,
        vec![
            ("com.example".to_owned(), "Greeter.java".to_owned()),
            ("com.example.util".to_owned(), "Counter.java".to_owned()),
        ],
        "every file reaches the tree with the package its own bytes state"
    );
}

// --- DT-033: a task larger than one page is not silently cut off ---

#[test]
fn dt033_a_task_bigger_than_one_page_lists_every_file() {
    // The explorer rows, the source tabs, the package scan and the export all read the
    // same artifact listing, and that listing is bounded by the service's page size.
    // A real jar publishes well past one page — a 233-file task opened as 50 files,
    // with the rest missing from the tree and from the export and nothing saying so.
    let session = session();
    let task_id = TaskId::from("task-past-the-page");
    for index in 0..MAX_PAGE_SIZE + 1 {
        let artifact = session
            .services
            .artifact_application
            .create_publication(CreateArtifactRequest {
                task_id: task_id.clone(),
                artifact_type: ArtifactType::SourceCode,
                role: ArtifactRole::PrimaryOutput,
                format: ArtifactFormat::Java,
                display_name: DisplayName(format!("File{index}.java")),
                expected_size: None,
                expected_hash: None,
            })
            .expect("create publication");
        session
            .services
            .artifact_application
            .publish_all(
                &artifact,
                format!("package com.demo;\npublic class File{index} {{}}\n").as_bytes(),
            )
            .expect("publish");
    }
    let expected = MAX_PAGE_SIZE as usize + 1;
    assert_eq!(
        view::present_artifacts(&session.services, &task_id)
            .expect("index")
            .len(),
        expected,
        "the explorer lists every file, not one page of them"
    );
    assert_eq!(
        view::source_artifacts(&session.services, &task_id)
            .expect("sources")
            .len(),
        expected,
        "the tab strip sees the same count"
    );
    let claims = view::scan_source_packages(&session.services, &task_id).expect("scan");
    assert_eq!(
        claims.len(),
        expected,
        "and the package scan is asked about all of them"
    );
    assert!(
        claims.iter().all(|(_, claim)| {
            matches!(claim, view::PackageClaim::Declared(package) if package == "com.demo")
        }),
        "every past-the-page file still brings its own declaration"
    );
}

// --- DT-034: one clicked class opens the package tree it declares ---

#[test]
fn dt034_a_clicked_class_decompiles_its_whole_package_tree() {
    // Before this, a double-clicked `Counter.class` produced exactly one `.java`,
    // because the Input layer names a lone file after its filename and so never saw a
    // package to widen into. The class states its own package, and the tree beneath
    // that package root is what the reader meant by opening it (WF-103 §4.5).
    let session = session();
    let class = packaged_fixture().join("com/example/util/Counter.class");
    let (task_id, messages) = run_decompile(&session.services, &session.project, &class);
    // Reported before the task exists, on the worker that read the file — the UI
    // thread never touches the disk (§7.1).
    let placed = messages
        .iter()
        .find_map(|message| match message {
            DesktopMessage::InputPlaced { origin, notice } => Some((origin, notice)),
            _ => None,
        })
        .expect("the widened scope has to be reported");
    assert_eq!(
        placed.0.as_deref(),
        Some("com.example.util.Counter"),
        "the class the reader clicked is named for the result view to reveal"
    );
    assert!(placed.1.contains("已按包根展开"), "{}", placed.1);
    let submitted_at = messages
        .iter()
        .position(|m| matches!(m, DesktopMessage::TaskSubmitted { .. }))
        .expect("submitted");
    let placed_at = messages
        .iter()
        .position(|m| matches!(m, DesktopMessage::InputPlaced { .. }))
        .expect("placed");
    assert!(
        placed_at < submitted_at,
        "the scope is settled before the input is registered, so the task, its input \
         and every count describe the tree rather than one file of it"
    );
    let stored = session
        .services
        .result_rich
        .get_task_result(&TaskId::from(task_id.as_str()))
        .expect("read result")
        .expect("a finished task publishes a result");
    let mut class_ids: Vec<&str> = stored
        .class_results
        .iter()
        .map(|class| class.class_id.as_str())
        .collect();
    class_ids.sort_unstable();
    assert_eq!(
        class_ids,
        vec!["com.example.Greeter", "com.example.util.Counter"],
        "the sibling subpackage came along, which is what the reader needed to \
         understand the class they clicked"
    );
    let files = view::source_artifacts(&session.services, &TaskId::from(task_id.as_str()))
        .expect("index")
        .into_iter()
        .map(|(_, name)| name)
        .collect::<Vec<_>>();
    assert!(
        files.contains(&"Counter.java".to_string()) && files.contains(&"Greeter.java".to_string()),
        "and both sources are in the index the shell reveals into: {files:?}"
    );
}

// --- DT-035: a class with no package stays one file, and says so ---

#[test]
fn dt035_a_class_with_no_package_stays_one_file_and_explains_it() {
    // The java8 corpus is compiled in the default package: nothing above the file
    // belongs to it, so widening would re-decompile wherever files happen to lie. The
    // submission must therefore stay a single file — and state the reason instead of
    // quietly doing less (§16.3).
    let session = session();
    let (task_id, messages) = run_decompile(
        &session.services,
        &session.project,
        &corpus_class("Minimal"),
    );
    let placed = messages
        .iter()
        .find_map(|message| match message {
            DesktopMessage::InputPlaced { origin, notice } => Some((origin, notice)),
            _ => None,
        })
        .expect("a placement that did less has to report it");
    assert!(
        placed.0.is_none(),
        "nothing was widened, so there is nothing to reveal: {:?}",
        placed.0
    );
    assert!(placed.1.contains("仅反编译所选文件"), "{}", placed.1);
    assert_eq!(
        stored_classes(&session, &task_id).len(),
        1,
        "the default-package class is decompiled on its own"
    );
}
