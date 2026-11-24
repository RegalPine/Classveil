//! `classveil config ...` handlers (JRX-M5-WF-109 §13).

use classveil_infrastructure::ApplicationContext;

use super::{HandlerResult, paths_json};
use crate::cli::ConfigCommand;
use crate::error::CliError;
use crate::output::{CommandOutput, to_data};

/// Routes a config subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &ConfigCommand) -> HandlerResult {
    match command {
        ConfigCommand::Show => show(ctx),
        ConfigCommand::Validate => validate(ctx),
        ConfigCommand::Path => path(ctx),
    }
}

/// §13.1 — the resolved configuration. No secret fields exist today, but the
/// presentation is deliberately a plain view rather than an internal dump.
pub fn show(ctx: &ApplicationContext) -> HandlerResult {
    let config = ctx
        .services
        .configuration
        .get_configuration()
        .map_err(CliError::from)?;
    let human = format!(
        "Config\n  log level:    {}\n  console logs: {}\n  file logs:    {}",
        config.logging.level, config.logging.console_enabled, config.logging.file_enabled
    );
    Ok(CommandOutput::success(to_data(&config), human))
}

/// §13.2 — validate the current configuration.
pub fn validate(ctx: &ApplicationContext) -> HandlerResult {
    let config = ctx
        .services
        .configuration
        .get_configuration()
        .map_err(CliError::from)?;
    ctx.services
        .configuration
        .validate_configuration(&config)
        .map_err(CliError::from)?;
    Ok(CommandOutput::success(
        serde_json::json!({ "valid": true }),
        "Configuration is valid.",
    ))
}

/// §13.3 — resolved platform paths.
pub fn path(ctx: &ApplicationContext) -> HandlerResult {
    let data = paths_json(&ctx.paths);
    let human = format!(
        "Paths\n  data root: {}\n  config:    {}\n  database:  {}\n  artifacts: {}\n  logs:      {}",
        ctx.paths.root.display(),
        ctx.paths.config.display(),
        ctx.paths.database.display(),
        ctx.paths.artifacts.display(),
        ctx.paths.logs.display()
    );
    Ok(CommandOutput::success(data, human))
}
