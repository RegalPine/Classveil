//! Classveil Desktop entry point (JRX-M5-WF-110 §3, §12.1).
//!
//! Startup boundary: version queries are answered without bootstrapping any
//! resource (WF-101 frozen `--version` contract), otherwise the shared
//! [`ApplicationBootstrap`] builds the same [`ApplicationContext`] the CLI uses,
//! and the egui/eframe event loop takes over (§11.3). Window close runs the
//! graceful shutdown exactly once (§3.3).

#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::sync::Arc;

use classveil_desktop::app::ClassveilApp;
use classveil_desktop::bootstrap::DesktopBootstrap;

/// The shared build metadata, labelled as the Desktop component (JRX-TECH-018 §3.4).
fn build_info() -> classveil_infrastructure::BuildInfo {
    classveil_infrastructure::build_info()
        .with_component("classveil-desktop", env!("CARGO_PKG_VERSION"))
}

fn main() -> ExitCode {
    // Version queries are answered without bootstrapping any resource.
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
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

    // Composition root: the same bootstrap entry the CLI uses (§3.1).
    let startup = match DesktopBootstrap::start() {
        Ok(startup) => startup,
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

    // Hand the shared context to the egui app; `run_native` blocks until the
    // window closes, so the loop below is the process lifetime (§12.1).
    //
    // DPI is not configured here on purpose: winit reports the OS scale factor
    // (per-monitor on Windows/macOS, Xft/HiDPI on Linux) and egui lays out in
    // logical points, so the sizes below are the same physical area on every
    // platform. `ClassveilApp` shows the resulting pixels-per-point in the
    // status bar so scaling is observable rather than assumed (TECH-019 §10.4).
    let creator_context = Arc::clone(&startup.context);
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1024.0, 640.0])
            // Keeps the source pane readable when the window is shrunk; the UI
            // never renders a clipped layout that the checklist cannot verify.
            .with_min_inner_size([720.0, 420.0])
            .with_title("Classveil"),
        ..Default::default()
    };
    let run_result = eframe::run_native(
        "Classveil",
        native_options,
        Box::new(move |_cc| Ok(Box::new(ClassveilApp::new(creator_context)))),
    );

    // §3.3 — graceful shutdown, releasing runtimes and flushing logs.
    if let Err(error) = startup.shutdown() {
        eprintln!("classveil: shutdown failed ({}): {error}", error.code());
        return ExitCode::FAILURE;
    }

    match run_result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("classveil: window error: {error}");
            ExitCode::FAILURE
        }
    }
}
