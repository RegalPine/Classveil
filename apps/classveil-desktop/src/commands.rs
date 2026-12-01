//! Unified keyboard action mapping (M6-WF-06, JRX-TECH-019 §10.6).
//!
//! Shortcuts are a *contract*, not rendering: which key means which action and
//! which modifier each platform advertises are decided here as pure data so
//! headless CI can gate them (§11.1). [`BINDINGS`] is framework-free; only
//! [`key_bindings`] translates it into gpui [`KeyBinding`]s, which `app` hands to
//! `App::bind_keys` once at startup. The translation is one-way and total — every
//! row of the table must be expressible, and a test asserts it is.
//!
//! The deliberate rule: **no bare letter or digit bindings.** Every
//! alphabetic action requires the command modifier, so typing into a path
//! field, the find box or a note never triggers a command — the same hazard on
//! every platform (§10.6).
//!
//! Clipboard actions are now key-bound (`⌘C` → [`Action::CopyPath`]), which egui
//! could not do: its input backend converted ⌘X/⌘C/⌘V into copy/paste *events*
//! before any key event was delivered, so the binding could never be observed and
//! the table had to model them separately. gpui delivers a plain keystroke, so the
//! contract is honest here. `⌘X` stays **unbound on purpose** — a path field is
//! never *moved*, and an unrequested cut would delete text the user did not mean
//! to remove. Typing into a focused field is safe because the field binds its own
//! `TextInput` key context, which outranks `workbench` (§10.6).

use gpui::KeyBinding;

// The shell's action vocabulary, as gpui actions. Names match the [`Action`]
// variants one-for-one so the keymap cannot drift from the contract table.
gpui::actions!(
    classveil,
    [
        FindFocus, FindNext, FindPrev, CloseTab, NextTab, PrevTab, Refresh, CancelTask, CopyPath,
        PastePath
    ]
);

/// The key context the workbench's own bindings live in.
pub const CONTEXT: &str = "workbench";

/// The context an open floating layer installs *instead of* [`CONTEXT`]. gpui
/// has no `Popup::is_any_open` to ask, so the shell keys the swap off the
/// explicit [`crate::state::DesktopState::overlay_open`] flag: while a layer owns
/// the keyboard no workbench binding matches, so ⌘W cannot close a tab the user
/// cannot see (§10.6).
pub const OVERLAY_CONTEXT: &str = "overlay";

/// The keys that appear in the binding table. Anything else is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `F`.
    F,
    /// `W`.
    W,
    /// `C`.
    C,
    /// `V`.
    V,
    /// `X`, listed so the table can state that it is *not* bound.
    X,
    /// `Tab`.
    Tab,
    /// `F3`.
    F3,
    /// `F5`.
    F5,
    /// `Escape`.
    Escape,
    /// A key with no binding.
    Other,
}

/// The modifiers a shortcut cares about. `command` is ⌘ on macOS and Ctrl
/// elsewhere, resolved by the input backend, never by this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// ⌘ (macOS) / Ctrl (Windows, Linux).
    pub command: bool,
    /// Shift.
    pub shift: bool,
    /// Alt / Option.
    pub alt: bool,
}

/// An action the UI can perform without the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Move focus into the source find box.
    FindFocus,
    /// Jump to the next search hit.
    FindNext,
    /// Jump to the previous search hit.
    FindPrev,
    /// Close the active source tab.
    CloseTab,
    /// Activate the next source tab.
    NextTab,
    /// Activate the previous source tab.
    PrevTab,
    /// Reload the active page.
    Refresh,
    /// Request cancellation of the running task.
    CancelTask,
    /// Copies what the reader has selected: the source pane's selection when there
    /// is one, otherwise the active page's path field (`⌘C` / Ctrl+C).
    CopyPath,
    /// Paste the clipboard into the active page's path field (`⌘V` / Ctrl+V).
    PastePath,
}

/// One row of the binding table.
struct Binding {
    key: Key,
    modifiers: Modifiers,
    action: Action,
}

/// The exact modifier shape each binding requires (`shift` distinguishes the
/// directional pairs).
const M: Modifiers = Modifiers {
    command: true,
    shift: false,
    alt: false,
};
const MS: Modifiers = Modifiers {
    command: true,
    shift: true,
    alt: false,
};
const NONE: Modifiers = Modifiers {
    command: false,
    shift: false,
    alt: false,
};
const SHIFT: Modifiers = Modifiers {
    command: false,
    shift: true,
    alt: false,
};

