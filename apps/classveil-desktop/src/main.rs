//! Classveil Desktop entry point (JRX-M5-WF-110 §3, §12.1).
//!
//! Startup boundary: version queries are answered without bootstrapping any
//! resource (WF-101 frozen `--version` contract), otherwise the shared
//! [`DesktopBootstrap`] builds the same [`ApplicationContext`] the CLI uses,
//! and the gpui application loop takes over (§11.3). Window close runs the
//! graceful shutdown exactly once (§3.3).
//!
//! A release build carries the GUI subsystem, so a double-click opens the
//! workbench without a console window beside it; the output helpers below are what
//! keeps a failed startup from turning into silence on that path.

#![forbid(unsafe_code)]
// A release build is a GUI application: the console subsystem would make
// Windows open a terminal window next to the workbench on every double-click
// (JRX-TECH-018 §6.3). Debug keeps the console, because `cargo run -p
// classveil-desktop` is the development path and console output has no other
// sink — logging is console-only by JRX-TECH-010 ADR-012.
//
// The cost is stated instead of hidden: a release exe launched from a terminal
// owns no console handle, so its `--version` line appears only when the output
// is redirected. Attaching the parent console would need `AttachConsole`, an FFI
// call this workspace forbids (`unsafe_code = "forbid"`, JRX-TECH-002 §4.1 and
// JRX-TECH-013 §3.2), and `classveil version` answers the same question from a
// console-subsystem binary already.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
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

/// One line to stdout, dropped when there is no sink that can take it.
///
/// Two different silences are handled here, and they are not the same failure:
/// a write to a *broken* pipe returns an error, which is what makes `println!`
/// panic ("failed printing to stdout") and would turn a version query into a
/// crash, while a process with no console handle at all gets a *success* from
/// `std` for bytes it quietly discards. Attempting the write and dropping its
/// result survives both, and keeps the WF-009 `--version` contract alive for the
/// case that matters — a caller that handed the process a real pipe, which is how
/// `scripts/package.py` reads the §5.5 identification out of the finished
/// artifact.
fn emit(line: &str) {
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

/// A startup failure, reported on stderr and — when nothing can read that — as a
/// modal error dialog.
///
/// The write is still attempted first, and a supervisor that piped stderr gets
/// the sentence there with no dialog: a modal box in front of a caller that
/// already has the text would stop a scripted run until someone clicked, which is
/// exactly how `scripts/package.py`'s §5.5 smoke and the MSI extraction probe call
/// this binary — both through [`std::process`] pipes.
///
/// What decides the dialog is [`stderr_reachable`], *not* the write result; see
/// that function for why the result cannot be trusted to mean "someone read it".
fn report(message: &str) {
    let _ = writeln!(std::io::stderr().lock(), "classveil: {message}");
    if !stderr_reachable() {
        alert(message);
    }
}

/// Whether a standard handle points at something that can be read.
///
/// `NULL` is a process launched with no console at all — the double-click case
/// where stderr text is discarded — and `-1` (`INVALID_HANDLE_VALUE`) is its
/// legacy spelling. Anything else is a console, a pipe or a file.
#[cfg(windows)]
fn handle_is_live(handle: isize) -> bool {
    handle != 0 && handle != -1
}

/// Whether this process's stderr reaches a reader.
///
/// The write result cannot answer this: `std` notices an invalid standard handle
/// and returns success for the write anyway, so a console-less process reports
/// `Ok` for text that goes nowhere (measured: `--home` with a missing value
/// under `DETACHED_PROCESS` exits 1 having "printed" nothing). The handle is
/// still readable through a safe accessor, which keeps this out of FFI and
/// therefore inside `unsafe_code = "forbid"`.
#[cfg(windows)]
fn stderr_reachable() -> bool {
    use std::os::windows::io::AsRawHandle as _;
    handle_is_live(std::io::stderr().as_raw_handle() as isize)
}

/// Off Windows there is no handle to interrogate, and a double-clicked bundle
/// still has a stderr the system collects, so the report stays where it was.
#[cfg(not(windows))]
fn stderr_reachable() -> bool {
    true
}

/// The caption and body for one failure.
///
/// The caption names the component rather than a state, because Windows dialogs
/// carry the application in the title bar and the problem in the body; the body
/// repeats the stderr sentence verbatim instead of inventing a generic one
/// (§16.3: no meaningless prompt text), and adds which executable answered, so a
/// machine with two installed copies identifies itself.
///
/// Split out from [`alert`] so the wording is covered by unit tests without a
/// desktop session (§13.1: only the OS call is untested).
fn alert_text(message: &str) -> (String, String) {
    let exe = std::env::current_exe()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "classveil-desktop".to_string());
    (
        "Classveil Desktop".to_string(),
        format!("{message}\n\nExecutable: {exe}\n\nInclude the text above when reporting this."),
    )
}

