//! Classveil CLI entry point (JRX-M5-WF-109).
//!
//! Startup boundary: resolve global options, build the composition root the
//! command actually needs — the store-free one-shot pipeline for anything that
//! turns class bytes into Java, the full `ApplicationContext` for the commands
//! that report on the running environment — then format the result and
//! translate it into an exit code. Results and JSON go to stdout; logs,
//! progress and human errors go to stderr (§14.4).

#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::Parser;
use classveil_application::bootstrap::{BootstrapOptions, LogLevel, ShutdownPolicy};
use classveil_infrastructure::ApplicationBootstrap;

mod cli;
mod commands;
mod error;
mod output;

use cli::Cli;
use error::CliError;

fn main() -> ExitCode {
    // The frozen `--version` / `--version-json` contract is answered without a
    // parser or bootstrap so stdout stays byte-for-byte stable (WF-009).
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match raw.first().map(String::as_str) {
        Some("--version") => {
            println!("{}", build_info().to_display());
            return ExitCode::SUCCESS;
        }
        Some("--version-json") => {
            println!("{}", build_info().to_json());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let cli = Cli::parse();
    let label = commands::label(&cli.command);
    let request_id = new_request_id();

    // `version` and `skill` answer without a composition root (§4.7 lightweight
    // dispatch): resolving application paths for them would create a data root the
    // command never uses.
    if commands::is_context_free(&cli.command) {
        return run_without_context(&cli, &label, &request_id);
    }

    // Composition root: which of the two the command runs against.
    let options = bootstrap_options(&cli);
    if commands::needs_services(&cli.command) {
        return run_with_services(&cli, options, &label, &request_id);
    }
    run_oneshot(&cli, options, &label, &request_id)
}

/// Runs a command that reports on the environment: the resolved configuration,
/// the derived paths and the assembled services are part of its answer. Like
/// every other path here, it writes nothing.
fn run_with_services(
    cli: &Cli,
    options: BootstrapOptions,
    label: &str,
    request_id: &str,
) -> ExitCode {
    let context = match ApplicationBootstrap::build(options) {
        Ok(context) => context,
        Err(startup) => {
            let error = CliError::from(&startup);
            output::emit_error(cli.output, label, request_id, &error);
            return code(error.exit_code);
        }
    };

    let result = commands::dispatch_services(&context, &cli.command, cli.output);
    let exit = emit_result(cli, label, request_id, result);

    if let Err(shutdown) = context.shutdown(ShutdownPolicy::Graceful) {
        eprintln!(
            "classveil: shutdown failed ({}): {shutdown}",
            shutdown.code()
        );
    }
    code(exit)
}

/// Runs a command that turns class bytes into Java. The lightweight composition
/// resolves no paths and starts no runtime or service layer, so a decompilation
/// leaves exactly what the user asked for and nothing else.
fn run_oneshot(cli: &Cli, options: BootstrapOptions, label: &str, request_id: &str) -> ExitCode {
    let context = match ApplicationBootstrap::build_oneshot(&options) {
        Ok(context) => std::sync::Arc::new(context),
        Err(startup) => {
            let error = CliError::from(&startup);
            output::emit_error(cli.output, label, request_id, &error);
            return code(error.exit_code);
        }
    };

    let result =
        commands::dispatch_oneshot(std::sync::Arc::clone(&context), &cli.command, cli.output);
    code(emit_result(cli, label, request_id, result))
}

/// Emits one handler outcome on the right stream and returns its exit code.
///
/// An error keeps its own code even when the handler also produced data, because
/// the exit code answers "did the caller get what it asked for" (§15.1).
fn emit_result(cli: &Cli, label: &str, request_id: &str, result: commands::HandlerResult) -> i32 {
    match result {
        Ok(out) => {
            let exit = out.exit_code;
            output::emit(cli.output, label, request_id, &out);
            exit
        }
        Err(error) => {
            output::emit_error(cli.output, label, request_id, &error);
            error.exit_code
        }
    }
}

/// Runs a command that needs no composition root: `version`, and the `skill`
/// commands, which move files between directories the user named (JRX-TECH-015
/// §16.3). No data root is resolved, so neither leaves anything behind outside the
/// agent directory it was asked to write.
fn run_without_context(cli: &Cli, label: &str, request_id: &str) -> ExitCode {
    let result = commands::dispatch_context_free(&cli.command);
    code(emit_result(cli, label, request_id, result))
}

/// The shared build metadata, labelled as the CLI component (JRX-TECH-018 §3.4).
pub(crate) fn build_info() -> classveil_infrastructure::build_info::BuildInfo {
    classveil_infrastructure::build_info()
        .with_component("classveil-cli", env!("CARGO_PKG_VERSION"))
}

/// Maps a resolved CLI exit code onto the process exit code.
fn code(value: i32) -> ExitCode {
    ExitCode::from(u8::try_from(value).unwrap_or(1))
}

/// Builds bootstrap options from the CLI global flags (§4.2, §5.1).
fn bootstrap_options(cli: &Cli) -> BootstrapOptions {
    let mut options = BootstrapOptions::for_cli();
    options.data_path = cli.home.clone();
    options.config_path = cli.config.clone();
    options.log_level = if cli.verbose {
        Some(LogLevel::Debug)
    } else if cli.quiet {
        Some(LogLevel::Warn)
    } else {
        None
    };
    options
}

/// A best-effort opaque request id for the JSON envelope `meta` (§14.2).
fn new_request_id() -> String {
    use classveil_application::common::Timestamp;
    format!(
        "req-{:x}-{:x}",
        std::process::id(),
        Timestamp::now().as_unix_millis()
    )
}
