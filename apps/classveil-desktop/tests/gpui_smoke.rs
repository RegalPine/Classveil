//! gpui render-surface smoke tests (M7 migration, §S8).
//!
//! The egui-era tests drove a raw-input queue and counted draw commands. gpui
//! 0.2.2 exposes no observable list of primitives, so what can be proven
//! automatically moves up one level: the tree must build and paint, the keymap
//! must turn a keystroke into an action the shell hears, a field must read back
//! what was typed into it, the tables the binary binds must parse, and a path the
//! process was launched with must end up as a task the workbench runs. Those are
//! exactly the seams a regression would slip through.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use classveil_desktop::app::{BodyPlan, Workbench};
use classveil_desktop::bootstrap::DesktopBootstrap;
use classveil_desktop::input::TextInput;
use classveil_desktop::{Installed, commands, fonts, input};
use futures::{FutureExt, StreamExt};
use gpui::{Entity, TestAppContext, VisualTestContext};

/// Absolute path to a Java 8 corpus class at the repository root, the same subject
/// the integration suite decompiles.
fn corpus_class(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/java8")
        .join(format!("{name}.class"))
}

/// Packs two corpus classes into a stored jar, the same fixture shape CLI-007 builds.
///
/// An archive is the input a double-clicked jar actually is, and it is a different
/// `InputSource` from a single class file: read through the desktop's *full* service
/// graph, not the CLI's store-free one-shot context. Stored entries, so the archive
/// is a container here and never a compression test.
fn corpus_jar(dir: &Path) -> PathBuf {
    use std::io::Write;
    use zip::CompressionMethod;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    let path = dir.join("two.jar");
    let file = std::fs::File::create(&path).expect("create jar");
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for name in ["Constants", "Minimal"] {
        let bytes = std::fs::read(corpus_class(name)).expect("read corpus class");
        writer
            .start_file(format!("{name}.class"), options)
            .expect("start entry");
        writer.write_all(&bytes).expect("write entry");
    }
    writer.finish().expect("finish jar");
    path
}

/// Boots a workbench over a throwaway data directory, the way `main` does:
/// keymaps first, then the window (whose creation paints the first frame).
fn boot(cx: &mut TestAppContext) -> (Entity<Workbench>, VisualTestContext, tempfile::TempDir) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let startup = DesktopBootstrap::start_at(Some(tmp.path().to_path_buf()))
        .expect("desktop bootstrap over a temp home");
    let context = Arc::clone(&startup.context);
    cx.update(|app| {
        app.bind_keys(commands::key_bindings());
        app.bind_keys(input::default_key_bindings());
    });
    let (shell, window) = cx.add_window_view(move |_window, cx| {
        let mut shell = Workbench::new(context, cx);
        shell.report_fonts(Installed::Builtin {
            reason: "smoke harness installs no font",
        });
        shell
    });
    // `VisualTestContext` is the window-side half of `TestAppContext`; cloning it
    // keeps the assertion code free of the borrow the helper handed back.
    (shell, window.clone(), tmp)
}

/// [`boot`], with the paths the process would have been launched with.
///
/// Feeding them through the window-building closure is the point: that is where
/// `main` hands a double-clicked jar over, and a test that called
/// [`Workbench::open_startup_paths`] afterwards would cover the method but not the
/// wiring that made the reported bug ("no reaction") possible.
fn boot_with_paths(
    cx: &mut TestAppContext,
    paths: Vec<PathBuf>,
) -> (Entity<Workbench>, VisualTestContext, tempfile::TempDir) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let startup = DesktopBootstrap::start_at(Some(tmp.path().to_path_buf()))
        .expect("desktop bootstrap over a temp home");
    let context = Arc::clone(&startup.context);
    cx.update(|app| {
        app.bind_keys(commands::key_bindings());
        app.bind_keys(input::default_key_bindings());
    });
    let (shell, window) = cx.add_window_view(move |_window, cx| {
        let mut shell = Workbench::new(context, cx);
        shell.open_startup_paths(paths);
        shell
    });
    (shell, window.clone(), tmp)
}

/// Reads the painted shell's render contract.
fn plan(shell: &Entity<Workbench>, cx: &mut VisualTestContext) -> BodyPlan {
    cx.update(|_window, app| shell.read(app).body_plan())
}

/// Reads back a field's value, the only public view of what was typed.
fn text(field: &Entity<TextInput>, cx: &mut VisualTestContext) -> String {
    cx.update(|_window, app| field.read(app).value().to_owned())
}

