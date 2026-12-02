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
use classveil_application::pipeline_engine::{
    ClassPlacement, ClassPlacementReason, placement_of_class_file,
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
    // 0. Settle what the chosen path is opened as, before anything is registered. A
    //    lone class file is widened to the package tree it declares, so that the
    //    input, the task and every count reported afterwards describe the tree the
    //    reader meant rather than one file of it (§5.3, WF-103 §4.5).
    let (source, placement) = place_input(spec.source);
    if let Some(message) = placement {
        let _ = sender.unbounded_send(message);
    }

    // 1. Register + validate the input so it reaches Ready (§5.4, DT-005).
    let input = services.input.register_input(RegisterInputRequest {
        project_id: project_id.clone(),
        source,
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

/// How many class files the worker will accept when it widens one chosen class to
/// its package tree.
///
/// The number is a scope guard, not a performance tuning: past a couple of thousand
/// types the reader stopped asking for "this class and its package" and is now
/// re-analysing a whole application, which is what the directory field is for. The
/// walk is bounded while counting, so a huge tree costs the limit's worth of
/// directory reads rather than an unbounded scan (§5.3).
pub const MAX_TREE_CLASSES: usize = 2_000;

/// Decides what a chosen path is finally opened as, beside
/// [`detect_input_source`]'s shape rule.
///
/// A class file is half a compilation: its `Outer$Inner.class` siblings lie beside
/// it and the types it collaborates with live in the subpackage directories under
/// it. So "open this class" is answered by the package root the file *declares* —
/// read out of its own constant pool, because the Input layer names a lone file
/// after its filename and no path fact says which package it belongs to
/// (JRX-M5-WF-103 §4.5: content wins over the shape). When the file declares no
/// tree, or the tree is too wide, the chosen file is submitted alone and the
/// message says why instead of quietly doing less (§16.3).
///
/// This runs on the worker: it reads a file and walks directories, neither of which
/// the UI thread may do (§7.1).
#[must_use]
pub fn place_input(source: InputSource) -> (InputSource, Option<DesktopMessage>) {
    // Only a lone class file has a tree to be widened into: a directory was chosen
    // whole, and an archive already carries every package inside it.
    let InputSource::ClassFile(path) = source else {
        return (source, None);
    };
    match placement_of_class_file(&path, MAX_TREE_CLASSES) {
        ClassPlacement::Tree {
            root,
            package,
            class_id,
            class_count,
        } => {
            let notice = format!(
                "已按包根展开：{}（{}，{} 个 class）",
                root.display(),
                package,
                class_count
            );
            let placed = DesktopMessage::InputPlaced {
                origin: Some(class_id),
                notice,
            };
            (InputSource::Directory(root), Some(placed))
        }
        ClassPlacement::Single(reason) => {
            let placed = DesktopMessage::InputPlaced {
                origin: None,
                notice: format!("仅反编译所选文件：{}", single_reason(reason)),
            };
            (InputSource::ClassFile(path), Some(placed))
        }
    }
}

/// The reader-facing reason behind a `Single` placement, in the words the rail has
/// room for (§9.1). Each variant is a fact the placement step established, so none
/// of these sentences is a guess.
fn single_reason(reason: ClassPlacementReason) -> &'static str {
    match reason {
        ClassPlacementReason::DefaultPackage => "该类不属于任何包",
        ClassPlacementReason::PathMismatch => "上级目录与它声明的包名不符，它已被移出包结构",
        ClassPlacementReason::Unreadable => "读不出它声明的类名",
        ClassPlacementReason::TooLarge => "包内 class 文件超过上限，整目录反编译请改用目录输入",
        ClassPlacementReason::FileSystemRoot => "包根已顶到磁盘或文件系统根目录",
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
    use std::path::PathBuf;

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

    /// Absolute path to the repository test corpus, the same fixture
    /// `tests/desktop_integration.rs` drives a whole task against.
    fn corpus() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus")
    }

    #[test]
    fn a_packaged_class_is_widened_to_its_declared_package_root() {
        // Counter.class declares com.example.util.Counter, so the submission becomes
        // the directory above `com` and the scanner walks every subpackage beside it.
        let class = corpus().join("pkg/com/example/util/Counter.class");
        let (source, message) = place_input(InputSource::ClassFile(class));
        let InputSource::Directory(root) = source else {
            panic!("a packaged class must widen to a directory input");
        };
        assert_eq!(root.file_name().and_then(|n| n.to_str()), Some("pkg"));
        let Some(DesktopMessage::InputPlaced { origin, notice }) = message else {
            panic!("the widened scope has to be reported");
        };
        // The class the reader actually clicked, carried so the result can reveal it.
        assert_eq!(origin.as_deref(), Some("com.example.util.Counter"));
        assert!(
            notice.contains("已按包根展开")
                && notice.contains("com.example.util")
                && notice.contains("2 个 class"),
            "{notice}"
        );
    }

    #[test]
    fn a_class_with_no_package_is_left_a_single_file_and_says_so() {
        // The java8 corpus is compiled in the default package: there is no tree to
        // widen into, and the rail must state that rather than stay quiet (§16.3).
        let class = corpus().join("java8/Shape.class");
        let (source, message) = place_input(InputSource::ClassFile(class.clone()));
        assert_eq!(source, InputSource::ClassFile(class));
        let Some(DesktopMessage::InputPlaced { origin, notice }) = message else {
            panic!("a placement that did less has to explain itself");
        };
        assert_eq!(origin, None);
        assert!(notice.starts_with("仅反编译所选文件："), "{notice}");
        assert!(notice.contains("不属于任何包"), "{notice}");
    }

    #[test]
    fn a_wider_choice_than_one_class_is_left_alone() {
        // A directory was chosen whole and an archive carries its own packages, so
        // neither has a tree to be inferred and neither gets a notice.
        let dir = corpus().join("pkg");
        let (placed, message) = place_input(InputSource::Directory(dir.clone()));
        assert_eq!(placed, InputSource::Directory(dir));
        assert_eq!(message, None);
        let jar = PathBuf::from("/x/y.jar");
        let (placed, message) = place_input(InputSource::Archive(jar.clone()));
        assert_eq!(placed, InputSource::Archive(jar));
        assert_eq!(message, None);
    }
}
