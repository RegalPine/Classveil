//! Command dispatcher: routes parsed commands to their handlers (JRX-M5-WF-109
//! §2, §20). Each handler returns a [`CommandOutput`] or a [`CliError`]; none of
//! them prints, so stdout/stderr policy stays central.
//!
//! Two composition roots, two dispatchers. `decompile`, `analyze` and `inspect`
//! run one-shot against the pipeline and persist nothing; `version`, `doctor` and
//! `config` report the persisted environment, so they need the full context.
//! Keeping the split at the dispatch boundary is what lets a decompilation happen
//! without a database being opened for it.

use classveil_application::bootstrap::DatabasePort;
use classveil_infrastructure::{ApplicationContext, EphemeralContext};
use serde_json::json;

use crate::cli::{AnalyzeCommand, Commands, ConfigCommand, DecompileCommand, OutputFormat};
use crate::error::CliError;
use crate::output::{CommandOutput, to_data};

pub mod analysis;
pub mod config;
pub mod decompile;

/// A handler result.
pub type HandlerResult = Result<CommandOutput, CliError>;

/// The stable dotted command label used in the JSON envelope `command` field.
pub fn label(command: &Commands) -> String {
    match command {
        Commands::Version => "version".into(),
        Commands::Doctor => "doctor".into(),
        Commands::Inspect { .. } => "inspect".into(),
        Commands::Decompile { command } => format!(
            "decompile.{}",
            match command {
                DecompileCommand::Class(_) => "class",
                DecompileCommand::Jar(_) => "jar",
                DecompileCommand::Directory(_) => "directory",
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

/// Whether a command has to reach the persisted environment.
///
/// `doctor` and `config` exist to describe the data root, the schema and the
/// resolved paths, so they boot the whole application. Everything that produces
/// Java from class bytes does not, and must not pay for it.
#[must_use]
pub fn needs_store(command: &Commands) -> bool {
    !matches!(
        command,
        Commands::Decompile { .. } | Commands::Analyze { .. } | Commands::Inspect { .. }
    )
}

/// Dispatches one one-shot command against the store-free context.
pub fn dispatch_oneshot(
    ctx: std::sync::Arc<EphemeralContext>,
    command: &Commands,
    format: OutputFormat,
) -> HandlerResult {
    match command {
        Commands::Decompile { command } => decompile::dispatch(ctx, command, format),
        Commands::Analyze { command } => analysis::analyze(ctx, command, format),
        Commands::Inspect { path } => analysis::inspect(&ctx, path),
        other => Err(store_only(other)),
    }
}

/// Dispatches one command that reports on the persisted environment.
pub fn dispatch_stored(
    ctx: &ApplicationContext,
    command: &Commands,
    _format: OutputFormat,
) -> HandlerResult {
    match command {
        Commands::Version => version(ctx),
        Commands::Doctor => doctor(ctx),
        Commands::Config { command } => config::dispatch(ctx, command),
        other => Err(one_shot_only(other)),
    }
}

/// A one-shot command reached the stored dispatcher. `main` routes by
/// [`needs_store`], so this is a wiring fault rather than a user error.
fn one_shot_only(command: &Commands) -> CliError {
    CliError::new(
        "CV-APP-OPS-001",
        format!(
            "'{}' runs one-shot and must not be dispatched against the stored application",
            label(command)
        ),
        crate::error::exit::GENERAL,
    )
}

/// A stored command reached the one-shot dispatcher; see [`one_shot_only`].
fn store_only(command: &Commands) -> CliError {
    CliError::new(
        "CV-APP-OPS-001",
        format!(
            "'{}' reports the persisted environment and needs the full application",
            label(command)
        ),
        crate::error::exit::GENERAL,
    )
}

/// `classveil version` — the shared build metadata (§3.1).
fn version(_ctx: &ApplicationContext) -> HandlerResult {
    let info = crate::build_info();
    Ok(CommandOutput::success(to_data(&info), info.to_display()))
}

/// `classveil doctor` — environment and startup health (§3.1, §4.3).
fn doctor(ctx: &ApplicationContext) -> HandlerResult {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let target = crate::build_info().target;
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
