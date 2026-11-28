//! Classveil Desktop entry point (JRX-M5-WF-110 §3, §12.1).
//!
//! Startup boundary: version queries are answered without bootstrapping any
//! resource (WF-101 frozen `--version` contract), otherwise the shared
//! [`DesktopBootstrap`] builds the same [`ApplicationContext`] the CLI uses,
//! and the gpui application loop takes over (§11.3). Window close runs the
//! graceful shutdown exactly once (§3.3).

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use classveil_desktop::app::Workbench;
use classveil_desktop::bootstrap::DesktopBootstrap;
use classveil_desktop::commands;
use classveil_desktop::fonts;
use classveil_desktop::input;
use classveil_desktop::style::layout;
use gpui::{
    App, AppContext, Application, Bounds, Pixels, Size, TitlebarOptions, WindowBounds,
    WindowOptions, px, size,
};

/// The shared build metadata, labelled as the Desktop component (JRX-TECH-018 §3.4).
fn build_info() -> classveil_infrastructure::BuildInfo {
    classveil_infrastructure::build_info()
        .with_component("classveil-desktop", env!("CARGO_PKG_VERSION"))
}

/// The initial window geometry, in **logical** points.
///
/// gpui multiplies these by the monitor scale factor itself, so the numbers mean
/// the same physical area on a 1× and a 2× display — the egui code had to read
/// `pixels_per_point` and report it instead (TECH-019 §10.4). `Bounds::centered`
/// asks the platform for the target display, falling back to a sane origin when
/// there is none (headless, remote).
///
/// Both numbers come from [`crate::style`]'s layout table rather than being
/// written here: the minimum is the geometry the VS Code skeleton (48px rail +
/// 268px sidebar + a readable editor column) was verified against, and a second
/// copy of it could silently drift from the layout it protects. The title bar
/// stays native — no `appears_transparent` — because hiding it would move the
/// traffic lights inward and need a per-platform check the harness cannot run.
fn window_options(cx: &App) -> WindowOptions {
    let initial: Size<Pixels> = size(px(1280.), px(800.));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, initial, cx))),
        // Keeps the rail, the sidebar and the source pane all on screen when the
        // window is shrunk; the UI never renders a clipped layout that the
        // checklist cannot verify.
        window_min_size: Some(size(px(layout::MIN_WIDTH), px(layout::MIN_HEIGHT))),
        titlebar: Some(TitlebarOptions {
            title: Some("Classveil".into()),
            ..Default::default()
        }),
        is_resizable: true,
        ..Default::default()
    }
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

    // The keymap is installed once, application-wide, before any window exists:
    // a binding is a property of the app rather than of a frame, which is what
    // lets a shortcut work while a native dialog is up (TECH-019 §10.6).
    //
    // `run` blocks until the event loop ends, so this call is the process
    // lifetime (§12.1). gpui 0.2.2 does *not* quit when the last window closes,
    // so the shell says so explicitly — otherwise the process would linger with
    // no window and `shutdown` would never run.
    let context = Arc::clone(&startup.context);
    Application::new().run(move |app: &mut App| {
        app.bind_keys(commands::key_bindings());
        app.bind_keys(input::default_key_bindings());
        app.on_window_closed(|app| {
            if app.windows().is_empty() {
                app.quit();
            }
        })
        .detach();

        // CJK fallback is registered against the text system exactly once, here,
        // because faces are an application resource and no frame may pay for it
        // again (TECH-019 §10.5). A failure degrades to gpui's own faces.
        let text_system = Arc::clone(app.text_system());
        let outcome = fonts::install(
            &text_system,
            std::env::consts::OS,
            |path| Path::new(path).exists(),
            |path| std::fs::read(path).ok(),
        );
        let options = window_options(app);
        let opened = app.open_window(options, |_, cx| {
            cx.new(|cx| {
                let mut workbench = Workbench::new(Arc::clone(&context), cx);
                workbench.report_fonts(outcome);
                workbench
            })
        });
        if let Err(error) = opened {
            // No window means no event source, which means the loop would never
            // end on its own (§12.1). Report it the way a window error was
            // reported before and come back down through the same shutdown path.
            eprintln!("classveil: window error: {error}");
            app.quit();
        }
    });

    // §3.3 — graceful shutdown, releasing runtimes and flushing logs.
    if let Err(error) = startup.shutdown() {
        eprintln!("classveil: shutdown failed ({}): {error}", error.code());
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}
