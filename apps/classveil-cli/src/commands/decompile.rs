//! `classveil decompile ...` handlers (JRX-M5-WF-109 §8).
//!
//! One-shot execution: the pipeline runs, the recovered sources are read straight
//! out of the report and written where the user pointed us. No project is created,
//! no input registered, no task submitted and nothing persisted — a jar that was
//! only ever meant to become `.java` files should not leave a database behind.
//!
//! The run still happens on a worker thread under a cancellation token, because a
//! `--timeout` that cannot interrupt anything would be a promise the CLI cannot
//! keep.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use classveil_application::common::TaskStatus;
use classveil_application::dto::{DecompileOptions, InputSource};
use classveil_application::error::ApplicationError;
use classveil_application::oneshot::{OneshotDecompiler, OneshotReport, RecoveredSource};
use classveil_application::pipeline_engine::CancellationToken;
use classveil_application::source_export::{ExportSkip, ExportSkipReason, SourceExport};
use classveil_infrastructure::EphemeralContext;
use serde_json::{Value, json};

use super::HandlerResult;
use crate::cli::{DecompileCommand, OutputFormat};
use crate::error::{CliError, exit};
use crate::output::{self, CommandOutput, ev_diagnostic, ev_task_completed, ev_task_started};

/// How long a cancelled run may take to hand back what it already recovered. The
/// engine tests the token between classes, so this is a courtesy window rather
/// than a second timeout.
const SALVAGE_GRACE: Duration = Duration::from_secs(5);

/// Everything one run needs, gathered so the executor stays under the argument
/// limit and every caller states the same fields.
pub struct RunSpec<'a> {
    /// The class, JAR or directory to decompile.
    pub path: &'a Path,
    /// Pipeline options mapped from the flags (§8.4).
    pub options: DecompileOptions,
    /// Where to write the sources, when asked to.
    pub output_dir: Option<&'a Path>,
    /// Wall-clock bound before the run is cancelled.
    pub timeout: u64,
    /// Whether a partial result is an error (§15.2).
    pub require_complete: bool,
    /// Emit the line-oriented event stream (§7.4).
    pub jsonl: bool,
}

/// Routes a decompile subcommand.
pub fn dispatch(
    ctx: Arc<EphemeralContext>,
    command: &DecompileCommand,
    format: OutputFormat,
) -> HandlerResult {
    let args = match command {
        DecompileCommand::Class(a) | DecompileCommand::Jar(a) | DecompileCommand::Directory(a) => a,
    };
    let options = DecompileOptions {
        target_java_version: args.target_version,
        generate_source: true,
        generate_source_map: true,
        generate_quality_report: args.quality_report,
        partial_generation_policy: if args.require_complete {
            classveil_application::common::PartialGenerationPolicy::RequireComplete
        } else {
            classveil_application::common::PartialGenerationPolicy::AllowPartial
        },
    };
    execute(
        &ctx,
        &RunSpec {
            path: &args.path,
            options,
            output_dir: args.output_dir.as_deref(),
            timeout: args.timeout,
            require_complete: args.require_complete,
            jsonl: format == OutputFormat::Jsonl,
        },
    )
}

/// Runs the pipeline for one path, exports what it produced and maps the outcome
/// onto the exit-code contract (§8.2).
pub fn execute(ctx: &Arc<EphemeralContext>, spec: &RunSpec<'_>) -> HandlerResult {
    if !spec.path.exists() {
        return Err(CliError::new(
            "CV-APP-NOT-001",
            format!("input path '{}' does not exist", spec.path.display()),
            exit::INPUT,
        ));
    }
    let kind = kind_label(spec.path);
    let run_id = format!(
        "run-{:x}",
        classveil_application::common::Timestamp::now().as_unix_millis()
    );
    if !spec.jsonl {
        crate::output::progress(&format!("Decompiling {} ({kind})", spec.path.display()));
    } else {
        output::emit_event(ev_task_started(&run_id, &spec.path.display().to_string()));
    }

    let outcome = run_once(ctx, &run_id, spec);
    let (report, stopped) = match outcome {
        RunOutcome::Finished(report) => (report, None),
        // A run that blew its deadline can still hand back the classes it finished
        // before the token was set. For a decompiler those files are the point, so
        // they are written and the non-zero exit is reported alongside them.
        RunOutcome::Stopped { error, partial } => match partial {
            Some(report) if !report.units.is_empty() => (report, Some(error)),
            _ => return Err(error),
        },
    };

    // The sources are already in memory, so an export writes them directly: no
    // artifact listing to truncate at a page boundary and nothing to re-read.
    let export = spec
        .output_dir
        .map(|dir| (dir.to_path_buf(), report.export(dir)));

    if let Some(error) = stopped {
        return Err(with_export(error, export.as_ref()));
    }

    let data = envelope(&run_id, spec.path, &kind, &report, export.as_ref());
    let human = human_summary(
        &run_id,
        spec.path,
        &kind,
        &report,
        export.as_ref(),
        spec.jsonl,
    );
    let status = report.status;

    let out = match status {
        // A hard failure carries no usable result, so it goes out as an error
        // envelope with null data (§14.2).
        TaskStatus::Failed => {
            return Err(with_export(
                CliError::new(
                    "CV-APP-OPS-001",
                    format!(
                        "run {run_id} failed: {} class(es) could not be recovered",
                        report.failed_class_count
                    ),
                    exit::ANALYSIS,
                ),
                export.as_ref(),
            ));
        }
        TaskStatus::Cancelled => {
            return Err(with_export(
                CliError::new(
                    "CV-APP-OPS-002",
                    format!(
                        "run {run_id} was cancelled after {} unit(s)",
                        report.unit_count()
                    ),
                    exit::CANCELLED,
                ),
                export.as_ref(),
            ));
        }
        TaskStatus::ResourceLimited => {
            return Err(with_export(
                CliError::new(
                    "CV-APP-RES-001",
                    format!("run {run_id} stopped by a resource limit"),
                    exit::RESOURCE_LIMIT,
                ),
                export.as_ref(),
            ));
        }
        // A Partial run always says so in the envelope (§15.2, No False Pass): the
        // command succeeded, the recovery did not. `--require-complete` only decides
        // whether that honest answer also costs the caller a non-zero exit.
        TaskStatus::Partial => {
            let code = if spec.require_complete {
                exit::PARTIAL
            } else {
                exit::SUCCESS
            };
            CommandOutput::partial(data, human, code)
        }
        _ => CommandOutput::success(data, human),
    };

    if spec.jsonl {
        emit_run_events(&run_id, &report);
    }
    Ok(if spec.jsonl { out.streamed() } else { out })
}

