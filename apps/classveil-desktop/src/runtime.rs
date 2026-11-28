//! Background execution for long-running work (JRX-M5-WF-110 §7).
//!
//! A decompile never runs on the UI thread (§1.2, §7.1, DT-018): [`TaskRunner`]
//! moves input registration, submission, polling and result read onto a worker
//! thread and reports back *only* through [`DesktopMessage`]s on a channel the
//! UI consumes each frame (§7.2). The worker drives the pipeline exclusively
//! through the shared Application Services — the same code path the CLI uses
//! (DT-020) — and never fabricates progress: real counts are forwarded, absent
//! ones stay `None` (§7.4, DT-006).

use futures::channel::mpsc::UnboundedSender;
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use classveil_application::assembly::ApplicationServices;
use classveil_application::common::{ProjectId, TaskId, TaskStatus};
use classveil_application::dto::{
    DecompileOptions, DecompileRequest, InputSource, RegisterInputRequest,
};

use crate::message::{CompletedSummary, DesktopMessage, TaskOutcome};
use crate::view::ViewError;

/// Everything the worker needs to run one decompile end-to-end (§5.4).
#[derive(Debug, Clone)]
pub struct DecompileSpec {
    /// Target project id text.
    pub project_id: String,
    /// Input source to register, validate and decompile.
    pub source: InputSource,
    /// Options snapshot for the task.
    pub options: DecompileOptions,
}

/// A handle to an in-flight background decompile. The task id is delivered to
/// the UI through a [`DesktopMessage::TaskSubmitted`], never synchronously, so
/// the submitting (UI) thread is never blocked on SQLite or submission (§7.1).
pub struct DecompileHandle {
    join: JoinHandle<()>,
}

impl DecompileHandle {
    /// Whether the worker thread has finished.
    pub fn is_finished(&self) -> bool {
        self.join.is_finished()
    }

    /// Blocks until the worker completes. Callers on the UI thread should not
    /// use this; it exists for deterministic tests and shutdown draining.
    pub fn join(self) {
        let _ = self.join.join();
    }
}

/// Runs decompiles on background threads and publishes messages to the UI
/// (§7.2). Cheap to clone-share: it holds only `Arc`/`Sender` handles.
pub struct TaskRunner {
    services: Arc<ApplicationServices>,
    sender: UnboundedSender<DesktopMessage>,
}

impl TaskRunner {
    /// Binds a runner to the shared services and the UI message channel.
    pub fn new(
        services: Arc<ApplicationServices>,
        sender: UnboundedSender<DesktopMessage>,
    ) -> Self {
        Self { services, sender }
    }

    /// Spawns a worker that registers, validates, submits and follows one
    /// decompile, returning immediately (§7.1, DT-018).
    pub fn submit_decompile(&self, spec: DecompileSpec) -> DecompileHandle {
        let services = Arc::clone(&self.services);
        let sender = self.sender.clone();
        let join = std::thread::spawn(move || run(services, sender, spec));
        DecompileHandle { join }
    }
}

/// The worker body. Every failure becomes an [`DesktopMessage::ActionFailed`]
/// with a shared user-facing message, so no error is silently swallowed (§9.1).
fn run(
    services: Arc<ApplicationServices>,
    sender: UnboundedSender<DesktopMessage>,
    spec: DecompileSpec,
) {
    let project_id = ProjectId::from(spec.project_id.as_str());
    match drive(&services, &sender, &project_id, spec) {
        Ok(()) => {}
        Err(error) => {
            let _ = sender.unbounded_send(DesktopMessage::ActionFailed {
                message: error.display(),
            });
        }
    }
}

