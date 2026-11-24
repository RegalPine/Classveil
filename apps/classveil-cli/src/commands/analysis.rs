//! `classveil init | import | inspect | analyze | report` handlers
//! (M6-WF-04 CLI contract freeze, JRX-TECH-014 §4.2/§4.3/§4.6).
//!
//! Like every other command these are thin product entries over the shared
//! Application Services: `init` reports the environment the bootstrap already
//! built, `import`/`inspect` drive the Input service register-validate-scan
//! chain, `analyze` submits the same pipeline under a named, closed option
//! profile (§4.6) and `report` composes result + diagnostic counts through
//! the Result and Diagnostics services, publishing via the Artifact service.

use std::io::Read;
use std::path::PathBuf;

use classveil_application::artifact::{ArtifactQuery, ArtifactReference, ArtifactStatus};
use classveil_application::bootstrap::DatabasePort;
use classveil_application::common::{PageRequest, ProjectId, TaskId, TaskStatus};
use classveil_application::diagnostics::{
    DiagnosticExportFormat, DiagnosticExportRequest, DiagnosticFilter,
};
use classveil_application::dto::{DecompileOptions, InputSource, RegisterInputRequest};
use classveil_application::input::{InputScanOptions, ScanInputRequest};
use classveil_infrastructure::ApplicationContext;
use serde_json::json;

use super::HandlerResult;
use crate::cli::{AnalysisProfile, AnalyzeCommand, ImportArgs, ImportCommand};
use crate::commands::paths_json;
use crate::error::{CliError, exit};
use crate::output::{CommandOutput, to_data};

/// `classveil init` — the bootstrap already created directories, migrated the
/// schema and prepared artifact storage; `init` makes that explicit and
/// inspectable (§4.2, §12; it is idempotent by construction).
pub fn init(ctx: &ApplicationContext) -> HandlerResult {
    let data = json!({
        "initialized": true,
        "schema_version": ctx.database.schema_version(),
        "paths": paths_json(&ctx.paths),
    });
    Ok(CommandOutput::success(
        data,
        format!(
            "Initialized Classveil data environment.\n  schema: v{}\n  root:   {}",
            ctx.database.schema_version(),
            ctx.paths.root.display()
        ),
    ))
}

/// `classveil import class|jar|directory ...` (§4.3): register, validate and
/// scan — no task is created.
pub fn import(ctx: &ApplicationContext, command: &ImportCommand) -> HandlerResult {
    let (kind, args) = match command {
        ImportCommand::Class(a) => (SourceKind::Class, a),
        ImportCommand::Jar(a) => (SourceKind::Archive, a),
        ImportCommand::Directory(a) => (SourceKind::Directory, a),
    };
    let args = ImportArgs {
        path: args.path.clone(),
        project: args.project.clone(),
    };
    run_import(ctx, kind, &args)
}

pub(crate) enum SourceKind {
    Class,
    Archive,
    Directory,
}

pub(crate) fn source(kind: &SourceKind, path: &std::path::Path) -> InputSource {
    match kind {
        SourceKind::Class => InputSource::ClassFile(path.to_path_buf()),
        SourceKind::Archive => InputSource::Archive(path.to_path_buf()),
        SourceKind::Directory => InputSource::Directory(path.to_path_buf()),
    }
}

pub(crate) fn require_path(path: &std::path::Path) -> Result<(), CliError> {
    if path.exists() {
        Ok(())
    } else {
        Err(CliError::new(
            "CV-APP-NOT-001",
            format!("input path '{}' does not exist", path.display()),
            exit::INPUT,
        ))
    }
}

fn run_import(ctx: &ApplicationContext, kind: SourceKind, args: &ImportArgs) -> HandlerResult {
    require_path(&args.path)?;
    let services = &ctx.services;
    let input = services
        .input
        .register_input(RegisterInputRequest {
            project_id: ProjectId::from(args.project.as_str()),
            source: source(&kind, &args.path),
            options: Default::default(),
        })
        .map_err(CliError::from)?;
    services
        .input
        .validate_input(&input.id)
        .map_err(CliError::from)?;
    let scan = services
        .input
        .scan(ScanInputRequest {
            input_id: input.id.clone(),
            options: InputScanOptions::default(),
        })
        .map_err(CliError::from)?;
    let data = json!({
        "input": to_data(&input),
        "scan": to_data(&scan),
    });
    Ok(CommandOutput::success(
        data,
        format!(
            "Imported {} as input {} ({} entries, {} classes, scan {:?})",
            args.path.display(),
            input.id,
            scan.total_entries,
            scan.class_entries,
            scan.status
        ),
    ))
}

/// `classveil inspect <path> --project P` (§4.2): structure via the input
/// scan layer. The scan is the Application-facing summary of what M1 will
/// parse; the CLI never parses class files itself (§2.2).
pub fn inspect(ctx: &ApplicationContext, path: &std::path::Path, project: &str) -> HandlerResult {
    require_path(path)?;
    let kind = if path.is_dir() {
        SourceKind::Directory
    } else {
        let archive = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "jar" | "zip" | "war" | "ear"
                )
            });
        if archive {
            SourceKind::Archive
        } else {
            SourceKind::Class
        }
    };
    let args = ImportArgs {
        path: path.to_path_buf(),
        project: project.to_string(),
    };
    run_import(ctx, kind, &args)
}

