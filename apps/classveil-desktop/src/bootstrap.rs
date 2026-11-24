//! Desktop bootstrap reusing the shared composition root (JRX-M5-WF-110 §3).
//!
//! §3.1: Desktop must not build its own database, storage or runtime — it calls
//! the *same* [`ApplicationBootstrap`] as the CLI and receives the shared
//! [`ApplicationContext`]. §3.3: the window-close path runs the graceful
//! shutdown sequence exactly once, releasing the task and pipeline runtimes.

use std::path::PathBuf;
use std::sync::Arc;

use classveil_application::bootstrap::{BootstrapOptions, ShutdownPolicy};
use classveil_infrastructure::{ApplicationBootstrap, ApplicationContext, BootstrapError};

/// A successfully initialised desktop session owning the shared context.
pub struct DesktopStartup {
    /// The shared application context (also used by the CLI).
    pub context: Arc<ApplicationContext>,
}

impl DesktopStartup {
    /// The resolved data root, for display in the shell/status bar (§4.1).
    pub fn data_root(&self) -> PathBuf {
        self.context.paths.root.clone()
    }

    /// Lifecycle state name (`ready`, `stopped`, …) for status reporting.
    pub fn lifecycle_state(&self) -> String {
        format!("{:?}", self.context.lifecycle.state())
    }

    /// §3.3 — graceful shutdown, releasing runtimes and flushing logs.
    ///
    /// Idempotent: the underlying [`ApplicationContext::shutdown`] no-ops on a
    /// second call, so a double close never errors.
    pub fn shutdown(&self) -> Result<(), BootstrapError> {
        self.context.shutdown(ShutdownPolicy::Graceful)
    }
}

/// Builds the desktop session on top of the shared bootstrap (§3.2).
pub struct DesktopBootstrap;

impl DesktopBootstrap {
    /// Bootstraps with the platform default data root.
    pub fn start() -> Result<DesktopStartup, BootstrapError> {
        Self::start_at(None)
    }

    /// Bootstraps against an explicit data root (used by tests and `--home`).
    ///
    /// On any failure the partially-created resources are released by the
    /// bootstrap itself and no context is handed out (§7.3, DT-002).
    pub fn start_at(home: Option<PathBuf>) -> Result<DesktopStartup, BootstrapError> {
        let mut options = BootstrapOptions::for_desktop();
        options.data_path = home;
        let context = ApplicationBootstrap::build(options)?;
        Ok(DesktopStartup {
            context: Arc::new(context),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_shares_the_cli_context_and_shuts_down_cleanly() {
        // DT-001 + DT-019: bootstrap yields a Ready context, graceful shutdown
        // moves it to Stopped, and a second shutdown is a no-op.
        let tmp = tempfile::tempdir().expect("temp");
        let startup =
            DesktopBootstrap::start_at(Some(tmp.path().to_path_buf())).expect("desktop bootstrap");
        assert_eq!(startup.lifecycle_state(), "Ready");
        startup.shutdown().expect("graceful shutdown");
        assert_eq!(startup.lifecycle_state(), "Stopped");
        startup.shutdown().expect("shutdown is idempotent");
    }

    #[test]
    fn bootstrap_failure_is_reported_and_no_context_is_handed_out() {
        // DT-002: pointing the data root at an existing *file* makes directory
        // creation fail, so startup returns an error and never leaks a context.
        let tmp = tempfile::tempdir().expect("temp");
        let blocker = tmp.path().join("blocker");
        std::fs::write(&blocker, b"not a directory").expect("write file");
        let result = DesktopBootstrap::start_at(Some(blocker));
        assert!(
            result.is_err(),
            "bootstrap must fail on an unusable data root"
        );
    }
}
