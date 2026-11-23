//! Classveil Desktop entry point.
//!
//! Startup boundary (JRX-M5-WF-101 §11.1): build the shared
//! `ApplicationContext` through the same Infrastructure bootstrap as the CLI,
//! then hand off to the UI. egui/eframe and the product UI arrive in WF-110;
//! this entry keeps the frozen `--version` contract and the shared context so
//! Desktop never initializes its own database, storage or runtime (§11.3).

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

    // Composition root: the same bootstrap entry as the CLI.
    let context = match ApplicationBootstrap::build(BootstrapOptions::for_desktop()) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("classveil: startup failed ({}): {error}", error.code());
            return ExitCode::FAILURE;
        }
    };

    tracing::info!(
        event_category = "application",
        component = "desktop",
        "classveil desktop started"
    );

    println!("Classveil Desktop - Java Reverse Engineering Workbench");

    // WF-110 runs the egui/eframe event loop here; WF-101 shuts down cleanly.
    if let Err(error) = context.shutdown(ShutdownPolicy::Graceful) {
        eprintln!("classveil: shutdown failed ({}): {error}", error.code());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
