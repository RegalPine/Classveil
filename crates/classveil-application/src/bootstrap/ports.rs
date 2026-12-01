//! Application ports implemented by Infrastructure (JRX-TECH-003 §4.3,
//! JRX-M5-WF-101 §3.1).
//!
//! Application depends only on these abstractions; the concrete runtime adapters
//! live in Infrastructure. WF-101 fixes the initialization/lifecycle contract
//! only — the full service surface arrives in WF-102 and the pipeline/task
//! contracts in WF-104/WF-105.
//!
//! The store ports this module used to declare (`DatabasePort`,
//! `ArtifactStoragePort`) are gone. They existed so Infrastructure could swap a
//! SQLite handle or a filesystem artifact root behind the Application layer; there
//! is no such handle to swap any more, and a port with no implementation left
//! behind would only suggest that persistence is reachable.

use crate::error::ApplicationError;

use super::lifecycle::ShutdownPolicy;

/// Background task execution runtime (thread pool + queue).
pub trait TaskRuntimePort: Send + Sync {
    /// Starts the runtime workers.
    fn start(&self) -> Result<(), ApplicationError>;
    /// Number of workers configured.
    fn worker_count(&self) -> usize;
    /// Stops accepting and drains/cancels running work within the policy.
    fn shutdown(&self, policy: ShutdownPolicy) -> Result<(), ApplicationError>;
}

/// Pipeline execution runtime (M1–M4 orchestration host, WF-104).
pub trait PipelineRuntimePort: Send + Sync {
    /// Whether the M4 recovery stages are enabled.
    fn recovery_enabled(&self) -> bool;
    /// Releases pipeline resources.
    fn shutdown(&self, policy: ShutdownPolicy) -> Result<(), ApplicationError>;
}
