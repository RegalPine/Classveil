//! Classveil CLI entry point.
//!
//! M0 provides a minimal executable entry only. The command system (clap)
//! is introduced in the CLI integration milestone (JRX-TECH-014).
//!
//! Startup boundary responsibilities (WF-006): initialize logging once,
//! keep the guard alive for the whole process, write results to stdout
//! and logs to stderr.

#![forbid(unsafe_code)]

fn main() {
    // Minimal M0 version output; the full command system arrives with clap
    // in the CLI integration milestone (JRX-TECH-014).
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

    // Composition root: the only Infrastructure entry used by the CLI.
    let _context = classveil_infrastructure::ApplicationContext::init(
        classveil_infrastructure::LoggingConfig::default(),
    )
    .inspect_err(|error| {
        eprintln!("classveil: startup failed ({error})");
    })
    .ok();

    tracing::info!(
        event_category = "application",
        component = "cli",
        "classveil cli started"
    );

    println!("Classveil CLI - Java Reverse Engineering Workbench");
}
