//! Task domain model and state machine (JRX-M5-WF-105 §3, §4, §5, §13, §15,
//! §16, §17).
//!
//! This module is the *domain* half of task management: the task type, the
//! legal status transitions, the configuration snapshot, retry policy, progress
//! phases, history events and crash-recovery decisions. It is pure and
//! dependency-free (time is the application [`Timestamp`], not chrono), so the
//! rules are unit-testable in isolation and shared by CLI and Desktop (§2.1).
//!
//! Persistence (SQLite `tasks`/`task_events`/`task_dispatches`), scheduling,
//! dispatch and the cancellation registry live in Infrastructure; they consult
//! these rules but never redefine them (§4.4: transitions go through one domain
//! method, services may not overwrite status arbitrarily).

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::common::{TaskId, TaskStatus, Timestamp};
use crate::dto::DecompileOptions;

/// Business classification of a task (§3.2); it never selects an engine
/// algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskType {
    /// A single `.class` file.
    DecompileClass,
    /// A `.jar`/`.zip` archive.
    DecompileArchive,
    /// A directory of class files.
    DecompileDirectory,
    /// Several independent inputs in one submission.
    BatchDecompile,
}

/// Scheduling priority (§5.3); V1 offers a finite set only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TaskPriority {
    /// Background work.
    Low,
    /// Default.
    #[default]
    Normal,
    /// User-foreground work.
    High,
}

/// Whether an error may be retried (§16.2, §16.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskErrorClass {
    /// Transient (filesystem, SQLite lock, runtime unavailable, publish race).
    Retryable,
    /// Permanent (invalid input, unsupported, engine hard error, user cancel).
    Permanent,
}

/// Retry policy with a bounded, exponential backoff (§16.1, §16.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Maximum attempts, including the first (0/1 disables retry).
    pub max_attempts: u32,
    /// Delay before the first retry.
    pub initial_delay: Duration,
    /// Upper bound on any single delay.
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            initial_delay: Duration::from_millis(200),
            max_delay: Duration::from_secs(5),
        }
    }
}

impl RetryPolicy {
    /// A policy that never retries.
    pub const fn never() -> Self {
        Self {
            max_attempts: 1,
            initial_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        }
    }

    /// Whether another attempt is allowed after `attempts_so_far` for an error
    /// of `class` (§16.4: never retry permanent errors, never retry unbounded).
    pub fn should_retry(&self, attempts_so_far: u32, class: TaskErrorClass) -> bool {
        class == TaskErrorClass::Retryable && attempts_so_far < self.max_attempts
    }

    /// The delay before retry number `retry_index` (1-based), capped (§16.1).
    pub fn delay_for(&self, retry_index: u32) -> Duration {
        if retry_index == 0 {
            return Duration::ZERO;
        }
        // Exponential backoff, saturating to avoid overflow on a large index.
        let shift = retry_index.saturating_sub(1).min(63);
        let factor = 1u64
            .checked_shl(shift)
            .unwrap_or(u64::MAX)
            .min(u32::MAX as u64) as u32;
        let delay = self.initial_delay.saturating_mul(factor);
        if delay > self.max_delay {
            self.max_delay
        } else {
            delay
        }
    }
}

/// Resource budget for one task (JRX-M5-WF-104 §13.2, snapshotted per §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceBudget {
    /// Maximum concurrently processed classes.
    pub max_parallel_classes: usize,
    /// Maximum concurrently processed methods.
    pub max_parallel_methods: usize,
    /// Maximum accepted input size in bytes.
    pub max_input_bytes: u64,
    /// Maximum produced artifact size in bytes.
    pub max_artifact_bytes: u64,
    /// Wall-clock bound for the whole task.
    pub max_execution_time: Duration,
    /// Temporary storage bound in bytes.
    pub max_temporary_storage_bytes: u64,
}

