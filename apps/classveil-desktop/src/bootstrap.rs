//! Desktop bootstrap reusing the shared composition root (JRX-M5-WF-110 §3).
//!
//! §3.1: Desktop must not build its own storage or runtime — it calls the *same*
//! [`ApplicationBootstrap`] as the CLI and receives the shared
//! [`ApplicationContext`], whose stores are the in-memory session adapters. §3.3:
//! the window-close path runs the graceful shutdown sequence exactly once,
//! releasing the task and pipeline runtimes.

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
    /// The resolved data root, for display on the shell's 输出 channel (§4.1). It is
    /// where a manual export lands; starting the session creates nothing in it.
    pub fn data_root(&self) -> PathBuf {
        self.context.paths.root.clone()
    }

    /// Lifecycle state name (`ready`, `stopped`, …) for status reporting.
    pub fn lifecycle_state(&self) -> String {
        format!("{:?}", self.context.lifecycle.state())
    }

    /// §3.3 — graceful shutdown, releasing the runtimes. Nothing is flushed, because
    /// nothing was written: the session's stores die with the context.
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
    /// The root is a location, not a resource: the bootstrap neither creates nor
    /// opens anything under it. On any failure the partially-created resources are
    /// released by the bootstrap itself and no context is handed out (§7.3, DT-002).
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
    fn startup_creates_nothing_in_the_data_root() {
        // DT-002, restated for a session that owns no store: booting leaves the
        // data root exactly as it found it, and shutdown adds nothing to it.
        let tmp = tempfile::tempdir().expect("temp");
        let startup =
            DesktopBootstrap::start_at(Some(tmp.path().to_path_buf())).expect("desktop bootstrap");
        assert_eq!(startup.lifecycle_state(), "Ready");
        assert!(entries_of(tmp.path()).is_empty(), "startup wrote a store");
        startup.shutdown().expect("graceful shutdown");
        assert_eq!(startup.lifecycle_state(), "Stopped");
        startup.shutdown().expect("shutdown is idempotent");
        assert!(
            entries_of(tmp.path()).is_empty(),
            "shutdown flushed something to disk"
        );
    }

    #[test]
    fn an_unreadable_config_is_reported_and_no_context_is_handed_out() {
        // DT-002: the failure path a session can still hit at startup is its own
        // configuration. A file that does not parse is reported as an error and
        // never yields a context.
        let tmp = tempfile::tempdir().expect("temp");
        let config = tmp.path().join("application.toml");
        std::fs::write(&config, b"[application\nnot a valid table").expect("write config");
        let mut options = BootstrapOptions::for_desktop();
        options.data_path = Some(tmp.path().to_path_buf());
        options.config_path = Some(config);
        let result = ApplicationBootstrap::build(options);
        assert!(result.is_err(), "an unparseable config must not boot");
    }

    /// Immediate entry names of a directory, for assertion text.
    fn entries_of(path: &std::path::Path) -> Vec<String> {
        std::fs::read_dir(path)
            .expect("data root")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect()
    }
}
