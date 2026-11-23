//! Application lifecycle state machine and shutdown policy
//! (JRX-M5-WF-101 §9, §10).
//!
//! The lifecycle is shared (`Arc`) between the composition root and the
//! services so a shutdown request is observable everywhere. State transitions
//! are validated; illegal transitions are rejected rather than silently
//! applied (§9.3).

use std::sync::{Mutex, MutexGuard};

/// Application lifecycle state (§9.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationState {
    /// Components are being initialized.
    Initializing,
    /// All required components initialized; services may be used.
    Ready,
    /// Shutdown requested; no new tasks accepted.
    ShuttingDown,
    /// All resources released.
    Stopped,
    /// Initialization or shutdown failed.
    Failed,
}

impl ApplicationState {
    /// Whether the application can accept and run new work.
    pub fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    /// Whether this is a terminal state.
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Stopped | Self::Failed)
    }

    /// Whether `next` is a legal transition from `self` (§9.2).
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Initializing, Self::Ready)
                | (Self::Initializing, Self::Failed)
                | (Self::Ready, Self::ShuttingDown)
                | (Self::Ready, Self::Failed)
                | (Self::ShuttingDown, Self::Stopped)
                | (Self::ShuttingDown, Self::Failed)
        )
    }
}

/// Shutdown strategy (§10.2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShutdownPolicy {
    /// Wait up to the configured bound for running tasks to finish.
    #[default]
    Graceful,
    /// Signal cancellation and release resources promptly.
    Immediate,
}

/// Shared, thread-safe lifecycle owner.
#[derive(Debug)]
pub struct ApplicationLifecycle {
    state: Mutex<ApplicationState>,
}

impl ApplicationLifecycle {
    /// A lifecycle starting in `Initializing`.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(ApplicationState::Initializing),
        }
    }

    /// Current state snapshot.
    pub fn state(&self) -> ApplicationState {
        *self.lock()
    }

    /// Attempts a legal transition, returning the resulting state.
    ///
    /// An illegal transition leaves the state unchanged and returns `false`
    /// (§9.3: monotonic, evidence-based progression).
    pub fn transition(&self, next: ApplicationState) -> bool {
        let mut guard = self.lock();
        if guard.can_transition_to(next) {
            *guard = next;
            true
        } else {
            false
        }
    }

    /// Marks the application Ready; fails if not currently Initializing.
    pub fn mark_ready(&self) -> bool {
        self.transition(ApplicationState::Ready)
    }

    /// Begins shutdown; only legal from Ready.
    pub fn begin_shutdown(&self) -> bool {
        self.transition(ApplicationState::ShuttingDown)
    }

    /// Completes shutdown; only legal from ShuttingDown.
    pub fn mark_stopped(&self) -> bool {
        self.transition(ApplicationState::Stopped)
    }

    /// Records a failure from any non-terminal state.
    pub fn mark_failed(&self) -> bool {
        self.transition(ApplicationState::Failed)
    }

    /// Whether new tasks may be submitted (only while Ready).
    pub fn can_submit(&self) -> bool {
        self.state().is_ready()
    }

    fn lock(&self) -> MutexGuard<'_, ApplicationState> {
        // A poisoned lock means a previous holder panicked mid-transition;
        // recover the last consistent state instead of propagating the panic.
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl Default for ApplicationLifecycle {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_initializing_and_reaches_ready() {
        let lifecycle = ApplicationLifecycle::new();
        assert_eq!(lifecycle.state(), ApplicationState::Initializing);
        assert!(!lifecycle.can_submit());
        assert!(lifecycle.mark_ready());
        assert_eq!(lifecycle.state(), ApplicationState::Ready);
        assert!(lifecycle.can_submit());
    }

    #[test]
    fn illegal_transitions_are_rejected() {
        let lifecycle = ApplicationLifecycle::new();
        // Initializing -> Stopped is not a legal edge.
        assert!(!lifecycle.transition(ApplicationState::Stopped));
        assert_eq!(lifecycle.state(), ApplicationState::Initializing);
        // Ready is required before shutdown.
        assert!(!lifecycle.begin_shutdown());
    }

    #[test]
    fn shutdown_path_is_monotonic() {
        let lifecycle = ApplicationLifecycle::new();
        assert!(lifecycle.mark_ready());
        assert!(lifecycle.begin_shutdown());
        assert!(!lifecycle.can_submit(), "no new tasks while shutting down");
        assert!(lifecycle.mark_stopped());
        assert!(lifecycle.state().is_terminal());
        // Cannot leave a terminal state.
        assert!(!lifecycle.mark_ready());
    }

    #[test]
    fn failure_is_terminal() {
        let lifecycle = ApplicationLifecycle::new();
        assert!(lifecycle.mark_failed());
        assert_eq!(lifecycle.state(), ApplicationState::Failed);
        assert!(lifecycle.state().is_terminal());
    }

    #[test]
    fn default_shutdown_policy_is_graceful() {
        assert_eq!(ShutdownPolicy::default(), ShutdownPolicy::Graceful);
    }
}
