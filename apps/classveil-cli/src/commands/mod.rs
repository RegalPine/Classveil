//! Command dispatcher: routes parsed commands to per-domain handlers
//! (JRX-M5-WF-109 §2, §20). Each handler returns a [`CommandOutput`] or a
//! [`CliError`]; none of them prints, so stdout/stderr policy stays central.

use classveil_application::bootstrap::DatabasePort;
use classveil_infrastructure::ApplicationContext;
use serde_json::json;

use crate::cli::{
    AnalyzeCommand, ArtifactCommand, Commands, ConfigCommand, DecompileCommand, DiagnosticCommand,
    ImportCommand, InputCommand, OutputFormat, ProjectCommand, ResultCommand, TaskCommand,
};
use crate::error::CliError;
use crate::output::{CommandOutput, to_data};

pub mod analysis;
pub mod artifact;
pub mod config;
pub mod decompile;
pub mod input;
pub mod project;
pub mod result;
pub mod task;

/// A handler result.
pub type HandlerResult = Result<CommandOutput, CliError>;

/// The stable dotted command label used in the JSON envelope `command` field.
pub fn label(command: &Commands) -> String {
    match command {
        Commands::Version => "version".into(),
        Commands::Init => "init".into(),
        Commands::Doctor => "doctor".into(),
        Commands::Inspect { .. } => "inspect".into(),
        Commands::Report { .. } => "report".into(),
        Commands::Import { command } => format!(
            "import.{}",
            match command {
                ImportCommand::Class(_) => "class",
                ImportCommand::Jar(_) => "jar",
                ImportCommand::Directory(_) => "directory",
            }
        ),
        Commands::Analyze { command } => format!(
            "analyze.{}",
            match command {
                AnalyzeCommand::Class(_) => "class",
                AnalyzeCommand::Jar(_) => "jar",
                AnalyzeCommand::Directory(_) => "directory",
            }
        ),
        Commands::Project { command } => format!(
            "project.{}",
            match command {
                ProjectCommand::Create { .. } => "create",
                ProjectCommand::List { .. } => "list",
                ProjectCommand::Show { .. } => "show",
                ProjectCommand::Delete { .. } => "delete",
            }
        ),
        Commands::Input { command } => format!(
            "input.{}",
            match command {
                InputCommand::Inspect { .. } => "inspect",
                InputCommand::Validate { .. } => "validate",
            }
        ),
        Commands::Decompile { command } => format!(
            "decompile.{}",
            match command {
                DecompileCommand::Class(_) => "class",
                DecompileCommand::Jar(_) => "jar",
                DecompileCommand::Directory(_) => "directory",
            }
        ),
        Commands::Task { command } => format!(
            "task.{}",
            match command {
                TaskCommand::List { .. } => "list",
                TaskCommand::Show { .. } => "show",
                TaskCommand::Cancel { .. } => "cancel",
                TaskCommand::Retry { .. } => "retry",
            }
        ),
        Commands::Result { command } => format!(
            "result.{}",
            match command {
                ResultCommand::List { .. } => "list",
                ResultCommand::Show { .. } => "show",
                ResultCommand::Inspect { .. } => "inspect",
            }
        ),
        Commands::Artifact { command } => format!(
            "artifact.{}",
            match command {
                ArtifactCommand::List { .. } => "list",
                ArtifactCommand::Show { .. } => "show",
                ArtifactCommand::Export { .. } => "export",
                ArtifactCommand::Verify { .. } => "verify",
            }
        ),
        Commands::Diagnostic { command } => format!(
            "diagnostic.{}",
            match command {
                DiagnosticCommand::List { .. } => "list",
                DiagnosticCommand::Show { .. } => "show",
                DiagnosticCommand::Count { .. } => "count",
                DiagnosticCommand::Export { .. } => "export",
            }
        ),
        Commands::Config { command } => format!(
            "config.{}",
            match command {
                ConfigCommand::Show => "show",
                ConfigCommand::Validate => "validate",
                ConfigCommand::Path => "path",
            }
        ),
    }
}

