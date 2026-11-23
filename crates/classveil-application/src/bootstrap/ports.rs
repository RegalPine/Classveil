//! Application ports implemented by Infrastructure (JRX-TECH-003 §4.3,
//! JRX-M5-WF-101 §3.1).
//!
//! Application depends only on these abstractions; the concrete SQLite,
//! filesystem and runtime adapters live in Infrastructure. WF-101 fixes the
//! initialization/lifecycle contract only — the full service surface arrives
//! in WF-102 and the pipeline/task contracts in WF-104/WF-105.

use std::path::Path;

use crate::error::ApplicationError;

use super::lifecycle::ShutdownPolicy;

/// Persistent metadata store (SQLite in Infrastructure).
pub trait DatabasePort: Send + Sync {
    /// Schema/migration version currently applied.
    fn schema_version(&self) -> i64;
    /// Applies migrations, creating the schema if absent.
    fn migrate(&self) -> Result<(), ApplicationError>;
}

/// Artifact content store (filesystem in Infrastructure).
pub trait ArtifactStoragePort: Send + Sync {
    /// Root directory holding artifact content.
    fn root(&self) -> &Path;
    /// Ensures the storage layout exists without scanning content (§14).
    fn prepare(&self) -> Result<(), ApplicationError>;
}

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
