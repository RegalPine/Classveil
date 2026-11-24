//! Unified build metadata (WF-009 / JRX-M0-ACCEPT-001 section 5.3).
//!
//! CLI and Desktop share this single source; neither collects git info or
//! assembles version strings on its own. Values are captured at compile
//! time by `build.rs`; no runtime network or filesystem access.
//!
//! M7-WF-01 extends the record with the remaining JRX-TECH-018 §3.4
//! identification fields (component, component version, build identifier,
//! build timestamp) and derives the §3.5 distribution channel from the
//! product version instead of hard-coding a development label.

use serde::Serialize;

/// Component label used before an entry point names itself (§3.4).
const DEFAULT_COMPONENT: &str = "classveil";

/// Product build metadata shared by all entry points.
#[derive(Debug, Clone, Serialize)]
pub struct BuildInfo {
    /// Product version (workspace unified version).
    pub product_version: String,
    /// Product component that produced the running binary (§3.4).
    pub component: String,
    /// Component version; equal to `product_version` under the unified
    /// baseline of §3.3, but reported separately as the spec requires.
    pub component_version: String,
    /// Identifier unique to this build (§3.4), from `CLASSVEIL_BUILD_ID` or
    /// derived from the build date, commit and target triple.
    pub build_identifier: String,
    /// UTC build timestamp in RFC 3339 (§3.4, §4.4).
    pub build_timestamp: Option<String>,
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
    /// Distribution channel (JRX-TECH-018 §3.5).
    pub channel: String,
    /// Compiler version used for the build.
    pub rustc_version: Option<String>,
}

/// Read the build metadata captured at compile time.
pub fn build_info() -> BuildInfo {
    let product_version = env!("CARGO_PKG_VERSION").to_string();
    let git_commit = non_empty(env!("CLASSVEIL_GIT_COMMIT"));
    let build_timestamp = non_empty(env!("CLASSVEIL_BUILD_TIMESTAMP"));
    let target = env!("CLASSVEIL_BUILD_TARGET").to_string();
    let profile = env!("CLASSVEIL_BUILD_PROFILE").to_string();
    let build_identifier = non_empty(env!("CLASSVEIL_BUILD_ID")).unwrap_or_else(|| {
        derive_build_identifier(build_timestamp.as_deref(), git_commit.as_deref(), &target)
    });
    BuildInfo {
        component: DEFAULT_COMPONENT.into(),
        component_version: product_version.clone(),
        build_identifier,
        build_timestamp,
        channel: channel(&profile, &product_version),
        git_tag: non_empty(env!("CLASSVEIL_GIT_TAG")),
        git_dirty: match env!("CLASSVEIL_GIT_DIRTY") {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        },
        rustc_version: non_empty(env!("CLASSVEIL_RUSTC_VERSION")),
        product_version,
        git_commit,
        target,
        profile,
    }
}

/// Resolves the distribution channel (§3.5).
///
/// `CLASSVEIL_CHANNEL_OVERRIDE` wins so release CI can label a `nightly`
/// build explicitly. Without it, only release builds are distributable: a
/// debug or test build reports `dev` rather than posing as a channel artifact.
fn channel(profile: &str, product_version: &str) -> String {
    if let Some(override_channel) = non_empty(env!("CLASSVEIL_CHANNEL_OVERRIDE")) {
        return override_channel;
    }
    if profile != "release" {
        return "dev".to_string();
    }
    channel_for_version(product_version).to_string()
}

/// Maps a product version onto the release channel of JRX-TECH-018 §3.5: a
/// pre-release suffix such as `1.0.0-rc.1` is a `preview`, a plain version is
/// `stable`.
pub fn channel_for_version(version: &str) -> &'static str {
    if version.contains('-') {
        "preview"
    } else {
        "stable"
    }
}

