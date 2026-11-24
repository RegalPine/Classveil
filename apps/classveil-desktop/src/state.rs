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

/// One open Java Source Viewer tab (M6-WF-01, TECH-013 §13.2). The tab is
/// identified by its artifact id; content lives behind the app's per-tab
/// view states, never here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceTab {
    /// Artifact the tab shows.
    pub artifact_id: String,
    /// User-visible tab label (artifact display name).
    pub label: String,
}

/// UI theme preference (M6-WF-01, TECH-013 §14.1). Persistence of the choice
/// is a registered M7 follow-up; within a session it applies immediately.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// egui dark visuals (default).
    #[default]
    Dark,
    /// egui light visuals.
    Light,
}

/// Client-side severity/code filtering for the Diagnostic Viewer (M6-WF-03,
/// TECH-013 §5.9). Pure so the filter semantics are unit-testable without a
/// display; the viewer applies it over the loaded page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticFilters {
    /// Show Fatal rows.
    pub fatal: bool,
    /// Show Error rows.
    pub error: bool,
    /// Show Warning rows.
    pub warning: bool,
    /// Show Info rows.
    pub info: bool,
    /// Show Trace rows.
    pub trace: bool,
    /// Stable-code substring; empty matches everything.
    pub code_query: String,
}

impl Default for DiagnosticFilters {
    fn default() -> Self {
        Self {
            fatal: true,
            error: true,
            warning: true,
            info: true,
            trace: true,
            code_query: String::new(),
        }
    }
}

impl DiagnosticFilters {
    /// Whether one row survives the filter. An unknown severity passes only
    /// when no bucket explicitly excludes it (never silently hidden).
    #[must_use]
    pub fn passes(&self, severity: &str, code: &str) -> bool {
        let sev_ok = match severity {
            "Fatal" => self.fatal,
            "Error" => self.error,
            "Warning" => self.warning,
            "Info" => self.info,
            "Trace" => self.trace,
            _ => true,
        };
        sev_ok
            && (self.code_query.is_empty()
                || code
                    .to_lowercase()
                    .contains(&self.code_query.to_lowercase()))
    }
}

/// A locate request from a diagnostic row to the source viewer (M6-WF-03).
/// The jump is consumed once its tab content is available — never earlier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingJump {
    /// Artifact the class's source lives in.
    pub artifact_id: String,
    /// Binary class id from the diagnostic context.
    pub class_id: String,
    /// Method id when the diagnostic is method-bound.
    pub method_id: Option<String>,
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
    /// Open Source Viewer tabs, in open order (TECH-013 §13.2).
    pub tabs: Vec<SourceTab>,
    /// The active tab's artifact id, when any tab is open.
    pub active_tab: Option<String>,
    /// Theme preference for this session (§14.1).
    pub theme: Theme,
    /// Diagnostic Viewer filters (M6-WF-03).
    pub diag_filters: DiagnosticFilters,
    /// A source jump requested from diagnostics, awaiting its tab (M6-WF-03).
    pub pending_jump: Option<PendingJump>,
}

impl Default for DesktopState {
    fn default() -> Self {
        Self {
            active_page: Page::Dashboard,
            selected_project: None,
            selected_task: None,
            busy: false,
            tabs: Vec::new(),
            active_tab: None,
            theme: Theme::default(),
            diag_filters: DiagnosticFilters::default(),
            pending_jump: None,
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

    /// Opens (or focuses) a source tab (§13.2). Returns `true` when the tab
    /// was newly created, so the caller knows to load its content.
    pub fn open_tab(&mut self, artifact_id: &str, label: &str) -> bool {
        if self.tabs.iter().any(|t| t.artifact_id == artifact_id) {
            self.active_tab = Some(artifact_id.to_string());
            return false;
        }
        self.tabs.push(SourceTab {
            artifact_id: artifact_id.to_string(),
            label: label.to_string(),
        });
        self.active_tab = Some(artifact_id.to_string());
        true
    }

    /// Closes a tab and focuses a neighbour. Returns the new active id (or
    /// `None` when no tabs remain); the caller drops the closed tab's content.
    pub fn close_tab(&mut self, artifact_id: &str) -> Option<String> {
        let Some(index) = self.tabs.iter().position(|t| t.artifact_id == artifact_id) else {
            return self.active_tab.clone();
        };
        self.tabs.remove(index);
        if self.active_tab.as_deref() == Some(artifact_id) {
            let fallback = self
                .tabs
                .get(index)
                .or_else(|| index.checked_sub(1).and_then(|i| self.tabs.get(i)))
                .map(|t| t.artifact_id.clone());
            self.active_tab = fallback;
        }
        self.active_tab.clone()
    }

    /// Focuses an existing tab; unknown ids are ignored honestly.
    pub fn select_tab(&mut self, artifact_id: &str) {
        if self.tabs.iter().any(|t| t.artifact_id == artifact_id) {
            self.active_tab = Some(artifact_id.to_string());
        }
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

    #[test]
    fn opening_an_existing_tab_focuses_it_without_duplicating() {
        let mut state = DesktopState::default();
        assert!(state.open_tab("a-1", "Foo.java"));
        assert!(!state.open_tab("a-1", "Foo.java"));
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab.as_deref(), Some("a-1"));
    }

    #[test]
    fn closing_a_tab_focuses_a_neighbour_and_the_last_close_empties() {
        let mut state = DesktopState::default();
        state.open_tab("a-1", "Foo.java");
        state.open_tab("a-2", "Bar.java");
        // Active is a-2; closing it falls back to a-1.
        assert_eq!(state.close_tab("a-2").as_deref(), Some("a-1"));
        assert_eq!(state.close_tab("a-1").as_deref(), None);
        assert!(state.tabs.is_empty());
        // Closing a non-active tab keeps the active focus.
        state.open_tab("a-1", "Foo.java");
        state.open_tab("a-2", "Bar.java");
        state.select_tab("a-1");
        assert_eq!(state.close_tab("a-2").as_deref(), Some("a-1"));
    }

    #[test]
    fn select_tab_ignores_unknown_ids() {
        let mut state = DesktopState::default();
        state.open_tab("a-1", "Foo.java");
        state.select_tab("missing");
        assert_eq!(state.active_tab.as_deref(), Some("a-1"));
    }

    #[test]
    fn severity_filters_are_permissive_by_default_and_exact_after_edit() {
        let f = DiagnosticFilters::default();
        assert!(f.passes("Error", "CV-APP-X-1"));
        assert!(f.passes("Weird", "anything"));
        let warning_only = DiagnosticFilters {
            fatal: false,
            error: false,
            warning: true,
            info: false,
            trace: false,
            code_query: String::new(),
        };
        assert!(warning_only.passes("Warning", "CV-APP-M4-2"));
        assert!(!warning_only.passes("Error", "CV-APP-M4-2"));
        // Code substring filter is case-insensitive.
        let by_code = DiagnosticFilters {
            code_query: "m4-".into(),
            ..Default::default()
        };
        assert!(by_code.passes("Error", "CV-APP-M4-002"));
        assert!(!by_code.passes("Error", "CV-INF-DB-001"));
    }
}