/// Show [`alert_text`] through the platform's own dialog.
///
/// `rfd::MessageDialog` costs no new dependency and no FFI, and it dodges the
/// apartment trap that the `filedialog` module had to work around: with this
/// workspace's feature set (`common-controls-v6` off) rfd's Windows backend draws
/// a message box with `MessageBoxW` rather than the COM shell, so it needs no
/// STA thread. It is also only ever called from `main`'s own thread, never from
/// gpui's background executor.
///
/// A backend that cannot present a dialog is swallowed on purpose: the non-zero
/// exit code is the honest floor, and a report path must not become a second
/// failure (`catch_unwind` because a dialog backend is allowed to panic).
fn alert(message: &str) {
    let (title, description) = alert_text(message);
    let _shown = catch_unwind(AssertUnwindSafe(|| {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(title.as_str())
            .set_description(description.as_str())
            .set_buttons(rfd::MessageButtons::Ok)
            .show();
    }));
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
            emit(&build_info().to_display());
            return ExitCode::SUCCESS;
        }
        Some("--version-json") => {
            emit(&build_info().to_json());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    // What the command line asked for is read before anything is opened:
    // `--home <dir>` and `--home=<dir>` select a disposable root the way the CLI
    // does, which is how a packaged build or a demo gets inspected without touching
    // the user's own application-support directory. [`DesktopBootstrap::start_at`]
    // has documented this entry since WF-110; wiring it here is what makes the
    // sentence true.
    //
    // A path argument is read in the same pass, because that is the whole of how
    // Windows delivers a double-clicked `.jar`: the shell launches
    // `classveil-desktop.exe C:\path\to\app.jar` and passes nothing else. Ignoring
    // the argument is precisely the "no reaction" a user sees when they pick this
    // exe in "Open with" — the workbench did start, and then discarded the request.
    let StartupRequest { home, inputs } = match StartupRequest::parse(&args) {
        Ok(request) => request,
        Err(message) => {
            report(&message);
            return ExitCode::FAILURE;
        }
    };

    // Composition root: the same bootstrap entry the CLI uses (§3.1).
    let startup = match DesktopBootstrap::start_at(home) {
        Ok(startup) => startup,
        Err(error) => {
            report(&format!("startup failed ({}): {error}", error.code()));
            return ExitCode::FAILURE;
        }
    };

    tracing::info!(
        event_category = "application",
        component = "desktop",
        launched_with = inputs.len(),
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
        let opened = app.open_window(options, move |_, cx| {
            cx.new(|cx| {
                let mut workbench = Workbench::new(context, cx);
                workbench.report_fonts(outcome);
                // The launched path is handed to the same submission chain a drag
                // uses, so a double-clicked jar and a dropped jar behave alike.
                workbench.open_startup_paths(inputs);
                workbench
            })
        });
        if let Err(error) = opened {
            // No window means no event source, which means the loop would never
            // end on its own (§12.1). Report it the way a window error was
            // reported before and come back down through the same shutdown path.
            report(&format!("window error: {error}"));
            app.quit();
        }
    });

    // §3.3 — graceful shutdown, releasing runtimes and flushing logs.
    if let Err(error) = startup.shutdown() {
        report(&format!("shutdown failed ({}): {error}", error.code()));
        return ExitCode::FAILURE;
    }

    ExitCode::SUCCESS
}

