//! `classveil artifact ...` handlers (JRX-M5-WF-109 §11).
//!
//! Listing, reading and verifying all go through the WF-107 Artifact
//! Application Service; the CLI never computes an internal storage path or
//! bypasses the integrity check (§11.4).

use std::io::Read;

use classveil_application::artifact::ArtifactQuery;
use classveil_application::common::{ArtifactId, TaskId};
use classveil_infrastructure::ApplicationContext;

use super::HandlerResult;
use crate::cli::ArtifactCommand;
use crate::error::{CliError, exit};
use crate::output::{CommandOutput, to_data};

/// Routes an artifact subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &ArtifactCommand) -> HandlerResult {
    let service = &ctx.services.artifact_application;
    match command {
        ArtifactCommand::List { task } => {
            let page = service
                .list(&TaskId::from(task.as_str()), ArtifactQuery::default())
                .map_err(CliError::from)?;
            let human = if page.items.is_empty() {
                "No artifacts.".into()
            } else {
                page.items
                    .iter()
                    .map(|a| {
                        format!(
                            "{}  {:?}  {:?}  {}",
                            a.id,
                            a.artifact_type,
                            a.status,
                            a.display_name.as_str()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(CommandOutput::success(
                to_data(&page),
                format!(
                    "{human}\n({} of {} artifacts)",
                    page.items.len(),
                    page.total
                ),
            ))
        }
        ArtifactCommand::Show { id } => {
            let artifact = get_or_missing(service, id)?;
            Ok(CommandOutput::success(
                to_data(&artifact),
                format!(
                    "Artifact {}\n  type:   {:?}\n  role:   {:?}\n  status: {:?}",
                    artifact.id, artifact.artifact_type, artifact.role, artifact.status
                ),
            ))
        }
        ArtifactCommand::Export { id, output_file } => {
            let artifact = get_or_missing(service, id)?;
            let mut reader = service.open(&artifact.id).map_err(CliError::from)?;
            let mut bytes = Vec::new();
            reader.read_to_end(&mut bytes).map_err(|source| {
                CliError::new(
                    "CV-APP-ART-001",
                    format!("failed to read artifact {id}: {source}"),
                    exit::ARTIFACT,
                )
            })?;
            std::fs::write(output_file.as_path(), &bytes).map_err(|source| {
                CliError::new(
                    "CV-APP-STO-001",
                    format!("failed to write '{}': {source}", output_file.display()),
                    exit::ARTIFACT,
                )
            })?;
            Ok(CommandOutput::success(
                serde_json::json!({
                    "artifact_id": artifact.id.to_string(),
                    "output": output_file.display().to_string(),
                    "bytes": bytes.len(),
                }),
                format!(
                    "Exported artifact {} to {} ({} bytes)",
                    artifact.id,
                    output_file.display(),
                    bytes.len()
                ),
            ))
        }
        ArtifactCommand::Verify { id } => {
            let result = service
                .verify(&ArtifactId::from(id.as_str()))
                .map_err(CliError::from)?;
            let ok = result.status.is_valid();
            let data = to_data(&result);
            if ok {
                Ok(CommandOutput::success(
                    data,
                    format!("Artifact {id} integrity: {:?}", result.status),
                ))
            } else {
                Err(CliError::new(
                    "CV-APP-ART-001",
                    format!(
                        "artifact {id} failed integrity check: {:?}{}",
                        result.status,
                        result.detail.map(|d| format!(" ({d})")).unwrap_or_default()
                    ),
                    exit::ARTIFACT,
                ))
            }
        }
    }
}

/// Fetches an artifact or reports a stable not-found error.
fn get_or_missing(
    service: &std::sync::Arc<dyn classveil_application::artifact::ArtifactApplicationService>,
    id: &str,
) -> Result<classveil_application::artifact::Artifact, CliError> {
    service.get(&ArtifactId::from(id))?.ok_or_else(|| {
        CliError::new(
            "CV-APP-NOT-001",
            format!("artifact '{id}' does not exist"),
            exit::NOT_FOUND,
        )
    })
}
