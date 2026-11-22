//! Build metadata collection (WF-009).
//!
//! Runs at compile time only; never accesses the network. Git information
//! is optional: builds without a git repository or git binary still
//! succeed with `None` values.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Re-run when HEAD or refs move so commit metadata stays fresh.
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs");

    let git_commit = git(&["rev-parse", "HEAD"]).filter(|value| !value.is_empty());
    let git_tag = git(&["describe", "--tags", "--exact-match"]).filter(|value| !value.is_empty());
    // An empty porcelain output means a clean tree, not missing git info.
    let git_dirty = git(&["status", "--porcelain"]).map(|output| !output.is_empty());

    emit("CLASSVEIL_GIT_COMMIT", git_commit.as_deref().unwrap_or(""));
    emit("CLASSVEIL_GIT_TAG", git_tag.as_deref().unwrap_or(""));
    emit(
        "CLASSVEIL_GIT_DIRTY",
        match git_dirty {
            Some(true) => "true",
            Some(false) => "false",
            None => "",
        },
    );

    emit(
        "CLASSVEIL_BUILD_TARGET",
        &std::env::var("TARGET").unwrap_or_default(),
    );
    emit(
        "CLASSVEIL_BUILD_PROFILE",
        &std::env::var("PROFILE").unwrap_or_default(),
    );

    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let rustc_version = Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
    emit(
        "CLASSVEIL_RUSTC_VERSION",
        rustc_version.as_deref().unwrap_or(""),
    );
}

fn git(args: &[&str]) -> Option<String> {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn emit(key: &str, value: &str) {
    println!("cargo:rustc-env={key}={value}");
}
