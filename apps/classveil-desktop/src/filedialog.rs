//! Native file / folder dialog bridge (JRX-M5-WF-110 §12, TECH-013 §5.2-§5.4,
//! §5.8).
//!
//! Only [`pick`] touches the operating system. The *decisions* around a pick —
//! which dialog shape a [`PickTarget`] needs, which types it offers and where
//! it opens — are pure and unit-tested here, so the headless CI gates still
//! cover everything except the OS call itself (§13.1: rendering and native
//! dialogs are not tested).
//!
//! The dialog is modal and therefore synchronous: it blocks the `App::update`
//! call while the user chooses, which is exactly what a native open panel does.
//! Long work is unaffected, because decompiles run on the [`crate::runtime`]
//! worker and report through messages — a task keeps progressing behind an open
//! dialog and is never paused by picking (§7.1, DT-018).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use crate::state::PickTarget;

/// Type filters offered by the file pickers. These are exactly the shapes
/// [`crate::runtime::detect_input_source`] can classify, so the dialog never
/// offers a file the Input Service would reject (§5.3, DT-005).
pub const INPUT_FILTERS: [(&str, &[&str]); 2] = [
    ("Java class", &["class"]),
    ("Java archive", &["jar", "zip", "war", "ear"]),
];

/// The outcome of one pick attempt.
///
/// `Unavailable` is deliberately distinct from [`PickOutcome::Cancelled`]: a
/// platform that could not show a dialog is reported as a failure and never
/// rendered as a deliberate dismissal (§9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickOutcome {
    /// The user chose a path.
    Picked(PathBuf),
    /// The user dismissed the dialog; nothing changes.
    Cancelled,
    /// No dialog could be shown, with a user-facing reason (§9.1).
    Unavailable(String),
}

/// The dialog title for one target: a fixed prefix plus the target's stable
/// label, so the panel says what it is asking for in the same words the status
/// bar uses afterwards (§12.2).
#[must_use]
pub fn title(target: PickTarget) -> String {
    format!("Select {}", target.label())
}

/// The directory a picker should open in: the parent of whatever text the field
/// already holds, so re-picking starts where the user was. An empty field, a
/// path whose parent does not exist, or a bare relative name yields `None` and
/// the OS shows its own default location — no directory is invented (§9.3).
#[must_use]
pub fn start_dir(current: &str) -> Option<PathBuf> {
    let trimmed = current.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = Path::new(trimmed);
    let parent = if candidate.is_dir() {
        candidate
    } else {
        candidate.parent()?
    };
    parent.is_dir().then(|| parent.to_path_buf())
}

/// Opens the platform dialog for one target.
///
/// Never panics into the UI loop: a backend that cannot initialise (no XDG
/// portal on a Linux session, an unsupported platform) is reported as
/// [`PickOutcome::Unavailable`] so the page can still be used by typing the
/// path (§9.1: a failure surfaces with a stable, displayable message).
pub fn pick(target: PickTarget, start: Option<&Path>) -> PickOutcome {
    let attempted = catch_unwind(AssertUnwindSafe(|| {
        let dialog = rfd::FileDialog::new().set_title(title(target));
        let dialog = if let Some(dir) = start {
            dialog.set_directory(dir)
        } else {
            dialog
        };
        if target.is_directory() {
            dialog.pick_folder()
        } else {
            let mut dialog = dialog;
            for (name, extensions) in INPUT_FILTERS {
                dialog = dialog.add_filter(name, extensions);
            }
            dialog.pick_file()
        }
    }));
    match attempted {
        Ok(Some(path)) => PickOutcome::Picked(path),
        Ok(None) => PickOutcome::Cancelled,
        Err(_) => PickOutcome::Unavailable(
            "no native file dialog is available in this session; type the path instead".to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_cover_exactly_the_input_taxonomy() {
        let offered: Vec<&str> = INPUT_FILTERS
            .iter()
            .flat_map(|(_, extensions)| extensions.iter().copied())
            .collect();
        for extension in ["class", "jar", "zip", "war", "ear"] {
            assert!(
                offered.contains(&extension),
                "{extension} is a supported input and must be offered"
            );
        }
        // Nothing outside the classified set is advertised.
        assert!(!offered.contains(&"exe"));
        assert!(!offered.contains(&"java"));
    }

    #[test]
    fn titles_are_stable_per_target() {
        assert_eq!(title(PickTarget::InputFile), "Select input class / archive");
        assert_eq!(
            title(PickTarget::ExportDirectory),
            "Select export directory"
        );
    }

    #[test]
    fn start_dir_follows_the_existing_field_text() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let file = tmp.path().join("Constants.class");
        std::fs::write(&file, b"not a real class").expect("write");

        // A file path opens in its directory; a directory path opens there.
        assert_eq!(
            start_dir(&file.display().to_string()).as_deref(),
            Some(tmp.path())
        );
        assert_eq!(
            start_dir(&tmp.path().display().to_string()).as_deref(),
            Some(tmp.path())
        );
        // Whitespace-only text, a missing parent and a bare relative name all
        // resolve to "let the OS decide" rather than a fabricated location.
        assert_eq!(start_dir("   "), None);
        assert_eq!(start_dir(""), None);
        assert_eq!(start_dir("/nonexistent-root/depth/file.class"), None);
        assert_eq!(start_dir("relative.class"), None);
    }

    #[test]
    fn cancelled_and_unavailable_stay_distinguishable() {
        // The two no-path outcomes must not collapse (§9.3).
        assert_ne!(
            PickOutcome::Cancelled,
            PickOutcome::Unavailable("nope".into())
        );
    }
}
