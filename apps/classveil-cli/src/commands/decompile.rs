//! `classveil decompile ...` handlers (JRX-M5-WF-109 §8).
//!
//! Execution semantics (§8.5): create + submit a Task, wait for the terminal
//! state via Task Service polling, read the Result from the Result Service,
//! then optionally export artifacts. The CLI drives the pipeline only through
//! Application Services — it never calls the engine directly.

use std::io::Read;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use classveil_application::artifact::{ArtifactQuery, ArtifactStatus, ArtifactType};
use classveil_application::common::{PartialGenerationPolicy, ProjectId, TaskId, TaskStatus};
use classveil_application::dto::{
    DecompileOptions, DecompileRequest, InputSource, RegisterInputRequest,
};
use classveil_infrastructure::ApplicationContext;

use super::HandlerResult;
use crate::cli::{DecompileArgs, DecompileCommand};
use crate::error::{CliError, exit};
use crate::output::{CommandOutput, to_data};

/// Routes a decompile subcommand.
pub fn dispatch(ctx: &ApplicationContext, command: &DecompileCommand) -> HandlerResult {
    let (kind, args) = match command {
        DecompileCommand::Class(a) => (SourceKind::Class, a),
        DecompileCommand::Jar(a) => (SourceKind::Jar, a),
        DecompileCommand::Directory(a) => (SourceKind::Directory, a),
    };
    run(ctx, kind, args)
}

enum SourceKind {
    Class,
    Jar,
    Directory,
}