fn drive(
    services: &Arc<ApplicationServices>,
    sender: &UnboundedSender<DesktopMessage>,
    project_id: &ProjectId,
    spec: DecompileSpec,
) -> Result<(), ViewError> {
    // 1. Register + validate the input so it reaches Ready (§5.4, DT-005).
    let input = services.input.register_input(RegisterInputRequest {
        project_id: project_id.clone(),
        source: spec.source,
        options: Default::default(),
    })?;
    services.input.validate_input(&input.id)?;

    // 2. Submit; the shared Task Runtime drives the pipeline.
    let submission = services.decompile.submit_decompile(DecompileRequest {
        project_id: project_id.clone(),
        input_id: input.id.clone(),
        options: spec.options,
    })?;
    let task_id = submission.task_id;
    let _ = sender.unbounded_send(DesktopMessage::TaskSubmitted {
        task_id: task_id.to_string(),
    });

    // 3. Follow real progress events until the task is terminal (§7.4).
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut last_reported: Option<(Option<String>, Option<u64>, Option<u64>)> = None;
    let final_task = loop {
        let task = services.task.get_task(&TaskId::from(task_id.as_str()))?;
        let snapshot = (
            task.progress.current_stage.clone(),
            task.progress.completed_units,
            task.progress.total_units,
        );
        if (snapshot.0.is_some() || snapshot.1.is_some() || snapshot.2.is_some())
            && Some(&snapshot) != last_reported.as_ref()
        {
            last_reported = Some(snapshot.clone());
            let _ = sender.unbounded_send(DesktopMessage::TaskProgress {
                task_id: task_id.to_string(),
                stage: snapshot.0,
                completed: snapshot.1,
                total: snapshot.2,
            });
        }
        if task.status.is_terminal() {
            break task;
        }
        if Instant::now() >= deadline {
            let _ = sender.unbounded_send(DesktopMessage::ActionFailed {
                message: ViewError::new("CV-APP-OPS-003", "task did not finish in time").display(),
            });
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    // 4. Read the authoritative result summary and finish (§5.6).
    let result = services.result.get_result_for_task(&task_id)?;
    let summary = result.as_ref().map(|r| CompletedSummary {
        total: r.class_count,
        successful: r.successful_class_count,
        partial: r.partial_class_count,
        failed: r.failed_class_count,
    });
    let _ = sender.unbounded_send(DesktopMessage::TaskFinished(TaskOutcome {
        task_id: task_id.to_string(),
        status: final_task.status,
        summary,
    }));
    Ok(())
}

/// Classifies a user-chosen path into an [`InputSource`] (M6-WF-01): a
/// directory is a Directory, archive extensions (jar/zip/war/ear, case
/// insensitive) are Archives, everything else is treated as a single class
/// file and validated by the Input Service — the desktop never guesses
/// business semantics (§5.3, mirrors the CLI/WF-103 detection).
#[must_use]
pub fn detect_input_source(path: &Path) -> InputSource {
    if path.is_dir() {
        return InputSource::Directory(path.to_path_buf());
    }
    let archive = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "jar" | "zip" | "war" | "ear"
            )
        });
    if archive {
        InputSource::Archive(path.to_path_buf())
    } else {
        InputSource::ClassFile(path.to_path_buf())
    }
}

/// Requests cancellation through the Task Service, forwarding the accepted
/// state so the UI can distinguish "requested" from "completed" (§5.5, DT-007).
pub fn request_cancellation(
    services: &ApplicationServices,
    task_id: &TaskId,
) -> Result<TaskStatus, ViewError> {
    let dto = services.task.cancel_task(task_id)?;
    Ok(dto.status)
}

#[cfg(test)]
mod tests {
    use super::*;

    // These tests exercise the *message plumbing and non-fabrication rules*
    // without a full engine run; DT-005/006/018 (real submission) live in
    // `tests/desktop_integration.rs` against the shared services.

    #[test]
    fn path_detection_matches_the_input_taxonomy() {
        // Directory vs archive vs single class (case-insensitive extension).
        let dir = std::env::temp_dir();
        assert!(matches!(
            detect_input_source(&dir),
            InputSource::Directory(_)
        ));
        assert!(matches!(
            detect_input_source(Path::new("/x/y.jar")),
            InputSource::Archive(_)
        ));
        assert!(matches!(
            detect_input_source(Path::new("/x/Y.ZIP")),
            InputSource::Archive(_)
        ));
        assert!(matches!(
            detect_input_source(Path::new("/x/Y.class")),
            InputSource::ClassFile(_)
        ));
        assert!(matches!(
            detect_input_source(Path::new("/x/noextension")),
            InputSource::ClassFile(_)
        ));
    }

    #[test]
    fn terminal_status_set_matches_runtime_expectation() {
        // The worker stops polling only on terminal states.
        assert!(TaskStatus::Completed.is_terminal());
        assert!(TaskStatus::Partial.is_terminal());
        assert!(TaskStatus::Failed.is_terminal());
        assert!(TaskStatus::Cancelled.is_terminal());
        assert!(!TaskStatus::Running.is_terminal());
        assert!(!TaskStatus::Cancelling.is_terminal());
    }
}
