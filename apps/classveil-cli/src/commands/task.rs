//! `classveil task ...` handlers (JRX-M5-WF-109 §9).

use classveil_application::common::{PageRequest, ProjectId, TaskId};
use classveil_application::dto::DecompileRequest;
use classveil_infrastructure::ApplicationContext;

use super::HandlerResult;
use crate::cli::TaskCommand;
use crate::error::CliError;
use crate::output::{CommandOutput, to_data};

/// Routes a task subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &TaskCommand) -> HandlerResult {
    let services = &ctx.services;
    match command {
        TaskCommand::List { project, limit } => {
            let page = services
                .task
                .list_tasks(
                    &ProjectId::from(project.as_str()),
                    PageRequest::first(*limit),
                )
                .map_err(CliError::from)?;
            let human = if page.items.is_empty() {
                "No tasks.".into()
            } else {
                page.items
                    .iter()
                    .map(|t| format!("{}  {:?}  {}", t.id, t.status, t.input_id))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(CommandOutput::success(
                to_data(&page),
                format!("{human}\n({} of {} tasks)", page.items.len(), page.total),
            ))
        }
        TaskCommand::Show { id } => {
            let dto = services
                .task
                .get_task(&TaskId::from(id.as_str()))
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                to_data(&dto),
                format!(
                    "Task {}\n  status:   {:?}\n  input:    {}\n  progress: {:?}",
                    dto.id, dto.status, dto.input_id, dto.progress
                ),
            ))
        }
        TaskCommand::Cancel { id } => {
            // §9.3: request cancellation, then report the actual state.
            let mut dto = services
                .task
                .cancel_task(&TaskId::from(id.as_str()))
                .map_err(CliError::from)?;
            // Give the running pipeline a moment to reach the Cancelled
            // terminal state if it was still Cancelling (§17.2).
            if dto.status == classveil_application::common::TaskStatus::Cancelling {
                for _ in 0..50 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    dto = services
                        .task
                        .get_task(&TaskId::from(id.as_str()))
                        .map_err(CliError::from)?;
                    if dto.status.is_terminal() {
                        break;
                    }
                }
            }
            Ok(CommandOutput::success(
                to_data(&dto),
                format!(
                    "Task {} cancel requested; status is {:?}",
                    dto.id, dto.status
                ),
            ))
        }
        TaskCommand::Retry { id } => {
            // §9.4: retry creates a new execution, preserving history and the
            // original input; it never overwrites the previous result.
            let original = services
                .task
                .get_task(&TaskId::from(id.as_str()))
                .map_err(CliError::from)?;
            if original.status.is_terminal()
                && original.status != classveil_application::common::TaskStatus::Failed
            {
                // Only failed/incomplete work is worth re-driving; a completed
                // or cancelled task is refused so history is not misleadingly
                // re-run.
                return Err(CliError::from(
                    classveil_application::error::ApplicationError::Conflict {
                        reason: format!(
                            "task '{id}' in status {:?} is not retryable",
                            original.status
                        ),
                    },
                ));
            }
            let submission = services
                .decompile
                .submit_decompile(DecompileRequest {
                    project_id: original.project_id.clone(),
                    input_id: original.input_id.clone(),
                    options: Default::default(),
                })
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                to_data(&submission),
                format!(
                    "Retry of {id} accepted as new task {} ({:?})",
                    submission.task_id, submission.status
                ),
            ))
        }
    }
}