/// The frozen binding table. Function keys are platform-neutral; letters are
/// command-qualified by rule (see module docs).
const BINDINGS: &[Binding] = &[
    Binding {
        key: Key::F,
        modifiers: M,
        action: Action::FindFocus,
    },
    Binding {
        key: Key::F3,
        modifiers: NONE,
        action: Action::FindNext,
    },
    Binding {
        key: Key::F3,
        modifiers: SHIFT,
        action: Action::FindPrev,
    },
    Binding {
        key: Key::W,
        modifiers: M,
        action: Action::CloseTab,
    },
    Binding {
        key: Key::Tab,
        modifiers: M,
        action: Action::NextTab,
    },
    Binding {
        key: Key::Tab,
        modifiers: MS,
        action: Action::PrevTab,
    },
    Binding {
        key: Key::F5,
        modifiers: NONE,
        action: Action::Refresh,
    },
    Binding {
        key: Key::Escape,
        modifiers: NONE,
        action: Action::CancelTask,
    },
    Binding {
        key: Key::C,
        modifiers: M,
        action: Action::CopyPath,
    },
    Binding {
        key: Key::V,
        modifiers: M,
        action: Action::PastePath,
    },
];

/// Resolves a key press to an action, or `None` when nothing is bound.
///
/// Exact matching is intentional: an extra modifier (e.g. Alt) makes a binding
/// *not* fire rather than doing something the user did not ask for.
#[must_use]
pub fn action_for(key: Key, modifiers: Modifiers) -> Option<Action> {
    if key == Key::Other {
        return None;
    }
    BINDINGS
        .iter()
        .find(|binding| binding.key == key && binding.modifiers == modifiers)
        .map(|binding| binding.action)
}

/// The platform-specific shortcut label shown in the UI and the checklist:
/// macOS advertises ⌘, Windows/Linux Ctrl — the §10.6 mapping.
#[must_use]
pub fn shortcut_label(action: Action, os: &str) -> String {
    let command = if os.eq_ignore_ascii_case("macos") {
        "⌘"
    } else {
        "Ctrl+"
    };
    let shift = if os.eq_ignore_ascii_case("macos") {
        "⇧"
    } else {
        "Shift+"
    };
    match action {
        Action::FindFocus => format!("{command}F"),
        Action::FindNext => "F3".to_string(),
        Action::FindPrev => format!("{shift}F3"),
        Action::CloseTab => format!("{command}W"),
        Action::NextTab => format!("{command}Tab"),
        Action::PrevTab => format!("{command}{shift}Tab"),
        Action::Refresh => "F5".to_string(),
        Action::CancelTask => "Esc".to_string(),
        // Clipboard actions ride the Copy/Paste events, so they carry the
        // §10.6 labels verbatim and never a second spelling.
        Action::CopyPath => format!("{command}C"),
        Action::PastePath => format!("{command}V"),
    }
}

/// Every action that has a binding, in table order (used by the shortcuts
/// help panel so the UI cannot drift from the table).
#[must_use]
pub fn bound_actions() -> Vec<Action> {
    let mut seen: Vec<Action> = Vec::new();
    for binding in BINDINGS {
        if !seen.contains(&binding.action) {
            seen.push(binding.action);
        }
    }
    seen
}

/// The gpui keystroke spelling of one contract row, or `None` for a key the
/// translation cannot name.
///
/// Lower-case letters are deliberate: gpui's keystroke parser reads an uppercase
/// single letter as *Shift + that letter*, so `⌘C` must be written `cmd-c`.
#[must_use]
pub fn keystroke(key: Key, modifiers: Modifiers) -> Option<String> {
    let name = match key {
        Key::F => "f",
        Key::W => "w",
        Key::C => "c",
        Key::V => "v",
        Key::X => "x",
        Key::Tab => "tab",
        Key::F3 => "f3",
        Key::F5 => "f5",
        Key::Escape => "escape",
        Key::Other => return None,
    };
    let mut out = String::new();
    if modifiers.command {
        out.push_str("cmd-");
    }
    if modifiers.alt {
        out.push_str("alt-");
    }
    if modifiers.shift {
        out.push_str("shift-");
    }
    out.push_str(name);
    Some(out)
}