/// How one run ended, separating "the pipeline answered" from "the caller stopped
/// waiting" — the latter still owes the user any sources it managed to produce.
enum RunOutcome {
    /// The pipeline reported a terminal outcome.
    Finished(OneshotReport),
    /// The run did not complete. `partial` carries what the pipeline recovered
    /// before it stopped, when it got the chance to say so.
    Stopped {
        error: CliError,
        partial: Option<OneshotReport>,
    },
}

/// Runs the pipeline on a worker thread so `--timeout` can actually stop it.
fn run_once(ctx: &Arc<EphemeralContext>, run_id: &str, spec: &RunSpec<'_>) -> RunOutcome {
    let token = CancellationToken::new();
    let (tx, rx) = mpsc::channel();
    let worker = Arc::clone(ctx);
    let path = spec.path.to_path_buf();
    let options = spec.options;
    let run_id = run_id.to_string();
    let worker_token = token.clone();
    thread::spawn(move || {
        let result =
            worker
                .decompiler()
                .decompile_with(&path, options, Some(&run_id), worker_token);
        // A failed send only means the caller gave up first; the run is over.
        let _ = tx.send(result);
    });

    match rx.recv_timeout(Duration::from_secs(spec.timeout.max(1))) {
        Ok(Ok(report)) => RunOutcome::Finished(report),
        // A hard pipeline error (unreadable input, rejected archive) produced no
        // units, so there is nothing to salvage from it.
        Ok(Err(error)) => RunOutcome::Stopped {
            error: CliError::from(error),
            partial: None,
        },
        Err(mpsc::RecvTimeoutError::Disconnected) => RunOutcome::Stopped {
            error: CliError::new(
                "CV-APP-OPS-001",
                "the decompilation thread ended without reporting".to_string(),
                exit::INTERNAL,
            ),
            partial: None,
        },
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // Ask the run to stop at its next class boundary, then wait briefly for
            // it to hand back the classes it already recovered. The process is about
            // to exit either way, so a worker that ignores the token dies with it
            // rather than leaving anything half-written behind.
            token.cancel();
            let error = CliError::from(ApplicationError::TimedOut);
            let partial = match rx.recv_timeout(SALVAGE_GRACE) {
                Ok(Ok(report)) => Some(report),
                _ => None,
            };
            RunOutcome::Stopped { error, partial }
        }
    }
}

/// Keeps an exit-path error as it is, except that files *were* written: saying how
/// many and where turns "it failed" into "it failed, and here is what it managed".
fn with_export(error: CliError, export: Option<&(PathBuf, SourceExport)>) -> CliError {
    match export {
        Some((dir, summary)) if summary.files > 0 => CliError {
            message: format!(
                "{}; {} recovered file(s) were written to {}",
                error.message,
                summary.files,
                dir.display()
            ),
            ..error
        },
        _ => error,
    }
}

/// Streams the run's findings and its terminal event (§7.4). No progress event is
/// emitted: the pipeline reports nothing until it finishes, and inventing interim
/// counts is exactly what §7.6 forbids.
fn emit_run_events(run_id: &str, report: &OneshotReport) {
    for finding in &report.diagnostics {
        output::emit_event(ev_diagnostic(
            finding.code.as_str(),
            &format!("{:?}", finding.severity),
            &finding.message,
        ));
    }
    output::emit_event(ev_task_completed(
        run_id,
        &format!("{:?}", report.status),
        // `success` mirrors the status only — never the exit code this run
        // returns under `--require-complete` (§7.4, M6-WF-07).
        output::status_success(report.status),
    ));
}

