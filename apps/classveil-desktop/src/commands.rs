//! Unified keyboard action mapping (M6-WF-06, JRX-TECH-019 §10.6).
//!
//! Shortcuts are a *contract*, not rendering: which key means which action and
//! which modifier each platform advertises are decided here as pure data so
//! headless CI can gate them (§11.1). `app` is the only module that turns an
//! [`egui::Key`] into a [`Key`] and calls [`action_for`], and it always asks
//! egui for the *platform-correct* command modifier (`Modifiers::command` is
//! ⌘ on macOS and Ctrl on Windows/Linux), so one binding table serves all three.
//!
//! The deliberate rule: **no bare letter or digit bindings.** Every
//! alphabetic action requires the command modifier, so typing into a path
//! field, the find box or a note never triggers a command — the same hazard on
//! every platform (§10.6).
//!
//! Clipboard actions are a special case and are resolved through
//! [`action_for_event`] instead of the key table. The input backend turns
//! ⌘X / ⌘C / ⌘V (and the Windows Shift+Insert variants) into [`Event::Cut`],
//! [`Event::Copy`] and [`Event::Paste`] *before* any key event is delivered, so
//! a `⌘C`-style binding can never be observed as a key press on any platform.
//! Modelling them as events is what keeps this table a truthful contract, and
//! it is also exactly the §10.6 mapping (复制 Ctrl/⌘+C, 粘贴 Ctrl/⌘+V).

/// The keys that appear in the binding table. Anything else is `Other`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// `F`.
    F,
    /// `W`.
    W,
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

/// A clipboard event the backend delivers instead of a key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// `Ctrl`/`⌘`+X, delivered as a cut request.
    Cut,
    /// `Ctrl`/`⌘`+C, delivered as a copy request.
    Copy,
    /// `Ctrl`/`⌘`+V with the clipboard text already resolved.
    Paste,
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
    /// Copy the active page's path field to the clipboard (`Copy` event).
    CopyPath,
    /// Paste the clipboard into the active page's path field (`Paste` event).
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

/// Resolves a clipboard event to its path action.
///
/// `Cut` is deliberately unbound: a path field is never *moved*, and an
/// unrequested cut would delete text the user did not mean to remove.
#[must_use]
pub fn action_for_event(event: Event) -> Option<Action> {
    match event {
        Event::Copy => Some(Action::CopyPath),
        Event::Paste => Some(Action::PastePath),
        Event::Cut => None,
    }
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
/// help panel so the UI cannot drift from the table). Clipboard actions are
/// event-bound rather than key-bound, so they are appended from the event map.
#[must_use]
pub fn bound_actions() -> Vec<Action> {
    let mut seen: Vec<Action> = Vec::new();
    for binding in BINDINGS {
        if !seen.contains(&binding.action) {
            seen.push(binding.action);
        }
    }
    for event in [Event::Copy, Event::Paste] {
        if let Some(action) = action_for_event(event)
            && !seen.contains(&action)
        {
            seen.push(action);
        }
    }
    seen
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
        let mut reachable = vec![Action::CopyPath, Action::PastePath];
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
            BINDINGS.len() + 2,
            "each action owns exactly one route"
        );
    }

    #[test]
    fn letter_bindings_never_fire_without_the_command_modifier() {
        // A bare letter must not hijack typing in a text field, on any platform.
        for binding in BINDINGS {
            let letter = matches!(binding.key, Key::F | Key::W);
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
    fn clipboard_actions_come_from_events_and_cut_is_unbound() {
        assert_eq!(action_for_event(Event::Copy), Some(Action::CopyPath));
        assert_eq!(action_for_event(Event::Paste), Some(Action::PastePath));
        // A cut would delete a path the user only meant to copy.
        assert_eq!(action_for_event(Event::Cut), None);
        // Both are reachable from the help list, so the panel cannot omit them.
        let actions = bound_actions();
        assert!(actions.contains(&Action::CopyPath));
        assert!(actions.contains(&Action::PastePath));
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