/// Dispatches one command against a live application context.
pub fn dispatch(
    ctx: &ApplicationContext,
    command: &Commands,
    format: OutputFormat,
) -> HandlerResult {
    match command {
        Commands::Version => version(ctx),
        Commands::Init => analysis::init(ctx),
        Commands::Doctor => doctor(ctx),
        Commands::Project { command } => project::dispatch(ctx, command),
        Commands::Import { command } => analysis::import(ctx, command),
        Commands::Input { command } => input::dispatch(ctx, command),
        Commands::Inspect { path, project } => analysis::inspect(ctx, path, project),
        Commands::Decompile { command } => decompile::dispatch(ctx, command, format),
        Commands::Analyze { command } => {
            analysis::analyze(ctx, command, format == OutputFormat::Jsonl)
        }
        Commands::Task { command } => task::dispatch(ctx, command),
        Commands::Result { command } => result::dispatch(ctx, command),
        Commands::Artifact { command } => artifact::dispatch(ctx, command),
        Commands::Report {
            project,
            task,
            output_file,
        } => analysis::report(
            ctx,
            project.as_deref(),
            task.as_deref(),
            output_file.as_ref(),
        ),
        Commands::Diagnostic { command } => diagnostic(ctx, command),
        Commands::Config { command } => config::dispatch(ctx, command),
    }
}

/// `classveil version` — the shared build metadata (§3.1).
fn version(_ctx: &ApplicationContext) -> HandlerResult {
    let info = classveil_infrastructure::build_info();
    Ok(CommandOutput::success(to_data(&info), info.to_display()))
}

/// `classveil doctor` — environment and startup health (§3.1, §4.3).
fn doctor(ctx: &ApplicationContext) -> HandlerResult {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let target = classveil_infrastructure::build_info().target;
    let data = json!({
        "healthy": true,
        "platform": { "os": os, "architecture": arch, "target": target },
        "schema_version": ctx.database.schema_version(),
        "paths": paths_json(&ctx.paths),
    });
    Ok(CommandOutput::success(
        data.clone(),
        format!(
            "Doctor: healthy\n  platform:   {os} ({arch})\n  target:     {target}\n  schema:     v{}\n  data root:  {}",
            ctx.database.schema_version(),
            ctx.paths.root.display()
        ),
    ))
}

/// Renders the resolved paths for `config path` and `doctor` (§13.3).
pub(crate) fn paths_json(
    paths: &classveil_application::bootstrap::ApplicationPaths,
) -> serde_json::Value {
    json!({
        "data_root": paths.root.display().to_string(),
        "config_dir": paths.config.display().to_string(),
        "database": paths.database.display().to_string(),
        "artifacts": paths.artifacts.display().to_string(),
        "logs": paths.logs.display().to_string(),
    })
}

/// `classveil diagnostic ...` dispatch (§12).
fn diagnostic(ctx: &ApplicationContext, command: &DiagnosticCommand) -> HandlerResult {
    use classveil_application::common::{DiagnosticId as AppDiagnosticId, TaskId as AppTaskId};
    match command {
        DiagnosticCommand::List {
            task,
            severity,
            limit,
        } => diagnostic_list(
            ctx,
            &AppTaskId::from(task.as_str()),
            severity.as_deref(),
            *limit,
        ),
        DiagnosticCommand::Show { id } => diagnostic_show(ctx, &AppDiagnosticId::from(id.as_str())),
        DiagnosticCommand::Count { task } => diagnostic_count(ctx, &AppTaskId::from(task.as_str())),
        DiagnosticCommand::Export {
            task,
            format,
            output_file,
        } => diagnostic_export(
            ctx,
            &AppTaskId::from(task.as_str()),
            format,
            output_file.as_ref(),
        ),
    }
}

// Diagnostic handlers are declared here to keep the (small) command surface
// cohesive; they reuse `crate::common` id helpers and the diagnostics service.
use classveil_application::common::DiagnosticId;
use classveil_application::diagnostics::{
    DiagnosticCounts, DiagnosticExportFormat, DiagnosticExportRequest, DiagnosticFilter,
    DiagnosticQuery,
};