/// The stable machine-readable payload (§14.2).
fn envelope(
    run_id: &str,
    path: &Path,
    kind: &str,
    report: &OneshotReport,
    export: Option<&(PathBuf, SourceExport)>,
) -> Value {
    json!({
        "run_id": run_id,
        "input": path.display().to_string(),
        "kind": kind,
        "status": format!("{:?}", report.status),
        "classes": {
            "total": report.class_count,
            "completed": report.successful_class_count,
            "partial": report.partial_class_count,
            "failed": report.failed_class_count,
        },
        "units": report
            .units
            .iter()
            .map(unit_json)
            .collect::<Vec<_>>(),
        "exported_dir": export.map(|(dir, _)| dir.display().to_string()),
        "exported_count": export.map(|(_, summary)| summary.files),
        "export_skipped": export
            .map(|(_, summary)| summary.skipped.iter().map(skip_text).collect::<Vec<_>>()),
        "diagnostics": report
            .diagnostics
            .iter()
            .map(|d| json!({
                "code": d.code,
                "severity": format!("{:?}", d.severity),
                "message": d.message,
                "class_id": d.class_id,
                "method_id": d.method_id,
                "stage": d.stage,
                "bytecode_offset": d.bytecode_offset,
            }))
            .collect::<Vec<_>>(),
    })
}

fn unit_json(unit: &RecoveredSource) -> Value {
    json!({
        "file": unit.file_name,
        "package": unit.package,
        "status": format!("{:?}", unit.status),
        "lines": unit.source.lines().count(),
    })
}

/// Renders one skipped entry as a single line the human summary can print.
fn skip_text(skip: &ExportSkip) -> String {
    let reason = match &skip.reason {
        ExportSkipReason::BadName => "the name cannot be used as a file".to_string(),
        ExportSkipReason::Unreadable => "its content could not be read".to_string(),
        ExportSkipReason::ReadFailed(source) => format!("read failed ({source})"),
        ExportSkipReason::Clash => "it collides with a file already written".to_string(),
        ExportSkipReason::WriteFailed(source) => format!("write failed ({source})"),
    };
    format!("{}: {reason}", skip.name)
}

/// Labels the input shape the way the pipeline classified it (§3.2).
fn kind_label(path: &Path) -> String {
    match OneshotDecompiler::kind_of(path) {
        InputSource::ClassFile(_) => "class",
        InputSource::Archive(_) => "archive",
        InputSource::Directory(_) => "directory",
    }
    .to_string()
}

fn human_summary(
    run_id: &str,
    path: &Path,
    kind: &str,
    report: &OneshotReport,
    export: Option<&(PathBuf, SourceExport)>,
    jsonl: bool,
) -> String {
    let mut lines = vec![
        "Classveil Decompilation".to_string(),
        String::new(),
        format!("Run: {run_id}"),
        format!("Input: {} ({kind})", path.display()),
        format!("Status: {:?}", report.status),
        String::new(),
        "Classes:".to_string(),
        format!("  Total: {}", report.class_count),
        format!("  Completed: {}", report.successful_class_count),
        format!("  Partial: {}", report.partial_class_count),
        format!("  Failed: {}", report.failed_class_count),
    ];
    if let Some((dir, summary)) = export {
        lines.push(String::new());
        lines.push(format!(
            "Exported {} file(s) to {} ({} bytes)",
            summary.files,
            dir.display(),
            summary.bytes
        ));
        if !jsonl {
            for skip in &summary.skipped {
                lines.push(format!("  skipped {}", skip_text(skip)));
            }
        }
    }
    if !report.diagnostics.is_empty() {
        lines.push(String::new());
        lines.push(format!("Diagnostics: {}", report.diagnostics.len()));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error() -> CliError {
        CliError::new(
            "CV-APP-OPS-003",
            "the run exceeded its time limit",
            exit::ANALYSIS,
        )
    }

    /// The exit code and stable code belong to the failure, not to how much was
    /// salvaged — only the message may grow.
    #[test]
    fn a_stopped_run_still_reports_the_files_it_wrote() {
        let base = CliError {
            retryable: true,
            ..error()
        };
        let written = (
            PathBuf::from("/out"),
            SourceExport {
                files: 3,
                bytes: 120,
                skipped: Vec::new(),
            },
        );
        let merged = with_export(base.clone(), Some(&written));
        assert_eq!(merged.code, "CV-APP-OPS-003");
        assert_eq!(merged.exit_code, exit::ANALYSIS);
        assert!(merged.retryable);
        assert_eq!(
            merged.message,
            "the run exceeded its time limit; 3 recovered file(s) were written to /out"
        );
    }

    #[test]
    fn a_run_that_wrote_nothing_says_so_nothing() {
        let empty = (
            PathBuf::from("/out"),
            SourceExport {
                files: 0,
                bytes: 0,
                skipped: Vec::new(),
            },
        );
        assert_eq!(with_export(error(), Some(&empty)).message, error().message);
        assert_eq!(with_export(error(), None).message, error().message);
    }
}
