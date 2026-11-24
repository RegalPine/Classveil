//! `classveil result ...` handlers (JRX-M5-WF-109 §10).
//!
//! All structured result queries reuse the WF-106 Result Application Service
//! and its presentation DTOs (§10.3); the CLI never reads persistence directly.

use classveil_application::common::{ResultId, TaskId};
use classveil_application::result::TaskResultDto;
use classveil_infrastructure::ApplicationContext;

use super::HandlerResult;
use crate::cli::ResultCommand;
use crate::error::CliError;
use crate::output::{CommandOutput, to_data};

/// Routes a result subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &ResultCommand) -> HandlerResult {
    let services = &ctx.services;
    match command {
        ResultCommand::List { task } => {
            let task_result = services
                .result_rich
                .get_task_result(&TaskId::from(task.as_str()))
                .map_err(CliError::from)?;
            let owned = task_result.ok_or_else(|| not_found_task(task))?;
            let dto = TaskResultDto::from(&owned);
            let classes = to_data(&dto.class_results);
            let summary = serde_json::json!({
                "task_id": dto.task_id,
                "status": dto.status,
                "summary": dto.summary,
                "class_count": dto.class_results.len(),
            });
            Ok(CommandOutput::success(
                serde_json::json!({ "result": summary, "classes": classes }),
                format!(
                    "Result for task {} ({}): {:?}, {} class(es)",
                    dto.task_id,
                    dto.id,
                    dto.status,
                    dto.class_results.len()
                ),
            ))
        }
        ResultCommand::Show { id } => {
            let dto = services
                .result
                .get_result(&ResultId::from(id.as_str()))
                .map_err(CliError::from)?;
            Ok(CommandOutput::success(
                to_data(&dto),
                format!(
                    "Result {}\n  task:    {}\n  status:  {:?}\n  classes: total {} ok {} partial {} failed {}",
                    dto.id,
                    dto.task_id,
                    dto.status,
                    dto.class_count,
                    dto.successful_class_count,
                    dto.partial_class_count,
                    dto.failed_class_count
                ),
            ))
        }
        ResultCommand::Inspect { task } => {
            let task_result = services
                .result_rich
                .get_task_result(&TaskId::from(task.as_str()))
                .map_err(CliError::from)?;
            let owned = task_result.ok_or_else(|| not_found_task(task))?;
            let dto = TaskResultDto::from(&owned);
            Ok(CommandOutput::success(
                to_data(&dto),
                format!(
                    "Inspect result {} for task {}\n  status:  {:?}\n  classes: {}\n  diagnostics: {:?}\n  pipeline: {}",
                    dto.id,
                    dto.task_id,
                    dto.status,
                    dto.class_results.len(),
                    dto.diagnostics,
                    dto.pipeline_version
                ),
            ))
        }
    }
}

fn not_found_task(task: &str) -> CliError {
    CliError::from(classveil_application::error::ApplicationError::NotFound {
        entity: "task result",
        id: task.to_string(),
    })
}
