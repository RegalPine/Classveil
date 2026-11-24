//! `classveil project ...` handlers (JRX-M5-WF-109 §6).

use classveil_application::common::ProjectId;
use classveil_application::dto::CreateProjectRequest;
use classveil_infrastructure::ApplicationContext;

use super::HandlerResult;
use crate::cli::ProjectCommand;
use crate::error::{CliError, exit};
use crate::output::{CommandOutput, to_data};

/// Routes a project subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &ProjectCommand) -> HandlerResult {
    let services = &ctx.services;
    match command {
        ProjectCommand::Create {
            name,
            description,
            path,
        } => {
            let dto = services
                .project
                .create_project(CreateProjectRequest {
                    name: name.clone(),
                    description: description.clone(),
                    workspace_path: path.clone(),
                })
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                to_data(&dto),
                format!("Created project {} ({})", dto.name, dto.id),
            ))
        }
        ProjectCommand::List { limit, offset } => {
            let page = services
                .project
                .list_projects(classveil_application::common::PageRequest {
                    offset: *offset,
                    limit: *limit,
                })
                .map_err(CliError::from)?;
            let human = if page.items.is_empty() {
                "No projects.".into()
            } else {
                page.items
                    .iter()
                    .map(|p| format!("{}  {}", p.id, p.name))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(CommandOutput::success(
                to_data(&page),
                format!("{human}\n({} of {} projects)", page.items.len(), page.total),
            ))
        }
        ProjectCommand::Show { id } => {
            let dto = services
                .project
                .get_project(&ProjectId::from(id.as_str()))
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                to_data(&dto),
                format!(
                    "Project {}\n  name: {}\n  description: {:?}",
                    dto.id, dto.name, dto.description
                ),
            ))
        }
        ProjectCommand::Delete { id, force } => {
            // §6.4: a non-interactive delete must be explicit.
            if !force {
                return Err(CliError::new(
                    "CV-APP-CNF-001",
                    format!(
                        "refusing to delete project '{id}' without --force (associate tasks, results and artifacts are checked)"
                    ),
                    exit::INVALID_ARGS,
                ));
            }
            services
                .project
                .delete_project(&ProjectId::from(id.as_str()))
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                serde_json::json!({ "deleted": id }),
                format!("Deleted project {id}"),
            ))
        }
    }
}
