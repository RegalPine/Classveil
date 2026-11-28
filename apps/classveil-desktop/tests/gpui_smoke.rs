//! gpui render-surface smoke tests (M7 migration, §S8).
//!
//! The egui-era tests drove a raw-input queue and counted draw commands. gpui
//! 0.2.2 exposes no observable list of primitives, so what can be proven
//! automatically moves up one level: the tree must build and paint, the keymap
//! must turn a keystroke into an action the shell hears, a field must read back
//! what was typed into it, and the tables the binary binds must parse. Those
//! four are exactly the seams a regression would slip through.

use std::path::Path;
use std::sync::Arc;

use classveil_desktop::app::{BodyPlan, Workbench};
use classveil_desktop::bootstrap::DesktopBootstrap;
use classveil_desktop::input::TextInput;
use classveil_desktop::{Installed, commands, fonts, input};
use futures::{FutureExt, StreamExt};
use gpui::{Entity, TestAppContext, VisualTestContext};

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

/// Reads the painted shell's render contract.
fn plan(shell: &Entity<Workbench>, cx: &mut VisualTestContext) -> BodyPlan {
    cx.update(|_window, app| shell.read(app).body_plan())
}

/// Reads back a field's value, the only public view of what was typed.
fn text(field: &Entity<TextInput>, cx: &mut VisualTestContext) -> String {
    cx.update(|_window, app| field.read(app).value().to_owned())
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