fn run(ctx: &ApplicationContext, kind: SourceKind, args: &DecompileArgs) -> HandlerResult {
    let services = &ctx.services;
    if !args.path.exists() {
        return Err(CliError::new(
            "CV-APP-NOT-001",
            format!("input path '{}' does not exist", args.path.display()),
            exit::INPUT,
        ));
    }

    // 1. Register + validate the input so it reaches `Ready` for submission.
    let source = match kind {
        SourceKind::Class => InputSource::ClassFile(args.path.clone()),
        SourceKind::Jar => InputSource::Archive(args.path.clone()),
        SourceKind::Directory => InputSource::Directory(args.path.clone()),
    };
    let input = services
        .input
        .register_input(RegisterInputRequest {
            project_id: ProjectId::from(args.project.as_str()),
            source,
            options: Default::default(),
        })
        .map_err(CliError::from)?;
    services
        .input
        .validate_input(&input.id)
        .map_err(CliError::from)?;

    // 2. Build the request from CLI-mapped Pipeline options (§8.4).
    let options = DecompileOptions {
        target_java_version: args.target_version,
        generate_source: true,
        generate_source_map: true,
        generate_quality_report: args.quality_report,
        partial_generation_policy: if args.require_complete {
            PartialGenerationPolicy::RequireComplete
        } else {
            PartialGenerationPolicy::AllowPartial
        },
    };

    // 3. Submit; the background Task Runtime drives the pipeline.
    crate::output::progress(&format!("Submitting decompile for {}", args.path.display()));
    let submission = services
        .decompile
        .submit_decompile(DecompileRequest {
            project_id: ProjectId::from(args.project.as_str()),
            input_id: input.id.clone(),
            options,
        })
        .map_err(CliError::from)?;
    let task_id = submission.task_id.clone();

    // 4. Poll until the task reaches a terminal state or the timeout expires.
    let deadline = Instant::now() + Duration::from_secs(args.timeout.max(1));
    let final_task = loop {
        let task = services
            .task
            .get_task(&TaskId::from(task_id.as_str()))
            .map_err(CliError::from)?;
        if task.status.is_terminal() {
            break task;
        }
        if Instant::now() >= deadline {
            return Err(CliError::from(
                classveil_application::error::ApplicationError::TimedOut,
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    // 5. Read the authoritative result summary from the Result Service.
    let result = services
        .result
        .get_result_for_task(&task_id)
        .map_err(CliError::from)?;

    // 6. Optional export of generated sources into the user directory.
    let exported = match &args.output_dir {
        Some(dir) => Some(export_sources(ctx, &task_id, dir)?),
        None => None,
    };

    let status = final_task.status;
    let data = serde_json::json!({
        "task": to_data(&final_task),
        "result": result.as_ref().map(to_data).unwrap_or(serde_json::Value::Null),
        "exported_dir": exported.as_ref().map(|(dir, _)| dir.display().to_string()),
        "exported_count": exported.as_ref().map(|(_, n)| *n).unwrap_or(0),
    });

    let human = human_summary(&task_id, status, result.as_ref(), exported.as_ref());

    // Map the terminal status onto the exit-code contract (§15).
    match status {
        TaskStatus::Failed => Err(CliError::new(
            "CV-APP-OPS-001",
            format!("task {task_id} failed"),
            exit::TASK_FAILED,
        )),
        TaskStatus::Cancelled => Err(CliError::new(
            "CV-APP-OPS-002",
            format!("task {task_id} was cancelled"),
            exit::CANCELLED,
        )),
        TaskStatus::ResourceLimited => Err(CliError::new(
            "CV-APP-RES-001",
            format!("task {task_id} stopped by a resource limit"),
            exit::RESOURCE_LIMIT,
        )),
        TaskStatus::Partial => {
            let code = if args.require_complete {
                exit::PARTIAL
            } else {
                exit::SUCCESS
            };
            Ok(CommandOutput::partial(data, human, code))
        }
        _ => Ok(CommandOutput::success(data, human)),
    }
}

/// Exports every available generated source to `dir`; returns the directory
/// and the number of files written (§11, reused through the Artifact Service).
fn export_sources(
    ctx: &ApplicationContext,
    task_id: &TaskId,
    dir: &PathBuf,
) -> Result<(PathBuf, usize), CliError> {
    std::fs::create_dir_all(dir).map_err(|source| {
        CliError::new(
            "CV-APP-STO-001",
            format!("failed to create output dir '{}': {source}", dir.display()),
            exit::ARTIFACT,
        )
    })?;
    let page = ctx
        .services
        .artifact_application
        .list(task_id, ArtifactQuery::default())
        .map_err(CliError::from)?;
    let mut written = 0usize;
    for artifact in &page.items {
        if artifact.artifact_type != ArtifactType::SourceCode
            || artifact.status != ArtifactStatus::Available
        {
            continue;
        }
        let mut reader = ctx
            .services
            .artifact_application
            .open(&artifact.id)
            .map_err(CliError::from)?;
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).map_err(|source| {
            CliError::new(
                "CV-APP-ART-001",
                format!("failed to read artifact {}: {source}", artifact.id),
                exit::ARTIFACT,
            )
        })?;
        let name = artifact.display_name.as_str().replace(['/', '\\'], "_");
        std::fs::write(dir.join(name), bytes).map_err(|source| {
            CliError::new(
                "CV-APP-STO-001",
                format!("failed to write export: {source}"),
                exit::ARTIFACT,
            )
        })?;
        written += 1;
    }
    Ok((dir.clone(), written))
}

fn human_summary(
    task_id: &TaskId,
    status: TaskStatus,
    result: Option<&classveil_application::dto::DecompileResultDto>,
    exported: Option<&(PathBuf, usize)>,
) -> String {
    let mut lines = vec![
        "Classveil Decompilation".to_string(),
        String::new(),
        format!("Task ID: {task_id}"),
        format!("Status: {status:?}"),
    ];
    if let Some(r) = result {
        lines.push(String::new());
        lines.push("Classes:".to_string());
        lines.push(format!("  Total: {}", r.class_count));
        lines.push(format!("  Completed: {}", r.successful_class_count));
        lines.push(format!("  Partial: {}", r.partial_class_count));
        lines.push(format!("  Failed: {}", r.failed_class_count));
    }
    if let Some((dir, count)) = exported {
        lines.push(String::new());
        lines.push(format!("Exported {count} artifact(s) to {}", dir.display()));
    }
    lines.join("\n")
}
