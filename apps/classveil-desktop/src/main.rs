//! Classveil Desktop entry point.
//!
//! M0 provides a minimal executable entry only. egui/eframe and the product
//! UI are introduced in later milestones (JRX-TECH-013).
//!
//! Startup boundary responsibilities (WF-006): initialize logging once via
//! the same bootstrap as the CLI; GUI feedback stays separate from logs.

#![forbid(unsafe_code)]

fn main() {
    // Minimal M0 version output sharing the same BuildInfo source as CLI.
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => {
            println!("{}", classveil_infrastructure::build_info().to_display());
            return;
        }
        Some("--version-json") => {
            println!("{}", classveil_infrastructure::build_info().to_json());
            return;
        }
        _ => {}
    }

    // Composition root: the same bootstrap entry as the CLI.
    let _context = classveil_infrastructure::ApplicationContext::init(
        classveil_infrastructure::LoggingConfig::default(),
    )
    .inspect_err(|error| {
        eprintln!("classveil: startup failed ({error})");
    })
    .ok();

    tracing::info!(
        event_category = "application",
        component = "desktop",
        "classveil desktop started"
    );

    println!("Classveil Desktop - Java Reverse Engineering Workbench");
}
