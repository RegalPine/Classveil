//! Classveil CLI entry point.
//!
//! Startup boundary (JRX-M5-WF-101 §11.2): resolve options, build the shared
//! `ApplicationContext` through the single Infrastructure bootstrap, then hand
//! off to the command layer. The full clap command system arrives in WF-109;
//! this entry keeps the frozen `--version` contract and never mixes logs into
//! stdout (results go to stdout, diagnostics to stderr).

#![forbid(unsafe_code)]

use std::process::ExitCode;

use classveil_application::bootstrap::{BootstrapOptions, ShutdownPolicy};
use classveil_infrastructure::ApplicationBootstrap;

fn main() -> ExitCode {
    // Version queries are answered without bootstrapping any resource.
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("{}", classveil_infrastructure::build_info().to_display());
            return ExitCode::SUCCESS;
        }
        Some("--version-json") => {
            println!("{}", classveil_infrastructure::build_info().to_json());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    // Composition root: the only Infrastructure entry used by the CLI.
    let context = match ApplicationBootstrap::build(BootstrapOptions::for_cli()) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("classveil: startup failed ({}): {error}", error.code());
            return ExitCode::FAILURE;
        }
    };

    tracing::info!(
        event_category = "application",
        component = "cli",
        "classveil cli started"
    );

    println!("Classveil CLI - Java Reverse Engineering Workbench");

    // WF-109 dispatches commands here; WF-101 shuts the context down cleanly.
    if let Err(error) = context.shutdown(ShutdownPolicy::Graceful) {
        eprintln!("classveil: shutdown failed ({}): {error}", error.code());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