fn diagnostic_list(
    ctx: &ApplicationContext,
    task: &classveil_application::common::TaskId,
    severity: Option<&str>,
    limit: u32,
) -> HandlerResult {
    let mut filter = DiagnosticFilter {
        task_id: Some(task.clone()),
        ..Default::default()
    };
    if let Some(sev) = severity {
        for token in sev.split(',') {
            let parsed =
                classveil_application::diagnostics::DiagnosticSeverity::parse(token.trim())
                    .ok_or_else(|| {
                        CliError::new(
                            "CV-APP-DIA-001",
                            format!("unknown severity '{token}'"),
                            crate::error::exit::INVALID_ARGS,
                        )
                    })?;
            filter.severities.push(parsed);
        }
    }
    let page = ctx
        .services
        .diagnostics_application
        .query(DiagnosticQuery {
            filter,
            pagination: classveil_application::common::PageRequest::first(limit),
            ..Default::default()
        })
        .map_err(CliError::from)?;
    Ok(CommandOutput::success(
        to_data(&page),
        format!(
            "{} diagnostic(s) for task {task} (total {})",
            page.items.len(),
            page.total
        ),
    ))
}

fn diagnostic_show(ctx: &ApplicationContext, id: &DiagnosticId) -> HandlerResult {
    let found = ctx
        .services
        .diagnostics_application
        .get(id)
        .map_err(CliError::from)?
        .ok_or_else(|| {
            CliError::new(
                "CV-APP-NOT-001",
                format!("diagnostic '{id}' does not exist"),
                crate::error::exit::NOT_FOUND,
            )
        })?;
    Ok(CommandOutput::success(
        to_data(&found),
        format!("[{:?}] {id}: {}", found.severity, found.message),
    ))
}

fn diagnostic_count(
    ctx: &ApplicationContext,
    task: &classveil_application::common::TaskId,
) -> HandlerResult {
    let counts = ctx
        .services
        .diagnostics_application
        .count(DiagnosticFilter {
            task_id: Some(task.clone()),
            ..Default::default()
        })
        .map_err(CliError::from)?;
    Ok(CommandOutput::success(
        counts_json(&counts),
        format!(
            "diagnostics for {task}: total {} (fatal {} error {} warning {} info {} trace {})",
            counts.total, counts.fatal, counts.error, counts.warning, counts.info, counts.trace
        ),
    ))
}

fn diagnostic_export(
    ctx: &ApplicationContext,
    task: &classveil_application::common::TaskId,
    format: &str,
    output: Option<&std::path::PathBuf>,
) -> HandlerResult {
    let fmt = match format {
        "json" => DiagnosticExportFormat::Json,
        "json-lines" | "jsonl" => DiagnosticExportFormat::JsonLines,
        "text" => DiagnosticExportFormat::Text,
        other => {
            return Err(CliError::new(
                "CV-APP-DIA-002",
                format!("unknown export format '{other}'"),
                crate::error::exit::INVALID_ARGS,
            ));
        }
    };
    let reference = ctx
        .services
        .diagnostics_application
        .export(DiagnosticExportRequest {
            task_id: task.clone(),
            format: fmt,
            filter: DiagnosticFilter {
                task_id: Some(task.clone()),
                ..Default::default()
            },
        })
        .map_err(CliError::from)?;

    // Materialise the report at `--output` when requested by reading the just
    // published artifact back through the Artifact Service (§11).
    if let Some(path) = output {
        let mut reader = ctx
            .services
            .artifact_application
            .open(&reference.artifact_id)
            .map_err(CliError::from)?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut reader, &mut bytes).map_err(|source| {
            CliError::new(
                "CV-APP-ART-001",
                format!("failed to read diagnostic report: {source}"),
                crate::error::exit::ARTIFACT,
            )
        })?;
        std::fs::write(path, bytes).map_err(|source| {
            CliError::new(
                "CV-APP-STO-001",
                format!("failed to write '{}': {source}", path.display()),
                crate::error::exit::ARTIFACT,
            )
        })?;
    }

    let data = json!({
        "artifact": to_data(&reference),
        "written_to": output.map(|p| p.display().to_string()),
    });
    Ok(CommandOutput::success(
        data,
        format!(
            "Exported {} diagnostics to artifact {}{}",
            reference.display_name.as_str(),
            reference.artifact_id,
            output
                .map(|p| format!(" (file: {})", p.display()))
                .unwrap_or_default()
        ),
    ))
}

fn counts_json(counts: &DiagnosticCounts) -> serde_json::Value {
    json!({
        "total": counts.total,
        "fatal": counts.fatal,
        "error": counts.error,
        "warning": counts.warning,
        "info": counts.info,
        "trace": counts.trace,
    })
}