impl Default for ResourceBudget {
    fn default() -> Self {
        Self {
            max_parallel_classes: 4,
            max_parallel_methods: 4,
            max_input_bytes: 2 * 1024 * 1024 * 1024,
            max_artifact_bytes: 2 * 1024 * 1024 * 1024,
            max_execution_time: Duration::from_secs(600),
            max_temporary_storage_bytes: 4 * 1024 * 1024 * 1024,
        }
    }
}

/// Per-task execution policy (§5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskExecutionPolicy {
    /// Scheduling priority.
    pub priority: TaskPriority,
    /// Class concurrency for this task.
    pub max_parallel_classes: usize,
    /// Method concurrency for this task.
    pub max_parallel_methods: usize,
    /// Retry behaviour.
    pub retry_policy: RetryPolicy,
}

impl Default for TaskExecutionPolicy {
    fn default() -> Self {
        Self {
            priority: TaskPriority::default(),
            max_parallel_classes: 4,
            max_parallel_methods: 4,
            retry_policy: RetryPolicy::default(),
        }
    }
}

/// The configuration snapshot frozen at task creation (§5.1, §5.4). Later global
/// configuration changes must never silently alter an existing task.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskConfiguration {
    /// Decompiler options snapshot.
    pub options: DecompileOptions,
    /// Execution policy snapshot.
    pub execution_policy: TaskExecutionPolicy,
    /// Resource budget snapshot.
    pub resource_limits: ResourceBudget,
}

/// A terminal failure record (§3.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskFailure {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub code: String,
    /// Human-readable reason.
    pub message: String,
    /// Whether the failure was classified retryable.
    pub error_class: TaskErrorClass,
    /// Attempts made before giving up.
    pub attempts: u32,
}

// ---------------------------------------------------------------------------
// State machine (§4.2, §4.3, §4.4, §4.5)
// ---------------------------------------------------------------------------

/// An illegal status transition was requested (§4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("illegal task transition {from:?} -> {to:?}")]
pub struct TaskTransitionError {
    /// Origin status.
    pub from: TaskStatus,
    /// Requested status.
    pub to: TaskStatus,
}

impl TaskTransitionError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        "CV-APP-TASK-001"
    }
}

/// The single authority for task status transitions (§4.4).
#[derive(Debug, Default, Clone, Copy)]
pub struct TaskStateMachine;

impl TaskStateMachine {
    /// Whether `from -> to` is a legal transition (§4.3).
    pub fn can_transition(from: TaskStatus, to: TaskStatus) -> bool {
        // A terminal state never transitions to an ordinary state (§4.5).
        if from.is_terminal() {
            return false;
        }
        matches!(
            (from, to),
            // Created -> Queued, Failed
            (TaskStatus::Created, TaskStatus::Queued)
                | (TaskStatus::Created, TaskStatus::Failed)
                // Queued -> Dispatching, Cancelled, Failed
                | (TaskStatus::Queued, TaskStatus::Dispatching)
                | (TaskStatus::Queued, TaskStatus::Cancelled)
                | (TaskStatus::Queued, TaskStatus::Failed)
                // Dispatching -> Running, Cancelled, Failed
                | (TaskStatus::Dispatching, TaskStatus::Running)
                | (TaskStatus::Dispatching, TaskStatus::Cancelled)
                | (TaskStatus::Dispatching, TaskStatus::Failed)
                // Running -> Cancelling, terminal outcomes
                | (TaskStatus::Running, TaskStatus::Cancelling)
                | (TaskStatus::Running, TaskStatus::Completed)
                | (TaskStatus::Running, TaskStatus::CompletedWithWarnings)
                | (TaskStatus::Running, TaskStatus::Partial)
                | (TaskStatus::Running, TaskStatus::Failed)
                | (TaskStatus::Running, TaskStatus::ResourceLimited)
                // Cancelling -> Cancelled, Failed (§4.2 note)
                | (TaskStatus::Cancelling, TaskStatus::Cancelled)
                | (TaskStatus::Cancelling, TaskStatus::Failed)
        )
    }