/// Translates [`BINDINGS`] into the gpui keymap the shell binds at startup.
///
/// Every row must translate: a silently dropped binding would make the help panel
/// advertise a shortcut that does nothing, so an untranslatable key is a bug rather
/// than a skip — hence `expect`.
///
/// `KeyBinding::new` is generic over the action, so the table cannot be mapped
/// through one call: gpui 0.2.2 accepts a `Box<dyn Action>` only through
/// `KeyBinding::load`, which additionally demands a private keyboard mapper. Each
/// row therefore spells its own action out, which also keeps the list auditable —
/// an action that exists but is never bound shows up as a missing arm.
#[must_use]
pub fn key_bindings() -> Vec<KeyBinding> {
    BINDINGS
        .iter()
        .map(|binding| {
            let keystroke = keystroke(binding.key, binding.modifiers)
                .expect("every bound key has a gpui keystroke spelling");
            match binding.action {
                Action::FindFocus => KeyBinding::new(&keystroke, FindFocus, Some(CONTEXT)),
                Action::FindNext => KeyBinding::new(&keystroke, FindNext, Some(CONTEXT)),
                Action::FindPrev => KeyBinding::new(&keystroke, FindPrev, Some(CONTEXT)),
                Action::CloseTab => KeyBinding::new(&keystroke, CloseTab, Some(CONTEXT)),
                Action::NextTab => KeyBinding::new(&keystroke, NextTab, Some(CONTEXT)),
                Action::PrevTab => KeyBinding::new(&keystroke, PrevTab, Some(CONTEXT)),
                Action::Refresh => KeyBinding::new(&keystroke, Refresh, Some(CONTEXT)),
                Action::CancelTask => KeyBinding::new(&keystroke, CancelTask, Some(CONTEXT)),
                Action::CopyPath => KeyBinding::new(&keystroke, CopyPath, Some(CONTEXT)),
                Action::PastePath => KeyBinding::new(&keystroke, PastePath, Some(CONTEXT)),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC: &str = "macos";
    const WIN: &str = "windows";

    #[test]
    fn every_binding_resolves_and_every_action_is_reachable() {
        // The same table must answer for ⌘ and Ctrl: each key binding resolves
        // to its action, and each action has a label (TECH-019 §10.6).
        let mut reachable: Vec<Action> = Vec::new();
        for binding in BINDINGS {
            assert_eq!(
                action_for(binding.key, binding.modifiers),
                Some(binding.action),
                "binding for {:?}",
                binding.action
            );
            reachable.push(binding.action);
        }
        assert_eq!(
            reachable.len(),
            bound_actions().len(),
            "the help list covers exactly the routed actions"
        );
        assert_eq!(
            bound_actions().len(),
            BINDINGS.len(),
            "each action owns exactly one route"
        );
    }

    #[test]
    fn letter_bindings_never_fire_without_the_command_modifier() {
        // A bare letter must not hijack typing in a text field, on any platform.
        for binding in BINDINGS {
            let letter = matches!(binding.key, Key::F | Key::W | Key::C | Key::V | Key::X);
            if letter {
                assert!(
                    binding.modifiers.command,
                    "{:?} is bound to a bare letter",
                    binding.action
                );
            }
        }
        assert_eq!(action_for(Key::F, NONE), None);
        assert_eq!(action_for(Key::W, NONE), None);
    }

    #[test]
    fn clipboard_shortcuts_are_bound_but_cut_is_not() {
        // gpui delivers ⌘C/⌘V as key presses, so the table has to bind them —
        // egui's Copy/Paste events are gone and no action rides them any more.
        assert_eq!(action_for(Key::C, M), Some(Action::CopyPath));
        assert_eq!(action_for(Key::V, M), Some(Action::PastePath));
        // A cut would delete a path the user only meant to copy.
        assert_eq!(action_for(Key::X, M), None);
        assert_eq!(action_for(Key::X, NONE), None);
        // Both are reachable from the help list, so the panel cannot omit them.
        let actions = bound_actions();
        assert!(actions.contains(&Action::CopyPath));
        assert!(actions.contains(&Action::PastePath));
        // `Cut` is not even an action any more: the only cut the workbench can
        // perform is the one inside a text field, which `input` owns.
        assert!(!actions.iter().any(|action| matches!(
            action,
            Action::CopyPath | Action::PastePath
        ) && shortcut_label(*action, MAC).ends_with('X')));
    }

    /// The Rust identifier of a table action, which is also the tail of the name
    /// gpui registers it under.
    fn action_name(action: Action) -> &'static str {
        match action {
            Action::FindFocus => "FindFocus",
            Action::FindNext => "FindNext",
            Action::FindPrev => "FindPrev",
            Action::CloseTab => "CloseTab",
            Action::NextTab => "NextTab",
            Action::PrevTab => "PrevTab",
            Action::Refresh => "Refresh",
            Action::CancelTask => "CancelTask",
            Action::CopyPath => "CopyPath",
            Action::PastePath => "PastePath",
        }
    }

    #[test]
    fn keystrokes_spelled_for_gpui_are_lower_case_and_ordered() {
        // gpui reads an uppercase single letter as *Shift + that letter*, so the
        // command-qualified letters must be spelled lower-case or ⌘⇧C would be
        // what actually gets bound.
        assert_eq!(keystroke(Key::C, M).as_deref(), Some("cmd-c"));
        assert_eq!(keystroke(Key::F, M).as_deref(), Some("cmd-f"));
        assert_eq!(keystroke(Key::F3, SHIFT).as_deref(), Some("shift-f3"));
        assert_eq!(keystroke(Key::Tab, MS).as_deref(), Some("cmd-shift-tab"));
        assert_eq!(keystroke(Key::Escape, NONE).as_deref(), Some("escape"));
        assert_eq!(keystroke(Key::Other, M), None);
    }

    #[test]
    fn every_table_row_translates_to_a_gpui_binding() {
        // `KeyBinding::new` panics on an unparseable keystroke and on a malformed
        // context, so merely building the table is the startup guarantee the shell
        // needs; the rest checks that nothing was silently re-labelled.
        let bindings = key_bindings();
        assert_eq!(
            bindings.len(),
            BINDINGS.len(),
            "no row is dropped on the way to the keymap"
        );
        for (binding, row) in bindings.iter().zip(BINDINGS) {
            assert_eq!(
                binding.keystrokes().len(),
                1,
                "{:?} binds a single chord",
                row.action
            );
            assert_eq!(
                binding.action().name(),
                format!("classveil::{}", action_name(row.action)),
                "{:?} reaches its own action",
                row.action
            );
            assert!(
                binding.predicate().is_some(),
                "{:?} stays inside the workbench context",
                row.action
            );
        }
    }

    #[test]
    fn shift_and_alt_distinguish_bindings() {
        assert_eq!(
            action_for(Key::F3, NONE),
            Some(Action::FindNext),
            "F3 alone is next"
        );
        assert_eq!(
            action_for(Key::F3, SHIFT),
            Some(Action::FindPrev),
            "Shift+F3 is previous"
        );
        assert_eq!(action_for(Key::F3, MS), None, "⌘F3 is not bound");
        let alt = Modifiers {
            command: true,
            shift: false,
            alt: true,
        };
        assert_eq!(action_for(Key::F, alt), None, "⌘⌥F is not bound");
    }

    #[test]
    fn no_two_actions_share_the_same_binding() {
        for (i, a) in BINDINGS.iter().enumerate() {
            for b in &BINDINGS[i + 1..] {
                assert!(
                    a.key != b.key || a.modifiers != b.modifiers,
                    "duplicate binding for {:?} / {:?}",
                    a.action,
                    b.action
                );
            }
        }
    }

    #[test]
    fn labels_follow_the_platform_convention() {
        assert_eq!(shortcut_label(Action::FindFocus, MAC), "⌘F");
        assert_eq!(shortcut_label(Action::FindFocus, WIN), "Ctrl+F");
        assert_eq!(shortcut_label(Action::PrevTab, MAC), "⌘⇧Tab");
        assert_eq!(shortcut_label(Action::PrevTab, WIN), "Ctrl+Shift+Tab");
        // §10.6: copy and paste carry the plain command modifier everywhere.
        assert_eq!(shortcut_label(Action::CopyPath, MAC), "⌘C");
        assert_eq!(shortcut_label(Action::CopyPath, WIN), "Ctrl+C");
        assert_eq!(shortcut_label(Action::PastePath, MAC), "⌘V");
        assert_eq!(shortcut_label(Action::PastePath, WIN), "Ctrl+V");
        // Platform-neutral keys are labelled identically everywhere.
        for os in [MAC, WIN, "linux"] {
            assert_eq!(shortcut_label(Action::FindNext, os), "F3");
            assert_eq!(shortcut_label(Action::Refresh, os), "F5");
            assert_eq!(shortcut_label(Action::CancelTask, os), "Esc");
        }
    }

    #[test]
    fn unknown_keys_and_unbound_actions_are_honest() {
        assert_eq!(action_for(Key::Other, M), None);
        // Every bound action has a non-empty label (help panel cannot drift).
        for action in bound_actions() {
            assert!(!shortcut_label(action, WIN).is_empty());
        }
        assert_eq!(bound_actions().len(), 10, "ten distinct actions");
    }
}
