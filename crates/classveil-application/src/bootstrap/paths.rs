//! Application path model and resolution (JRX-M5-WF-101 §6).
//!
//! Resolution is pure: it derives the standard directory layout from a root
//! plus configuration overrides without performing any filesystem I/O. The
//! composition root (Infrastructure) creates the directories afterwards.

use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use super::config::ApplicationConfig;

/// Path resolution failures (§6.3).
#[derive(Debug, Error)]
pub enum PathError {
    /// The resolved root is empty or relative.
    #[error("application root must be a non-empty absolute path")]
    RootNotAbsolute,
    /// An override escapes the application root (path traversal).
    #[error("path escapes the application root: {path}")]
    Outside {
        /// Offending path.
        path: PathBuf,
    },
}

impl PathError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::RootNotAbsolute => "CV-APP-PTH-001",
            Self::Outside { .. } => "CV-APP-PTH-002",
        }
    }
}

/// Resolved application directory layout (§6.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationPaths {
    /// Application data root.
    pub root: PathBuf,
    /// Configuration directory.
    pub config: PathBuf,
    /// Persistent data directory.
    pub data: PathBuf,
    /// SQLite database file.
    pub database: PathBuf,
    /// Artifact content root.
    pub artifacts: PathBuf,
    /// Rebuildable cache directory.
    pub cache: PathBuf,
    /// Log directory.
    pub logs: PathBuf,
    /// Temporary working directory.
    pub temporary: PathBuf,
}

impl ApplicationPaths {
    /// Derives the layout from `root`, honouring non-empty config overrides.
    ///
    /// `root` must be absolute. Overrides that are absolute are used verbatim;
    /// relative overrides are resolved under `root`. In `Test` mode every
    /// derived path must stay within `root` (path-traversal guard).
    pub fn resolve(
        root: &Path,
        config: &ApplicationConfig,
        guarded: bool,
    ) -> Result<Self, PathError> {
        if !root.is_absolute() {
            return Err(PathError::RootNotAbsolute);
        }
        let root = normalize(root);

        let pick = |override_path: &Path, default: PathBuf| -> PathBuf {
            if override_path.as_os_str().is_empty() {
                default
            } else if override_path.is_absolute() {
                normalize(override_path)
            } else {
                normalize(&root.join(override_path))
            }
        };

        let config_dir = root.join("config");
        let data = pick(&config.application.data_directory, root.join("data"));
        let artifacts = pick(&config.storage.artifact_directory, root.join("artifacts"));
        let temporary = pick(&config.storage.temporary_directory, root.join("tmp"));
        let database = pick(
            &config.database.database_path,
            data.join("classveil.sqlite"),
        );
        let cache = root.join("cache");
        let logs = data.join("logs");

        let paths = Self {
            root: root.clone(),
            config: config_dir,
            data,
            database,
            artifacts,
            cache,
            logs,
            temporary,
        };

        if guarded {
            paths.ensure_within_root(&root)?;
        }
        Ok(paths)
    }

    /// Every writable directory must live under the root (test isolation and
    /// path-traversal defence, §6.3).
    fn ensure_within_root(&self, root: &Path) -> Result<(), PathError> {
        for path in [
            &self.data,
            &self.artifacts,
            &self.temporary,
            &self.cache,
            &self.logs,
        ] {
            if !path.starts_with(root) {
                return Err(PathError::Outside { path: path.clone() });
            }
        }
        Ok(())
    }

    /// All directories that must exist before the application is Ready.
    pub fn directories_to_create(&self) -> [&Path; 5] {
        [
            &self.data,
            &self.artifacts,
            &self.temporary,
            &self.cache,
            &self.logs,
        ]
    }
}

/// Lexically normalizes a path, resolving `.` and `..` components without I/O.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_standard_layout_under_root() {
        let config = ApplicationConfig::default();
        let paths =
            ApplicationPaths::resolve(Path::new("/tmp/cv"), &config, false).expect("absolute root");
        assert_eq!(paths.data, PathBuf::from("/tmp/cv/data"));
        assert_eq!(
            paths.database,
            PathBuf::from("/tmp/cv/data/classveil.sqlite")
        );
        assert_eq!(paths.artifacts, PathBuf::from("/tmp/cv/artifacts"));
        assert_eq!(paths.logs, PathBuf::from("/tmp/cv/data/logs"));
    }

    #[test]
    fn relative_root_is_rejected() {
        let config = ApplicationConfig::default();
        let error =
            ApplicationPaths::resolve(Path::new("relative"), &config, false).expect_err("relative");
        assert_eq!(error.code(), "CV-APP-PTH-001");
    }

    #[test]
    fn absolute_override_is_honoured() {
        let mut config = ApplicationConfig::default();
        config.storage.artifact_directory = PathBuf::from("/var/cv/artifacts");
        let paths =
            ApplicationPaths::resolve(Path::new("/tmp/cv"), &config, false).expect("absolute root");
        assert_eq!(paths.artifacts, PathBuf::from("/var/cv/artifacts"));
    }

    #[test]
    fn guarded_mode_rejects_traversal() {
        let mut config = ApplicationConfig::default();
        // An absolute override outside the root is rejected only when guarded.
        config.storage.artifact_directory = PathBuf::from("/etc/cv");
        let error = ApplicationPaths::resolve(Path::new("/tmp/cv"), &config, true)
            .expect_err("traversal must be caught");
        assert_eq!(error.code(), "CV-APP-PTH-002");
    }

    #[test]
    fn normalize_collapses_parent_components() {
        assert_eq!(
            normalize(Path::new("/tmp/cv/data/../cache")),
            PathBuf::from("/tmp/cv/cache")
        );
    }
}