/// What the command line asked for before the workbench exists.
///
/// Split out of `main` so both option spellings, the path forms and every failure
/// mode are testable without starting an event loop (§13.1).
#[derive(Debug)]
struct StartupRequest {
    /// The data root, when one was named.
    home: Option<PathBuf>,
    /// Java artefacts to decompile as soon as the window exists, always absolute.
    inputs: Vec<PathBuf>,
}

impl StartupRequest {
    /// Reads the argument vector.
    ///
    /// `--open <path>` / `--open=<path>` is the explicit form and is validated:
    /// naming a file that is not there is a mistake the user can fix, and staying
    /// quiet about it would look like the same "no reaction" the bare-double-click
    /// path used to have (§16.3).
    ///
    /// A bare argument is a path too — that is the only form the Windows shell
    /// produces — but an unreadable one is *ignored* rather than refused, because
    /// macOS hands the process `-NSDocumentRevisionsDebugMode YES`, where the
    /// trailing token is not a path and rejecting it would block the window behind a
    /// dialog the user cannot act on. A leading `-` is never treated as a path.
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut home: Option<PathBuf> = None;
        let mut inputs: Vec<PathBuf> = Vec::new();
        let mut index = 0;
        while index < args.len() {
            let arg = args[index].as_str();
            if let Some(value) = arg.strip_prefix("--home=") {
                take_home(&mut home, value)?;
            } else if arg == "--home" {
                index += 1;
                match args.get(index) {
                    Some(value) => take_home(&mut home, value)?,
                    None => return Err("--home needs a directory".to_string()),
                }
            } else if let Some(value) = arg.strip_prefix("--open=") {
                take_input(&mut inputs, value)?;
            } else if arg == "--open" {
                index += 1;
                match args.get(index) {
                    Some(value) => take_input(&mut inputs, value)?,
                    None => return Err("--open needs a path".to_string()),
                }
            } else if !arg.starts_with('-') && Path::new(arg).exists() {
                take_input(&mut inputs, arg)?;
            }
            index += 1;
        }
        Ok(Self { home, inputs })
    }
}

fn take_home(home: &mut Option<PathBuf>, value: &str) -> Result<(), String> {
    if home.is_some() {
        return Err("--home was given more than once".to_string());
    }
    // Deliberately not [`anchored`]: the data root is resolved by
    // `DesktopBootstrap`/the platform layer, which already applies its own rule to a
    // relative root, and rewriting it here would give two places an opinion.
    *home = Some(PathBuf::from(value));
    Ok(())
}

fn take_input(inputs: &mut Vec<PathBuf>, value: &str) -> Result<(), String> {
    let path = anchored(PathBuf::from(value));
    if !path.exists() {
        return Err(format!("nothing to open at {value}"));
    }
    if !inputs.contains(&path) {
        inputs.push(path);
    }
    Ok(())
}

/// Makes a command-line path absolute against the working directory.
///
/// The shell usually hands over an absolute path, but a terminal does not:
/// `classveil-desktop.exe target\foo.jar` resolves against the caller's directory,
/// and the analysis layer is handed a path that stays meaningful after any later
/// change of working directory.
fn anchored(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        return path;
    }
    match std::env::current_dir() {
        Ok(dir) => dir.join(path),
        Err(_) => path,
    }
}

#[cfg(test)]
mod tests {
    use super::alert_text;
    #[cfg(windows)]
    use super::handle_is_live;
    use super::{PathBuf, StartupRequest};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    /// A directory that is guaranteed to exist on every host the suite runs on:
    /// the crate's own source root, which Cargo had to read to compile this file.
    fn existing() -> String {
        env!("CARGO_MANIFEST_DIR").to_string()
    }

    fn home(items: &[&str]) -> Option<PathBuf> {
        StartupRequest::parse(&args(items)).expect("parsed").home
    }