    /// Applies a transition, rejecting illegal ones (§4.4).
    pub fn transition(from: TaskStatus, to: TaskStatus) -> Result<TaskStatus, TaskTransitionError> {
        if Self::can_transition(from, to) {
            Ok(to)
        } else {
            Err(TaskTransitionError { from, to })
        }
    }
}

// ---------------------------------------------------------------------------
// Progress (§13)
// ---------------------------------------------------------------------------

/// A real execution phase (§13.3); progress is never a fabricated percentage
/// (§13.1, §13.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskPhase {
    /// Waiting in the queue.
    Queued,
    /// Resolving/validating the input.
    PreparingInput,
    /// M1 parsing.
    ParsingClasses,
    /// M2 semantic analysis.
    AnalyzingBytecode,
    /// M3 IR/analysis.
    BuildingIr,
    /// M4 source recovery.
    RecoveringSource,
    /// M4 source generation.
    GeneratingSource,
    /// M4 quality assessment.
    AssessingQuality,
    /// Publishing artifacts.
    PublishingArtifacts,
    /// Finalizing the task.
    Finalizing,
}

/// A throttled progress event (§13.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProgressEvent {
    /// Task the progress belongs to.
    pub task_id: TaskId,
    /// Phase reached.
    pub phase: TaskPhase,
    /// Completed classes.
    pub completed_classes: u64,
    /// Total classes, once known.
    pub total_classes: Option<u64>,
    /// Completed methods.
    pub completed_methods: u64,
    /// Total methods, once known.
    pub total_methods: Option<u64>,
    /// When the event occurred.
    pub occurred_at: Timestamp,
}

// ---------------------------------------------------------------------------
// History events (§17)
// ---------------------------------------------------------------------------

/// Lifecycle event kinds (§17.3); append-only (§17.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskEventType {
    /// Task created.
    TaskCreated,
    /// Task queued.
    TaskQueued,
    /// Task dispatching.
    TaskDispatching,
    /// Task started running.
    TaskStarted,
    /// Progress updated.
    TaskProgressUpdated,
    /// Cancellation requested.
    TaskCancellationRequested,
    /// Task cancelled.
    TaskCancelled,
    /// Task completed.
    TaskCompleted,
    /// Task failed.
    TaskFailed,
    /// Task partially completed.
    TaskPartial,
    /// Task hit a resource limit.
    TaskResourceLimited,
    /// Task was interrupted by a crash/restart.
    TaskInterrupted,
    /// A retry was scheduled.
    TaskRetryScheduled,
    /// Task recovered after restart.
    TaskRecovered,
}

/// One append-only history event (§17.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskEvent {
    /// Task the event belongs to.
    pub task_id: TaskId,
    /// Monotonic per-task sequence (§17.4).
    pub sequence: u64,
    /// Event kind.
    pub event_type: TaskEventType,
    /// When it occurred.
    pub occurred_at: Timestamp,
}

// ---------------------------------------------------------------------------
// Recovery (§15)
// ---------------------------------------------------------------------------

/// Why a non-terminal task was found at startup (§15.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InterruptionReason {
    /// The process restarted.
    ProcessRestart,
    /// The runtime failed.
    RuntimeFailure,
    /// The OS/app shut down unexpectedly.
    UnexpectedShutdown,
    /// Cause could not be determined.
    Unknown,
}

/// What startup recovery does with a non-terminal task (§15.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecoveryAction {
    /// Rebuild the queue entry (Queued).
    RebuildQueue,
    /// Reconcile the dispatch record (Dispatching).
    ReconcileDispatch,
    /// Mark the task interrupted (Running).
    MarkInterrupted,
    /// Complete a pending cancellation (Cancelling).
    CompleteCancellation,
    /// No recovery needed (terminal or Created).
    None,
}

