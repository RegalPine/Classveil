//! The async message model delivered from background work to the UI thread
//! (JRX-M5-WF-110 §7.2).
//!
//! Long-running work (a decompile) never runs on the UI thread (§1.2, §15.2).
//! The [`crate::runtime`] executes it on a worker and reports back exclusively
//! through these messages, which the app folds into its [`crate::state`].
//! Progress fields are `Option` and are only ever populated from real runtime
//! events — the desktop never estimates or interpolates them (§7.4, DT-006).

use classveil_application::common::TaskStatus;

/// A single summary of a finished decompile, for the result/dashboard pages.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletedSummary {
    /// Total classes considered.
    pub total: u64,
    /// Classes recovered completely.
    pub successful: u64,
    /// Classes recovered partially.
    pub partial: u64,
    /// Classes that failed.
    pub failed: u64,
}

/// The terminal state of a task as observed by the UI thread.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskOutcome {
    /// Task the outcome belongs to.
    pub task_id: String,
    /// Final lifecycle status.
    pub status: TaskStatus,
    /// Result summary, present for a successful/partial completion.
    pub summary: Option<CompletedSummary>,
}

/// A message produced by background work and consumed on the UI thread (§7.2).
#[derive(Debug, Clone, PartialEq)]
pub enum DesktopMessage {
    /// A task was accepted and is now queued/running.
    TaskSubmitted { task_id: String },
    /// A real progress event from the task runtime (§7.4).
    TaskProgress {
        task_id: String,
        stage: Option<String>,
        completed: Option<u64>,
        total: Option<u64>,
    },
    /// A task reached a terminal state, with its result when available.
    TaskFinished(TaskOutcome),
    /// A background action failed with a user-facing message (§9.1).
    ActionFailed { message: String },
    /// What the chosen path was finally opened as, reported while the task is
    /// still starting (§5.3).
    ///
    /// A single class file may be widened to the package tree it declares itself a
    /// member of, and widening is a decision made on the worker — the UI thread
    /// cannot read the file to find out (§7.1). The message carries both halves of
    /// what the reader needs: the sentence explaining the submitted scope, and the
    /// class they actually chose so the result view can reveal its source instead
    /// of leaving them to hunt for it.
    InputPlaced {
        /// The chosen class's declared name, when a class file was widened to its
        /// package tree. `None` when nothing was widened, so the normal flow is
        /// left to its own default of opening the first file.
        origin: Option<String>,
        /// The explanation to show, phrased by the worker that measured the tree.
        notice: String,
    },
}

impl DesktopMessage {
    /// The task id a message refers to, when it is task-scoped.
    pub fn task_id(&self) -> Option<&str> {
        match self {
            Self::TaskSubmitted { task_id }
            | Self::TaskProgress { task_id, .. }
            | Self::TaskFinished(TaskOutcome { task_id, .. }) => Some(task_id),
            Self::ActionFailed { .. } | Self::InputPlaced { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_scoped_messages_expose_their_id() {
        let submitted = DesktopMessage::TaskSubmitted {
            task_id: "task-1".into(),
        };
        assert_eq!(submitted.task_id(), Some("task-1"));
        let failed = DesktopMessage::ActionFailed {
            message: "nope".into(),
        };
        assert_eq!(failed.task_id(), None);
    }

    #[test]
    fn placement_is_not_task_scoped_but_keeps_its_origin() {
        // The worker reports the widened scope before a task id exists, so the
        // message must not be mistaken for one that follows a task.
        let placed = DesktopMessage::InputPlaced {
            origin: Some("com.example.util.Counter".into()),
            notice: "已按包根展开".into(),
        };
        assert_eq!(placed.task_id(), None);
        match placed {
            DesktopMessage::InputPlaced { origin, notice } => {
                assert_eq!(origin.as_deref(), Some("com.example.util.Counter"));
                assert!(!notice.is_empty());
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn progress_keeps_unknown_counts_as_none() {
        // §7.4: an event without real counts must not invent any.
        let msg = DesktopMessage::TaskProgress {
            task_id: "task-1".into(),
            stage: Some("analyzing".into()),
            completed: None,
            total: None,
        };
        match msg {
            DesktopMessage::TaskProgress {
                completed, total, ..
            } => {
                assert!(completed.is_none() && total.is_none());
            }
            _ => unreachable!(),
        }
    }
}
