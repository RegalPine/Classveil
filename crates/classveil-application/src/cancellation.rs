//! In-flight cancellation registry (JRX-M5-WF-105 §14).
//!
//! Task-level cancellation must reach a running pipeline cooperatively (§14.2:
//! never kill a worker thread). The registry maps a `TaskId` to the engine
//! [`CancellationToken`] its pipeline run created, so `TaskService::cancel_task`
//! can signal the exact in-flight run. Registration lives with the pipeline
//! adapter; the registry itself is shared (`Arc`) and thread-safe.
//!
//! Placement: the token type belongs to the engine, so — like `EnginePipeline` —
//! this lives in `classveil-application` (the only layer allowed to depend on
//! the engine). The token is re-exported so Infrastructure/CLI/Desktop can name
//! it without an engine dependency.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub use classveil_engine::recovery::limits::CancellationToken;

use crate::common::TaskId;

/// A shared map of running tasks to their cancellation tokens.
#[derive(Debug, Default, Clone)]
pub struct CancellationRegistry {
    tokens: Arc<Mutex<HashMap<TaskId, CancellationToken>>>,
}

impl CancellationRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a fresh token for `task_id`, returning a clone to run with.
    /// Any previous token for the same task is replaced.
    pub fn register(&self, task_id: &TaskId) -> CancellationToken {
        let token = CancellationToken::new();
        let mut map = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(task_id.clone(), token.clone());
        token
    }

    /// Registers an existing token (used when the caller owns the token).
    pub fn register_token(&self, task_id: &TaskId, token: CancellationToken) {
        let mut map = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(task_id.clone(), token);
    }

    /// Cancels the token for `task_id` if a run is in flight. Returns whether a
    /// running task was signalled (§14.2 cooperative cancellation).
    pub fn cancel(&self, task_id: &TaskId) -> bool {
        let map = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(task_id) {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }

    /// Drops the token once a run finishes, so a completed task is not
    /// mistakenly cancellable and the map does not grow unbounded.
    pub fn unregister(&self, task_id: &TaskId) {
        let mut map = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(task_id);
    }

    /// Number of currently registered (in-flight) tasks.
    pub fn len(&self) -> usize {
        self.tokens.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Whether no task is currently registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_cancel_unregister_roundtrip() {
        let registry = CancellationRegistry::new();
        let task = TaskId::from("task-1");
        let token = registry.register(&task);
        assert!(!token.is_cancelled());
        assert!(registry.cancel(&task), "an in-flight task is signalled");
        assert!(
            token.is_cancelled(),
            "the running token observes cancellation"
        );
        registry.unregister(&task);
        assert!(registry.is_empty());
        assert!(
            !registry.cancel(&task),
            "a finished task is not cancellable"
        );
    }

    #[test]
    fn cancel_unknown_task_is_false() {
        let registry = CancellationRegistry::new();
        assert!(!registry.cancel(&TaskId::from("nope")));
    }

    #[test]
    fn register_replaces_previous_token() {
        let registry = CancellationRegistry::new();
        let task = TaskId::from("task-2");
        let first = registry.register(&task);
        let second = registry.register(&task);
        assert_eq!(registry.len(), 1, "one entry per task");
        registry.cancel(&task);
        assert!(second.is_cancelled());
        // The replaced token is no longer tracked, so it stays uncancelled.
        assert!(!first.is_cancelled());
    }
}