/// Maps a persisted status onto its startup recovery action (§15.2). A Running
/// task is never resumed as Completed; it is marked interrupted (§15.3).
pub fn recovery_action_for(status: TaskStatus) -> RecoveryAction {
    match status {
        TaskStatus::Queued => RecoveryAction::RebuildQueue,
        TaskStatus::Dispatching => RecoveryAction::ReconcileDispatch,
        TaskStatus::Running => RecoveryAction::MarkInterrupted,
        TaskStatus::Cancelling => RecoveryAction::CompleteCancellation,
        TaskStatus::Created => RecoveryAction::RebuildQueue,
        TaskStatus::Completed
        | TaskStatus::CompletedWithWarnings
        | TaskStatus::Partial
        | TaskStatus::Failed
        | TaskStatus::Cancelled
        | TaskStatus::ResourceLimited => RecoveryAction::None,
    }
}

/// Maps a task status onto the lifecycle event that records it (§17.1, §17.3).
/// Persistence writes this event in the same database transaction as the status
/// change (§17.4), so a status transition and its history event never diverge.
pub fn event_type_for_status(status: TaskStatus) -> TaskEventType {
    match status {
        TaskStatus::Created => TaskEventType::TaskCreated,
        TaskStatus::Queued => TaskEventType::TaskQueued,
        TaskStatus::Dispatching => TaskEventType::TaskDispatching,
        TaskStatus::Running => TaskEventType::TaskStarted,
        TaskStatus::Cancelling => TaskEventType::TaskCancellationRequested,
        TaskStatus::Completed | TaskStatus::CompletedWithWarnings => TaskEventType::TaskCompleted,
        TaskStatus::Partial => TaskEventType::TaskPartial,
        TaskStatus::Failed => TaskEventType::TaskFailed,
        TaskStatus::Cancelled => TaskEventType::TaskCancelled,
        TaskStatus::ResourceLimited => TaskEventType::TaskResourceLimited,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_forward_path_is_accepted() {
        for (from, to) in [
            (TaskStatus::Created, TaskStatus::Queued),
            (TaskStatus::Queued, TaskStatus::Dispatching),
            (TaskStatus::Dispatching, TaskStatus::Running),
            (TaskStatus::Running, TaskStatus::Completed),
        ] {
            assert!(
                TaskStateMachine::can_transition(from, to),
                "{from:?}->{to:?} must be legal"
            );
            assert_eq!(TaskStateMachine::transition(from, to).expect("legal"), to);
        }
    }

    #[test]
    fn running_reaches_every_outcome() {
        for to in [
            TaskStatus::Cancelling,
            TaskStatus::Completed,
            TaskStatus::CompletedWithWarnings,
            TaskStatus::Partial,
            TaskStatus::Failed,
            TaskStatus::ResourceLimited,
        ] {
            assert!(TaskStateMachine::can_transition(TaskStatus::Running, to));
        }
    }

    #[test]
    fn terminal_states_never_transition() {
        for terminal in [
            TaskStatus::Completed,
            TaskStatus::CompletedWithWarnings,
            TaskStatus::Partial,
            TaskStatus::Failed,
            TaskStatus::Cancelled,
            TaskStatus::ResourceLimited,
        ] {
            assert!(terminal.is_terminal());
            assert!(
                !TaskStateMachine::can_transition(terminal, TaskStatus::Running),
                "{terminal:?} must not resume"
            );
        }
    }

    #[test]
    fn illegal_transitions_are_rejected_with_code() {
        // Skipping the queue is not allowed.
        let error = TaskStateMachine::transition(TaskStatus::Created, TaskStatus::Running)
            .expect_err("must reject");
        assert_eq!(error.code(), "CV-APP-TASK-001");
        // A completed task cannot be cancelled.
        assert!(!TaskStateMachine::can_transition(
            TaskStatus::Completed,
            TaskStatus::Cancelled
        ));
    }

    #[test]
    fn cancellation_paths_are_legal() {
        assert!(TaskStateMachine::can_transition(
            TaskStatus::Queued,
            TaskStatus::Cancelled
        ));
        assert!(TaskStateMachine::can_transition(
            TaskStatus::Dispatching,
            TaskStatus::Cancelled
        ));
        assert!(TaskStateMachine::can_transition(
            TaskStatus::Running,
            TaskStatus::Cancelling
        ));
        assert!(TaskStateMachine::can_transition(
            TaskStatus::Cancelling,
            TaskStatus::Cancelled
        ));
        // Cancelling may end Failed only for an unrecoverable error (§4.2 note).
        assert!(TaskStateMachine::can_transition(
            TaskStatus::Cancelling,
            TaskStatus::Failed
        ));
    }

    #[test]
    fn retry_policy_bounds_attempts_and_classifies() {
        let policy = RetryPolicy::default(); // max_attempts = 3
        assert!(policy.should_retry(1, TaskErrorClass::Retryable));
        assert!(policy.should_retry(2, TaskErrorClass::Retryable));
        assert!(
            !policy.should_retry(3, TaskErrorClass::Retryable),
            "bounded"
        );
        // Permanent errors are never retried (§16.3).
        assert!(!policy.should_retry(0, TaskErrorClass::Permanent));
        // A `never` policy allows one attempt, so no retry follows it.
        assert!(!RetryPolicy::never().should_retry(1, TaskErrorClass::Retryable));
    }

    #[test]
    fn retry_backoff_is_exponential_and_capped() {
        let policy = RetryPolicy {
            max_attempts: 5,
            initial_delay: Duration::from_millis(100),
            max_delay: Duration::from_millis(300),
        };
        assert_eq!(policy.delay_for(1), Duration::from_millis(100));
        assert_eq!(policy.delay_for(2), Duration::from_millis(200));
        // 400ms would exceed the cap, so it saturates at 300ms.
        assert_eq!(policy.delay_for(3), Duration::from_millis(300));
        assert_eq!(policy.delay_for(20), Duration::from_millis(300));
        assert_eq!(policy.delay_for(0), Duration::ZERO);
    }

    #[test]
    fn recovery_action_never_resumes_running_as_completed() {
        assert_eq!(
            recovery_action_for(TaskStatus::Running),
            RecoveryAction::MarkInterrupted
        );
        assert_eq!(
            recovery_action_for(TaskStatus::Queued),
            RecoveryAction::RebuildQueue
        );
        assert_eq!(
            recovery_action_for(TaskStatus::Dispatching),
            RecoveryAction::ReconcileDispatch
        );
        assert_eq!(
            recovery_action_for(TaskStatus::Cancelling),
            RecoveryAction::CompleteCancellation
        );
        assert_eq!(
            recovery_action_for(TaskStatus::Completed),
            RecoveryAction::None
        );
    }

    #[test]
    fn priority_orders_high_before_low() {
        // Ord derives High > Normal > Low for descending scheduling use.
        assert!(TaskPriority::High > TaskPriority::Normal);
        assert!(TaskPriority::Normal > TaskPriority::Low);
    }

    #[test]
    fn configuration_snapshot_defaults_are_stable() {
        let config = TaskConfiguration::default();
        assert_eq!(config.execution_policy.priority, TaskPriority::Normal);
        assert_eq!(config.execution_policy.retry_policy.max_attempts, 3);
        assert!(config.options.generate_source);
    }

    #[test]
    fn status_maps_to_lifecycle_event() {
        assert_eq!(
            event_type_for_status(TaskStatus::Running),
            TaskEventType::TaskStarted
        );
        assert_eq!(
            event_type_for_status(TaskStatus::Cancelled),
            TaskEventType::TaskCancelled
        );
        assert_eq!(
            event_type_for_status(TaskStatus::CompletedWithWarnings),
            TaskEventType::TaskCompleted
        );
    }
}
