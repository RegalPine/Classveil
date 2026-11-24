//! UI state: navigation and per-page view state (JRX-M5-WF-110 §4.2–§4.3, §6).
//!
//! This module is pure — no egui, no services — so navigation, filters and the
//! state machine are unit-testable and never substitute for Domain state
//! (§15.2: "UI 状态不取代 Domain State"). Feature data lives behind
//! [`ViewState`]; this file only models *presentation* status.

use std::fmt::Debug;

/// The top-level pages reachable from the navigation rail (§4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Projects,
    Inputs,
    Decompile,
    Tasks,
    Results,
    SourceViewer,
    Artifacts,
    Diagnostics,
    Settings,
}

impl Page {
    /// All pages in navigation order (§4.2).
    pub const ALL: [Page; 10] = [
        Page::Dashboard,
        Page::Projects,
        Page::Inputs,
        Page::Decompile,
        Page::Tasks,
        Page::Results,
        Page::SourceViewer,
        Page::Artifacts,
        Page::Diagnostics,
        Page::Settings,
    ];

    /// The stable title shown in the page header (§12.2).
    pub fn title(self) -> &'static str {
        match self {
            Page::Dashboard => "Dashboard",
            Page::Projects => "Projects",
            Page::Inputs => "Inputs",
            Page::Decompile => "Decompile",
            Page::Tasks => "Task Center",
            Page::Results => "Result Explorer",
            Page::SourceViewer => "Java Source Viewer",
            Page::Artifacts => "Artifact Browser",
            Page::Diagnostics => "Diagnostics",
            Page::Settings => "Configuration",
        }
    }
}

/// The presentation status of a page's data (§6.2 `ViewState`).
///
/// `Empty` is distinct from `Loading` and `Error`: a freshly opened page must
/// not pretend to hold data, and a failure never silently collapses to empty
/// (§9.3). Unknown progress is never fabricated (§6.2, DT-006).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ViewState<T> {
    /// Nothing loaded yet.
    #[default]
    Idle,
    /// A load/action is in flight.
    Loading,
    /// Data is available.
    Ready(T),
    /// The load succeeded but produced no rows.
    Empty,
    /// The action failed; carries a user-facing message (§9.1).
    Error(String),
}

impl<T> ViewState<T> {
    /// Whether the view currently holds usable data.
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_))
    }

    /// Whether the view is in a failure state.
    pub fn is_error(&self) -> bool {
        matches!(self, Self::Error(_))
    }

    /// Borrows the inner data when ready.
    pub fn data(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }

    /// Maps the ready payload, preserving every non-ready state untouched.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> ViewState<U> {
        match self {
            Self::Ready(value) => ViewState::Ready(f(value)),
            Self::Idle => ViewState::Idle,
            Self::Loading => ViewState::Loading,
            Self::Empty => ViewState::Empty,
            Self::Error(message) => ViewState::Error(message),
        }
    }
}

/// The global, cross-page UI state (§4.3).
#[derive(Debug, Clone)]
pub struct DesktopState {
    /// The active page.
    pub active_page: Page,
    /// The currently selected project, shared across pages (§4.3).
    pub selected_project: Option<String>,
    /// The currently selected task, shared across Task/Result/Artifact/Diagnostic.
    pub selected_task: Option<String>,
    /// Whether a long-running action is in flight (drives the busy indicator,
    /// never a fake progress bar — §7.4).
    pub busy: bool,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self {
            active_page: Page::Dashboard,
            selected_project: None,
            selected_task: None,
            busy: false,
        }
    }
}

impl DesktopState {
    /// Navigates to a page (§4.2). Returns the newly active page.
    pub fn navigate(&mut self, page: Page) -> Page {
        self.active_page = page;
        page
    }

    /// Moves to the next/previous page in [`Page::ALL`] order, wrapping.
    pub fn step(&mut self, delta: isize) -> Page {
        let len = Page::ALL.len() as isize;
        let current = Page::ALL
            .iter()
            .position(|p| *p == self.active_page)
            .unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(len);
        self.active_page = Page::ALL[next as usize];
        self.active_page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_is_stable_and_wraps() {
        let mut state = DesktopState::default();
        assert_eq!(state.active_page, Page::Dashboard);
        state.navigate(Page::Tasks);
        assert_eq!(state.active_page, Page::Tasks);
        // Stepping backwards from the first page wraps to the last.
        let mut first = DesktopState::default();
        assert_eq!(first.step(-1), Page::Settings);
        assert_eq!(first.step(1), Page::Dashboard);
    }

    #[test]
    fn page_titles_cover_every_page() {
        assert_eq!(Page::ALL.len(), 10);
        for page in Page::ALL {
            assert!(!page.title().is_empty());
        }
    }

    #[test]
    fn view_state_map_preserves_non_ready_states() {
        assert_eq!(ViewState::<i32>::Loading.map(|v| v + 1), ViewState::Loading);
        assert_eq!(
            ViewState::<i32>::Error("boom".into()).map(|v| v + 1),
            ViewState::Error("boom".into())
        );
        assert_eq!(ViewState::Ready(1).map(|v| v + 1), ViewState::Ready(2));
    }

    #[test]
    fn empty_is_distinct_from_error() {
        // §9.3: a failure must not be rendered as an empty result.
        let error: ViewState<Vec<u8>> = ViewState::Error("io".into());
        assert!(error.is_error());
        assert!(!error.is_ready());
        assert_eq!(ViewState::<Vec<u8>>::Empty.data(), None);
    }
}