/// `classveil analyze class|jar|directory ...` (§4.6): the pipeline runs under
/// a closed profile mapping — capability strings never reach the engine.
pub fn analyze(ctx: &ApplicationContext, command: &AnalyzeCommand, jsonl: bool) -> HandlerResult {
    let (kind, args) = match command {
        AnalyzeCommand::Class(a) => (SourceKind::Class, a),
        AnalyzeCommand::Jar(a) => (SourceKind::Archive, a),
        AnalyzeCommand::Directory(a) => (SourceKind::Directory, a),
    };
    let options = profile_options(args.profile);
    let decompile_args = crate::cli::DecompileArgs {
        path: args.path.clone(),
        project: args.project.clone(),
        output_dir: None,
        target_version: None,
        quality_report: true,
        require_complete: false,
        timeout: args.timeout,
    };
    super::decompile::run_with_options(ctx, kind, &decompile_args, Some(options), jsonl)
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

/// `classveil report [--project P | --task T] [--output-file F]` (§4.2):
/// composes the task result summary with diagnostic counts and publishes the
/// diagnostic report as an Artifact through the Diagnostics service.
pub fn report(
    ctx: &ApplicationContext,
    project: Option<&str>,
    task: Option<&str>,
    output_file: Option<&PathBuf>,
) -> HandlerResult {
    if project.is_none() && task.is_none() {
        return Err(CliError::new(
            "CV-APP-VAL-001",
            "report needs --project or --task",
            exit::INVALID_ARGS,
        ));
    }
    let services = &ctx.services;

    // Resolve the task: explicit --task wins; otherwise the newest listed.
    let task_id = match task {
        Some(t) => TaskId::from(t),
        None => {
            let page = services
                .task
                .list_tasks(
                    &ProjectId::from(project.unwrap_or_default()),
                    PageRequest::first(1),
                )
                .map_err(CliError::from)?;
            page.items.first().map(|t| t.id.clone()).ok_or_else(|| {
                CliError::new(
                    "CV-APP-NOT-001",
                    "the project has no tasks to report on",
                    exit::NOT_FOUND,
                )
            })?
        }
    };

    let task_dto = services.task.get_task(&task_id).map_err(CliError::from)?;
    if task_dto.status == TaskStatus::Running || task_dto.status == TaskStatus::Cancelling {
        // A live task has no authoritative report yet — say so, don't half-report.
        return Err(CliError::new(
            "CV-APP-OPS-001",
            format!(
                "task {task_id} is still {:?}; no report available",
                task_dto.status
            ),
            exit::GENERAL,
        ));
    }

    let rich = services
        .result_rich
        .get_task_result(&task_id)
        .map_err(CliError::from)?;
    let counts = services
        .diagnostics_application
        .count(DiagnosticFilter {
            task_id: Some(task_id.clone()),
            ..Default::default()
        })
        .map_err(CliError::from)?;
    let artifacts = services
        .artifact_application
        .list(&task_id, ArtifactQuery::default())
        .map_err(CliError::from)?;

    // Publish the machine-readable report through the artifact pipeline
    // (same service call as `diagnostic export --format json`).
    let reference: ArtifactReference = services
        .diagnostics_application
        .export(DiagnosticExportRequest {
            task_id: task_id.clone(),
            format: DiagnosticExportFormat::Json,
            filter: DiagnosticFilter {
                task_id: Some(task_id.clone()),
                ..Default::default()
            },
        })
        .map_err(CliError::from)?;

    let mut written_to: Option<String> = None;
    if let Some(path) = output_file {
        let mut reader = services
            .artifact_application
            .open(&reference.artifact_id)
            .map_err(CliError::from)?;
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).map_err(|source| {
            CliError::new(
                "CV-APP-ART-001",
                format!("failed to read report artifact: {source}"),
                exit::STORAGE,
            )
        })?;
        std::fs::write(path, bytes).map_err(|source| {
            CliError::new(
                "CV-APP-STO-001",
                format!("failed to write '{}': {source}", path.display()),
                exit::STORAGE,
            )
        })?;
        written_to = Some(path.display().to_string());
    }

    let available = artifacts
        .items
        .iter()
        .filter(|a| a.status == ArtifactStatus::Available)
        .count();
    let data = json!({
        "task": to_data(&task_dto),
        "result": rich.as_ref().map(|r| to_data(&classveil_application::result::TaskResultDto::from(r))).unwrap_or(serde_json::Value::Null),
        "diagnostic_counts": {
            "total": counts.total, "fatal": counts.fatal, "error": counts.error,
            "warning": counts.warning, "info": counts.info, "trace": counts.trace,
        },
        "artifacts": { "listed": artifacts.items.len(), "available": available },
        "report_artifact": reference.artifact_id.to_string(),
        "written_to": written_to,
    });
    let human = format!(
        "Report for task {task_id}: status {:?}, diagnostics {} (fatal {} error {} warning {}), artifacts {} available of {}\nreport artifact: {}",
        task_dto.status,
        counts.total,
        counts.fatal,
        counts.error,
        counts.warning,
        available,
        artifacts.items.len(),
        reference.artifact_id
    );
    Ok(CommandOutput::success(data, human))
}