    fn inputs(items: &[&str]) -> Vec<PathBuf> {
        StartupRequest::parse(&args(items)).expect("parsed").inputs
    }

    #[test]
    fn both_spellings_of_home_select_the_data_root() {
        assert_eq!(
            home(&["--home", "/tmp/cvdemo"]),
            Some(PathBuf::from("/tmp/cvdemo"))
        );
        assert_eq!(
            home(&["--home=/tmp/cvdemo"]),
            Some(PathBuf::from("/tmp/cvdemo"))
        );
    }

    #[test]
    fn no_home_falls_back_to_the_platform_default() {
        assert_eq!(home(&[]), None);
        // An unrelated argument is ignored rather than fatal — the platform
        // default root still opens.
        assert_eq!(home(&["-NSDocumentRevisionsDebugMode"]), None);
        // And a bare token that names nothing on disk is ignored too, because the
        // macOS document handshake passes exactly that sort of argument.
        assert_eq!(inputs(&["YES"]), Vec::<PathBuf>::new());
        assert_eq!(home(&["YES"]), None);
    }

    #[test]
    fn a_home_without_a_directory_or_twice_is_refused() {
        assert_eq!(
            StartupRequest::parse(&args(&["--home"]))
                .expect_err("missing value")
                .as_str(),
            "--home needs a directory"
        );
        assert_eq!(
            StartupRequest::parse(&args(&["--home", "/a", "--home", "/b"]))
                .expect_err("twice")
                .as_str(),
            "--home was given more than once"
        );
    }

    #[test]
    fn a_bare_path_is_collected_so_a_double_click_opens_it() {
        // The exact shape Windows produces: one absolute path, no option at all.
        let collected = inputs(&[&existing()]);
        assert_eq!(collected, vec![PathBuf::from(existing())]);
    }

    #[test]
    fn open_names_a_path_in_either_spelling_and_deduplicates() {
        let spelled = existing();
        assert_eq!(inputs(&["--open", &spelled]), vec![PathBuf::from(&spelled)]);
        assert_eq!(
            inputs(&["--open", &spelled, &spelled]),
            vec![PathBuf::from(&spelled)],
            "the same jar named twice must not queue two tasks"
        );
    }

    #[test]
    fn an_explicit_path_that_is_not_there_is_refused() {
        let error = StartupRequest::parse(&args(&["--open", "no-such.jar"]))
            .expect_err("missing file")
            .to_string();
        assert!(error.contains("nothing to open at no-such.jar"), "{error}");
        assert_eq!(
            StartupRequest::parse(&args(&["--open"]))
                .expect_err("missing value")
                .as_str(),
            "--open needs a path"
        );
    }

    #[test]
    fn home_and_paths_are_read_in_one_pass() {
        let parsed = StartupRequest::parse(&args(&["--home=/tmp/cvdemo", &existing()]))
            .expect("both forms together");
        assert_eq!(parsed.home, Some(PathBuf::from("/tmp/cvdemo")));
        assert_eq!(parsed.inputs, vec![PathBuf::from(existing())]);
    }

    #[test]
    #[cfg(windows)]
    fn only_a_real_handle_counts_as_readable_stderr() {
        // The two spellings of "this process has nowhere to write".
        assert!(!handle_is_live(0));
        assert!(!handle_is_live(-1));
        // A console, a pipe or a file redirect is a reader.
        assert!(handle_is_live(3));
        assert!(handle_is_live(0x0000_0000_0042_00e8));
    }

    #[test]
    fn the_alert_repeats_the_failure_instead_of_replacing_it() {
        let (title, description) =
            alert_text("startup failed (CV-2101): the data root is unwritable");
        // The caption names the component, never a vague "Error".
        assert_eq!(title, "Classveil Desktop");
        // §16.3: the reason and its traceable code reach the user unchanged.
        assert!(description.starts_with("startup failed (CV-2101): "));
        assert!(description.contains("CV-2101"));
        // And the box says which binary answered.
        assert!(description.contains("Executable: "));
    }
}
