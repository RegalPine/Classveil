//! `classveil inspect | analyze` handlers (M6-WF-04 CLI contract, JRX-TECH-014
//! §4.2/§4.6).
//!
//! Both run one-shot. `inspect` answers "what is in this file" from the input
//! scanner alone — the scan is the Application-facing summary of what the pipeline
//! will parse, and nothing about it needs to survive the process. `analyze` is the
//! same decompilation engine under a named, closed option profile (§4.6), so a
//! capability string never reaches the engine verbatim.

use std::path::Path;
use std::sync::Arc;

use classveil_application::dto::DecompileOptions;
use classveil_infrastructure::EphemeralContext;
use serde_json::json;

use super::HandlerResult;
use crate::cli::{AnalysisProfile, AnalyzeCommand, OutputFormat};
use crate::commands::decompile::{RunSpec, execute};
use crate::error::{CliError, exit};
use crate::output::{CommandOutput, to_data};

/// How many entries one `inspect` lists before summarising the rest.
const INSPECT_SAMPLE: usize = 25;

/// `classveil inspect <path>` (§4.2): the structure summary of a class, archive or
/// directory, with no registration and nothing written.
pub fn inspect(ctx: &EphemeralContext, path: &Path) -> HandlerResult {
    if !path.exists() {
        return Err(CliError::new(
            "CV-APP-NOT-001",
            format!("input path '{}' does not exist", path.display()),
            exit::INPUT,
        ));
    }
    let manifest = ctx.decompiler().scan(path).map_err(CliError::from)?;
    let entries = manifest
        .entries
        .iter()
        .take(INSPECT_SAMPLE)
        .map(|entry| {
            json!({
                "binary_name": entry.binary_name,
                "size": entry.content_size,
                "status": format!("{:?}", entry.status),
                "locator": to_data(&entry.source_locator),
            })
        })
        .collect::<Vec<_>>();
    let data = json!({
        "input": path.display().to_string(),
        "source_hash": manifest.source_hash.as_ref().map(to_data),
        "total_entries": manifest.total_entries,
        "class_entries": manifest.class_entry_count,
        "rejected_entries": manifest.rejected_entries,
        "warnings": manifest
            .warnings
            .iter()
            .map(|w| json!({ "code": w.code, "message": w.message }))
            .collect::<Vec<_>>(),
        "entries": entries,
        "listed": manifest.entries.len().min(INSPECT_SAMPLE),
    });
    let human = format!(
        "Inspect {}\n  entries:  {}\n  classes:  {}\n  rejected: {}\n  listed:   {}{}",
        path.display(),
        manifest.total_entries,
        manifest.class_entry_count,
        manifest.rejected_entries,
        manifest.entries.len().min(INSPECT_SAMPLE),
        if manifest.entries.len() > INSPECT_SAMPLE {
            format!(" of {}", manifest.entries.len())
        } else {
            String::new()
        }
    );
    Ok(CommandOutput::success(data, human))
}

/// `classveil analyze class|jar|directory ...` (§4.6): the pipeline runs under a
/// closed profile mapping and the recovered sources are reported, not exported.
pub fn analyze(
    ctx: Arc<EphemeralContext>,
    command: &AnalyzeCommand,
    format: OutputFormat,
) -> HandlerResult {
    let args = match command {
        AnalyzeCommand::Class(a) | AnalyzeCommand::Jar(a) | AnalyzeCommand::Directory(a) => a,
    };
    let options = profile_options(args.profile);
    execute(
        &ctx,
        &RunSpec {
            path: &args.path,
            options,
            output_dir: None,
            timeout: args.timeout,
            // A profiled analysis reports what it found; it never upgrades or
            // downgrades the run's own honesty about being partial.
            require_complete: false,
            jsonl: format == OutputFormat::Jsonl,
        },
    )
}

/// The frozen profile → options mapping (documented in cli-contract-v1.md).
fn profile_options(profile: AnalysisProfile) -> DecompileOptions {
    match profile {
        AnalysisProfile::Quick => DecompileOptions {
            generate_source: false,
            generate_source_map: false,
            generate_quality_report: true,
            ..Default::default()
        },
        AnalysisProfile::Standard => DecompileOptions {
            generate_source: true,
            generate_source_map: false,
            generate_quality_report: true,
            ..Default::default()
        },
        AnalysisProfile::Deep => DecompileOptions {
            generate_source: true,
            generate_source_map: true,
            generate_quality_report: true,
            ..Default::default()
        },
    }
}