/// Pumps the shell until `ready` holds, and reports whether it ever did.
///
/// The producers being waited on are `std::thread`s — the loader that reads or
/// creates the session's project and the runner that submits a decompile — so
/// gpui's `run_until_parked` cannot wait for them by itself: it parks on the
/// channels, and only wall-clock time lets a worker put something into one (§7.1).
/// A stalled assertion therefore means a message was dropped or a pipeline never
/// finished, not that the machine was slow — the archive test waits on a real
/// decompile reaching its end.
fn wait_for(
    shell: &Entity<Workbench>,
    cx: &mut TestAppContext,
    ready: impl Fn(&Workbench) -> bool,
) -> bool {
    for _ in 0..1200 {
        cx.run_until_parked();
        if cx.read(|app| ready(shell.read(app))) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    cx.read(|app| ready(shell.read(app)))
}

#[gpui::test]
fn a_fresh_shell_paints_its_first_frame(cx: &mut TestAppContext) {
    // `open_window` draws once before it returns, so this test only passes if the
    // whole tree — fixed toolbar, uniform list, status rail and every `Mark`
    // canvas — laid out and painted without panicking.
    let (shell, mut cx, _tmp) = boot(cx);
    assert_eq!(
        cx.windows().len(),
        1,
        "the harness opens exactly one window"
    );
    assert_eq!(
        plan(&shell, &mut cx),
        BodyPlan::Idle { error: false },
        "a clean boot over an empty home is the open prompt, not a spinner or an error"
    );
    assert!(
        !cx.update(|_window, app| shell.read(app).data_root())
            .is_empty(),
        "the painted shell is bound to a real data directory"
    );
}

#[gpui::test]
fn a_keystroke_becomes_an_action_the_shell_hears(cx: &mut TestAppContext) {
    // The chain the migration replaced: egui turned ⌘F into a raw event the shell
    // polled for; gpui resolves the keystroke against the keymap and dispatches a
    // typed action along the *focus path*, which is why the shell focuses its own
    // root node (TECH-019 §10.6).
    let (shell, mut cx, _tmp) = boot(cx);
    let mut notices = cx.notifications(&shell);
    // gpui spells a modifier chord with `-`; `+` is not a separator.
    cx.simulate_keystrokes("cmd-f");
    assert!(
        notices.next().now_or_never().is_some(),
        "⌘F must reach the shell through the keymap and repaint it"
    );
    // On an empty shell ⌘F is refused with a report rather than silently dropped
    // (DT-027's rule), which is a repaint the test can see. The positive path —
    // the keyboard actually moving into the find box — needs a loaded source and is
    // asserted in `app::tests::a_shortcut_hands_the_keyboard_to_the_find_field`.
    //
    // The other half: a chord that is *not* in the table must not be heard.
    let mut quiet = cx.notifications(&shell);
    cx.simulate_keystrokes("cmd-k");
    assert!(
        quiet.next().now_or_never().is_none(),
        "an unbound keystroke must not reach the shell"
    );
}

#[gpui::test]
fn a_field_reads_back_what_was_typed(cx: &mut TestAppContext) {
    // The find box is the only editable field on the single screen, and gpui
    // ships no text input to borrow: the hand-rolled one has to actually accept
    // IME-shaped input through `Window::handle_input`.
    cx.update(|app| app.bind_keys(input::default_key_bindings()));
    let (field, cx) = cx.add_window_view(|_window, cx| TextInput::new(cx).with_value("a.jar"));
    assert_eq!(
        text(&field, cx),
        "a.jar",
        "a field seeded from the shell keeps its value verbatim"
    );
    // Only a focused field installs an input handler, so the caret has to be
    // placed the way a click would place it.
    let handle = cx.update(|_window, app| field.read(app).focus_handle());
    cx.update(|window, _app| window.focus(&handle));
    cx.simulate_input("B");
    assert_eq!(
        text(&field, cx),
        "Ba.jar",
        "typing inserts at the caret the widget owns"
    );
    cx.simulate_keystrokes("backspace");
    assert_eq!(
        text(&field, cx),
        "a.jar",
        "and deleting walks back over the same character"
    );
}

#[gpui::test]
fn both_keymaps_bind_without_panicking(cx: &mut TestAppContext) {
    // `KeyBinding::new` panics on an unparseable keystroke — in `main`, before a
    // window ever exists. Binding them the way the binary does is the only way to
    // catch that in CI.
    cx.update(|app| {
        app.bind_keys(commands::key_bindings());
        app.bind_keys(input::default_key_bindings());
    });
    assert!(
        !commands::key_bindings().is_empty(),
        "the shell's shortcut table has to reach the keymap"
    );
}

#[gpui::test]
fn the_font_adapter_only_claims_what_the_text_system_accepts(cx: &mut TestAppContext) {
    // `fonts::install` is the renderer-side half of the split in §S2: it may
    // report a family only if the text system can name it afterwards, and a host
    // with no candidate font must degrade rather than fail.
    let text_system = cx.text_system();
    match fonts::install(
        text_system,
        std::env::consts::OS,
        |path| Path::new(path).exists(),
        |path| std::fs::read(path).ok(),
    ) {
        Installed::Extended { family } => assert!(
            text_system
                .all_font_names()
                .iter()
                .any(|name| name.eq_ignore_ascii_case(family)),
            "{family} was reported as installed but the text system cannot name it"
        ),
        Installed::Builtin { .. } => {}
    }
    // Bytes the text system refuses can never be reported as a success: the shell
    // would then render with a face that does not exist.
    assert!(
        matches!(
            fonts::install(text_system, "macos", |_| true, |_| Some(vec![0u8; 8])),
            Installed::Builtin { .. }
        ),
        "an unreadable font file must degrade to the built-in faces"
    );
}

#[gpui::test]
fn a_path_from_the_shell_becomes_a_task_the_workbench_runs(cx: &mut TestAppContext) {
    // Two regressions live in this one test. The first: the exe started and then threw
    // the argument away, so a double-clicked jar looked like "no reaction". The
    // second only showed up after that was fixed — a launch also arrives *before* the
    // session's project exists, so the submission registered its input against a
    // project the store had never heard of, the field held the jar and nothing ran.
    // Asserting the field alone could not tell those two apart; asserting the task can.
    let jar = corpus_class("Minimal");
    let (shell, _window, _tmp) = boot_with_paths(cx, vec![jar.clone()]);
    // The project is what the submission was waiting on, so it is the first thing to
    // become true. Whether the launch was still held or already released by the time
    // the first frame returned is loader-thread timing and deliberately not asserted;
    // what is a contract is that it never stays held.
    assert!(
        wait_for(&shell, cx, Workbench::has_project),
        "the session reaches an owning project"
    );
    assert!(
        wait_for(&shell, cx, |this| this.selected_task().is_some()),
        "the launched path became a task once a project existed to own it"
    );
    assert_eq!(
        cx.read(|app| shell.read(app).decompile_field().to_owned()),
        jar.display().to_string(),
        "the launched path is the path that got submitted"
    );
    assert_eq!(
        cx.read(|app| shell.read(app).pending_open_count()),
        0,
        "nothing from the launch is left waiting"
    );
}

#[gpui::test]
fn a_launched_jar_ends_up_as_readable_source(cx: &mut TestAppContext) {
    // The reported shape: Explorer hands the exe a `.jar`. The test above proves a
    // launched path becomes a task; this one proves an *archive* does, through the
    // desktop's full service graph — the CLI's one-shot context never touches that
    // graph, and no desktop test had ever passed an `InputSource::Archive`.
    //
    // The end of the chain is asserted rather than the middle: a task that registered
    // but produced nothing would still have looked like "no reaction" to the reader.
    let jar_dir = tempfile::tempdir().expect("jar dir");
    let jar = corpus_jar(jar_dir.path());
    let (shell, _window, _tmp) = boot_with_paths(cx, vec![jar]);
    assert!(
        wait_for(&shell, cx, Workbench::has_project),
        "the session reaches an owning project"
    );
    assert!(
        wait_for(&shell, cx, |this| this.selected_task().is_some()),
        "the launched jar became a task rather than a field value"
    );
    assert!(
        wait_for(&shell, cx, |this| this.open_tab_count() > 0),
        "the finished jar produced at least one source tab"
    );
    // A tab is not the end of the chain; generated Java text is. `BodyPlan::Loaded`
    // carries the artifact count and the line count of the file on screen, so this is
    // what separates "an archive was registered" from "an archive was decompiled".
    assert!(
        wait_for(&shell, cx, |this| matches!(
            this.body_plan(),
            BodyPlan::Loaded { .. }
        )),
        "the shell reached a loaded source body"
    );
    let BodyPlan::Loaded { classes, rows, .. } = cx.read(|app| shell.read(app).body_plan()) else {
        unreachable!("the wait above just proved the body is loaded");
    };
    assert_eq!(
        classes, 2,
        "both classes the archive carried produced a source file"
    );
    assert!(rows > 0, "the file on screen has lines of source");
    assert_eq!(
        cx.read(|app| shell.read(app).pending_open_count()),
        0,
        "nothing from the launch is left waiting"
    );
}

#[gpui::test]
fn launching_without_a_path_still_opens_the_open_prompt(cx: &mut TestAppContext) {
    // The other half: an ordinary start must not gain a half-filled field or a
    // report about nothing just because the collection path now exists.
    let (shell, mut window, _tmp) = boot_with_paths(cx, Vec::new());
    assert!(
        cx.read(|app| shell.read(app).decompile_field().is_empty()),
        "no path was offered, so the field stays empty"
    );
    assert_eq!(plan(&shell, &mut window), BodyPlan::Idle { error: false });
    // The session's project still gets created, and the release that runs when it does
    // must find nothing to submit: an empty launch may not invent a task out of no
    // argument.
    assert!(
        wait_for(&shell, cx, Workbench::has_project),
        "the launch still reaches a project of its own"
    );
    assert_eq!(
        cx.read(|app| shell.read(app).pending_open_count()),
        0,
        "an empty launch leaves nothing queued"
    );
    assert_eq!(
        cx.read(|app| shell.read(app).selected_task().map(str::to_owned)),
        None,
        "nothing was launched, so no task was fabricated"
    );
}
