//! `classveil input ...` handlers (JRX-M5-WF-109 §7).

use std::path::Path;

use classveil_application::common::ProjectId;
use classveil_application::dto::{InputSource, RegisterInputRequest};
use classveil_application::input::{InputScanOptions, ScanInputRequest};
use classveil_infrastructure::ApplicationContext;

use super::HandlerResult;
use crate::cli::InputCommand;
use crate::error::CliError;
use crate::output::{CommandOutput, to_data};

/// Classifies a path into an input source by extension/type (§7.1).
fn source_for(path: &Path) -> InputSource {
    if path.is_dir() {
        return InputSource::Directory(path.to_path_buf());
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some("jar") | Some("zip") => InputSource::Archive(path.to_path_buf()),
        _ => InputSource::ClassFile(path.to_path_buf()),
    }
}

/// Routes an input subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &InputCommand) -> HandlerResult {
    let services = &ctx.services;
    let (project, path) = match command {
        InputCommand::Inspect { project, path } | InputCommand::Validate { project, path } => {
            (project, path)
        }
    };
    if !path.exists() {
        return Err(CliError::from(
            classveil_application::error::ApplicationError::NotFound {
                entity: "input path",
                id: path.display().to_string(),
            },
        ));
    }
    let input = services
        .input
        .register_input(RegisterInputRequest {
            project_id: ProjectId::from(project.as_str()),
            source: source_for(path),
            options: Default::default(),
        })
        .map_err(CliError::from)?;

    match command {
        InputCommand::Validate { .. } => {
            let validated = services
                .input
                .validate_input(&input.id)
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                to_data(&validated),
                format!("Input {} validated: {:?}", validated.id, validated.status),
            ))
        }
        InputCommand::Inspect { .. } => {
            let validated = services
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
            let data = serde_json::json!({
                "input": to_data(&validated),
                "scan": to_data(&scan),
            });
            Ok(CommandOutput::success(
                data,
                format!(
                    "Inspect {}\n  type: {:?}\n  entries: {}\n  classes: {}\n  rejected: {}\n  status: {:?}",
                    input.source_name,
                    validated.source_kind,
                    scan.total_entries,
                    scan.class_entries,
                    scan.rejected_entries,
                    scan.status
                ),
            ))
        }
    }
}