/// Derives the build identifier from the metadata always present at build
/// time: `yyyymmdd-<short commit>-<target>`. Falls back to placeholders when
/// git information is unavailable (source tarballs, vendored builds).
fn derive_build_identifier(
    timestamp: Option<&str>,
    git_commit: Option<&str>,
    target: &str,
) -> String {
    let date = timestamp
        .and_then(|value| value.get(..10))
        .map(|date| date.replace("-", ""))
        .unwrap_or_else(|| "00000000".into());
    let commit = git_commit
        .map(|commit| commit[..commit.len().min(7)].to_string())
        .unwrap_or_else(|| "nogit".into());
    format!("{date}-{commit}-{target}")
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

impl BuildInfo {
    /// Labels the running product component (CLI / Desktop) so every artifact
    /// reports its own §3.4 identity while sharing one metadata source.
    #[must_use]
    pub fn with_component(mut self, component: &str, component_version: &str) -> Self {
        self.component = component.into();
        self.component_version = component_version.into();
        self
    }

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
            "Classveil {} [{} {}] (build {}, commit {commit}, {}, {})",
            self.product_version,
            self.component,
            self.component_version,
            self.build_identifier,
            self.target,
            self.profile
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_workspace() {
        assert_eq!(build_info().product_version, env!("CARGO_PKG_VERSION"));
        // The unified baseline (§3.3) keeps component and product versions equal.
        assert_eq!(build_info().component_version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn channel_follows_the_version_shape() {
        assert_eq!(channel_for_version("1.0.0"), "stable");
        assert_eq!(channel_for_version("1.0.0-rc.1"), "preview");
        assert_eq!(channel_for_version("1.1.0-nightly.1"), "preview");
    }

    #[test]
    fn channel_stays_within_the_reported_set() {
        // §3.5 defines stable/preview/nightly for distributable builds; `dev`
        // is the label non-release builds keep so they cannot masquerade as
        // a channel artifact.
        let channel = build_info().channel;
        assert!(
            ["stable", "preview", "nightly", "dev"].contains(&channel.as_str()),
            "unexpected channel {channel}"
        );
    }

    #[test]
    fn build_identifier_is_derived_from_date_commit_and_target() {
        assert_eq!(
            derive_build_identifier(
                Some("2026-11-24T10:20:30Z"),
                Some("803d6d6f9a1b"),
                "x86_64-pc-windows-msvc"
            ),
            "20261124-803d6d6-x86_64-pc-windows-msvc"
        );
        // No git metadata (source tarball builds) still yields an identifier.
        let fallback = derive_build_identifier(None, None, "aarch64-apple-darwin");
        assert_eq!(fallback, "00000000-nogit-aarch64-apple-darwin");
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
    fn traceability_fields_are_populated() {
        let info = build_info();
        assert_eq!(info.component, "classveil");
        assert!(!info.build_identifier.is_empty());
        // RFC 3339 UTC: `YYYY-MM-DDTHH:MM:SSZ`.
        let timestamp = info
            .build_timestamp
            .expect("build timestamp emitted by build.rs");
        assert_eq!(timestamp.len(), 20);
        assert!(timestamp.as_bytes()[4] == b'-' && timestamp.as_bytes()[7] == b'-');
        assert_eq!(timestamp.as_bytes()[10], b'T');
        assert!(timestamp.ends_with('Z'));
    }

    #[test]
    fn component_label_overrides_only_identity_fields() {
        let info = build_info().with_component("classveil-cli", env!("CARGO_PKG_VERSION"));
        assert_eq!(info.component, "classveil-cli");
        assert_eq!(info.component_version, info.product_version);
        assert!(info.to_display().contains("classveil-cli"));
    }

    #[test]
    fn json_is_valid_and_complete() {
        let info = build_info();
        let json = info.to_json();
        let value: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        for field in [
            "product_version",
            "component",
            "component_version",
            "build_identifier",
            "build_timestamp",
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
        assert_eq!(value["product_version"], env!("CARGO_PKG_VERSION"));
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
        assert!(display.contains(&info.product_version));
        assert!(display.contains(&info.target));
        assert!(display.contains(&info.build_identifier));
    }
}
