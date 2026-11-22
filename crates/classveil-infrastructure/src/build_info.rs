//! Unified build metadata (WF-009 / JRX-M0-ACCEPT-001 section 5.3).
//!
//! CLI and Desktop share this single source; neither collects git info or
//! assembles version strings on its own. Values are captured at compile
//! time by `build.rs`; no runtime network or filesystem access.

use serde::Serialize;

/// Product build metadata shared by all entry points.
#[derive(Debug, Clone, Serialize)]
pub struct BuildInfo {
    /// Product version (workspace unified version).
    pub product_version: String,
    /// Git commit when available at build time.
    pub git_commit: Option<String>,
    /// Exact git tag when the commit is tagged.
    pub git_tag: Option<String>,
    /// Whether the working tree was dirty at build time.
    pub git_dirty: Option<bool>,
    /// Rust target triple.
    pub target: String,
    /// Cargo build profile.
    pub profile: String,
    /// Distribution channel (M0 development builds).
    pub channel: String,
    /// Compiler version used for the build.
    pub rustc_version: Option<String>,
}

/// Read the build metadata captured at compile time.
pub fn build_info() -> BuildInfo {
    BuildInfo {
        product_version: env!("CARGO_PKG_VERSION").into(),
        git_commit: non_empty(env!("CLASSVEIL_GIT_COMMIT")),
        git_tag: non_empty(env!("CLASSVEIL_GIT_TAG")),
        git_dirty: match env!("CLASSVEIL_GIT_DIRTY") {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        target: env!("CLASSVEIL_BUILD_TARGET").into(),
        profile: env!("CLASSVEIL_BUILD_PROFILE").into(),
        channel: "dev".into(),
        rustc_version: non_empty(env!("CLASSVEIL_RUSTC_VERSION")),
    }
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

impl BuildInfo {
    /// Machine-readable JSON form (stable field names).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    /// Single-line human-readable form.
    pub fn to_display(&self) -> String {
        let commit = self
            .git_commit
            .as_deref()
            .map(|commit| &commit[..commit.len().min(12)])
            .unwrap_or("unknown");
        format!(
            "Classveil {} (commit {commit}, {}, {})",
            self.product_version, self.target, self.profile
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_workspace() {
        assert_eq!(build_info().product_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(build_info().product_version, "0.1.0");
    }

    #[test]
    fn target_and_profile_are_populated() {
        let info = build_info();
        assert!(!info.target.is_empty());
        if cfg!(target_os = "macos") {
            assert!(info.target.contains("apple-darwin"));
        }
        if cfg!(target_os = "linux") {
            assert!(info.target.contains("linux"));
        }
        if cfg!(target_os = "windows") {
            assert!(info.target.contains("windows"));
        }
        assert!(info.profile == "debug" || info.profile == "release");
        assert!(info.rustc_version.is_some());
    }

    #[test]
    fn json_is_valid_and_complete() {
        let info = build_info();
        let json = info.to_json();
        let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        for field in [
            "product_version",
            "git_commit",
            "git_tag",
            "git_dirty",
            "target",
            "profile",
            "channel",
            "rustc_version",
        ] {
            assert!(value.get(field).is_some(), "missing field {field}");
        }
        assert_eq!(value["product_version"], "0.1.0");
    }

    #[test]
    fn metadata_contains_no_sensitive_paths() {
        let json = build_info().to_json();
        assert!(!json.contains("/Users/"));
        assert!(!json.contains("/home/"));
        assert!(!json.contains("C:\\Users"));
    }

    #[test]
    fn display_form_contains_version_and_target() {
        let info = build_info();
        let display = info.to_display();
        assert!(display.contains("0.1.0"));
        assert!(display.contains(&info.target));
    }
}
