//! Per-method recovery probe: status, whether a body survived, and the
//! diagnostics that explain a body that did not.
//!
//! Usage: `cargo run -p classveil-engine --example recovery_probe -- <file-or-dir> [...]`
//!
//! A dropped method body renders as `void foo();` in the generated source and
//! shows up in javac only as `missing method body, or declare abstract`, which
//! says nothing about the stage that lost it. The unit tests and the golden
//! snapshots both speak in whole-class terms, so the only way to find out which
//! method failed and why was to read the result structure directly. This is
//! that view; it is test/differential tooling and not part of the delivery.

use std::io::Write;
use std::path::{Path, PathBuf};

use classveil_engine::recovery::RecoveryStatus;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryRequestId, RecoveryScopeDescriptor,
    recover_with_cancellation,
};

fn main() {
    let mut paths: Vec<PathBuf> = Vec::new();
    for argument in std::env::args().skip(1) {
        let path = PathBuf::from(&argument);
        if path.is_dir() {
            collect(&path, &mut paths);
        } else {
            paths.push(path);
        }
    }
    if paths.is_empty() {
        eprintln!("usage: recovery_probe <file-or-dir> [...]");
        std::process::exit(2);
    }
    paths.sort();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut bodyless = 0usize;
    for path in &paths {
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("{}: unreadable", path.display());
            continue;
        };
        let request = RecoveryRequest {
            request_id: RecoveryRequestId(format!("probe:{}", path.display())),
            inputs: vec![RecoveryInput::ClassBytes(bytes)],
            scope: RecoveryScopeDescriptor::Class,
            options: RecoveryOptions::default(),
        };
        let outcome = recover_with_cancellation(&request, Default::default());
        let Some(result) = outcome.result else {
            let _ = writeln!(out, "{}: no result ({:?})", path.display(), outcome.status);
            continue;
        };
        let _ = writeln!(out, "{}", path.display());
        for class in &result.classes {
            for method in &class.methods {
                if method.has_body {
                    continue;
                }
                bodyless += 1;
                let _ = writeln!(
                    out,
                    "  {} {} [{}]",
                    class.class_id,
                    method.method_id.0,
                    status_tag(method.status)
                );
                if method.diagnostics.is_empty() {
                    let _ = writeln!(out, "    (no diagnostic recorded)");
                }
                for diagnostic in &method.diagnostics {
                    let _ = writeln!(
                        out,
                        "    {} {:?} @{}: {}",
                        diagnostic.code,
                        diagnostic.stage,
                        diagnostic
                            .bytecode_offset
                            .map(|offset| offset.to_string())
                            .unwrap_or_else(|| "-".to_string()),
                        diagnostic.message
                    );
                }
            }
        }
    }
    let _ = writeln!(out, "methods without a body: {bodyless}");
}

/// Every `.class` file below `root`.
fn collect(root: &Path, into: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, into);
        } else if path.extension().is_some_and(|ext| ext == "class") {
            into.push(path);
        }
    }
}

fn status_tag(status: RecoveryStatus) -> &'static str {
    match status {
        RecoveryStatus::Complete => "complete",
        RecoveryStatus::Partial => "partial",
        RecoveryStatus::Unsupported => "unsupported",
        RecoveryStatus::Failed => "failed",
        RecoveryStatus::Cancelled => "cancelled",
        RecoveryStatus::Approximate => "approximate",
    }
}
