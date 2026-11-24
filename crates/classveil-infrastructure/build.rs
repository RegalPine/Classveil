//! Build metadata collection (WF-009, extended by M7-WF-01).
//!
//! Runs at compile time only; never accesses the network. Git information
//! is optional: builds without a git repository or git binary still
//! succeed with `None` values.
//!
//! Release overrides (JRX-TECH-018 §3.4, §4.4): `SOURCE_DATE_EPOCH` pins the
//! build timestamp so two builds of one commit are byte-identical,
//! `CLASSVEIL_BUILD_ID` supplies an explicit build identifier and
//! `CLASSVEIL_CHANNEL_OVERRIDE` selects a distribution channel.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Re-run when HEAD or refs move so commit metadata stays fresh.
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    println!("cargo:rerun-if-changed=../../.git/refs");
    for variable in [
        "SOURCE_DATE_EPOCH",
        "CLASSVEIL_BUILD_ID",
        "CLASSVEIL_CHANNEL_OVERRIDE",
    ] {
        println!("cargo:rerun-if-env-changed={variable}");
    }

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

    // Build identifier and timestamp complete the §3.4 traceability set.
    emit(
        "CLASSVEIL_BUILD_ID",
        &std::env::var("CLASSVEIL_BUILD_ID").unwrap_or_default(),
    );
    emit("CLASSVEIL_BUILD_TIMESTAMP", &rfc3339(build_seconds()));
    emit(
        "CLASSVEIL_CHANNEL_OVERRIDE",
        &std::env::var("CLASSVEIL_CHANNEL_OVERRIDE").unwrap_or_default(),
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

/// Epoch seconds for the build: `SOURCE_DATE_EPOCH` when set (reproducible
/// release builds), otherwise the wall clock.
fn build_seconds() -> i64 {
    std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs() as i64)
                .unwrap_or_default()
        })
}

/// Formats epoch seconds as a UTC RFC 3339 stamp. Written by hand instead of
/// pulling in a date-time crate: build metadata must not add a dependency
/// (JRX-TECH-003 dependency governance).
fn rfc3339(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let time = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

/// Howard Hinnant's `civil_from_days`: the UTC calendar date for days since
/// 1970-01-01 (valid for the whole range a build timestamp can take).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    // Days within the era are always non-negative, so the divisions below
    // behave as floor divisions without further correction.
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}
