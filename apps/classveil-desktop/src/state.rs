//! UI state: navigation and per-page view state (JRX-M5-WF-110 §4.2–§4.3, §6).
//!
//! This module is pure — no egui, no services — so navigation, filters and the
//! state machine are unit-testable and never substitute for Domain state
//! (§15.2: "UI 状态不取代 Domain State"). Feature data lives behind
//! [`ViewState`]; this file only models *presentation* status.

use std::fmt::Debug;
use std::path::Path;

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

    /// The sidebar entries, in prototype order. `Settings` is deliberately
    /// absent: the prototype pins it to the sidebar footer, below the divider,
    /// so it never competes with a workspace page for the same row.
    pub const NAV: [Page; 8] = [
        Page::Dashboard,
        Page::Projects,
        Page::Inputs,
        Page::Decompile,
        Page::Tasks,
        Page::Results,
        Page::Artifacts,
        Page::Diagnostics,
    ];

    /// The row label the sidebar shows. English domain terms are canonical per
    /// the design system's voice block (`Dashboard`, `Inputs`, `Artifacts`, …).
    pub fn nav_label(self) -> &'static str {
        match self {
            Page::Dashboard => "Dashboard",
            Page::Projects => "Projects",
            Page::Inputs => "Inputs",
            Page::Decompile => "Decompile",
            Page::Tasks => "Tasks",
            Page::Results | Page::SourceViewer => "Results",
            Page::Artifacts => "Artifacts",
            Page::Diagnostics => "Diagnostics",
            Page::Settings => "Settings",
        }
    }

    /// The sidebar row a page lights up. The prototype has one `Results`
    /// entry that owns both the result explorer and the source viewer, so the
    /// viewer never appears as a second navigation target: it is reached by
    /// opening a source tab.
    pub fn nav_owner(self) -> Page {
        match self {
            Page::SourceViewer => Page::Results,
            other => other,
        }
    }

    /// The bilingual page heading the prototype renders above the content
    /// (`工作台概览 Dashboard`): a Chinese phrase plus the canonical English
    /// term. `title()` stays the plain-English form used in status notices.
    pub fn heading(self) -> &'static str {
        match self {
            Page::Dashboard => "工作台概览 Dashboard",
            Page::Projects => "项目管理 Projects",
            Page::Inputs => "输入与清单管理 Inputs",
            Page::Decompile => "反编译工作流 Decompile Workflow",
            Page::Tasks => "任务中心 Task Center",
            Page::Results => "结果浏览器 Result Explorer",
            Page::SourceViewer => "源码浏览 Java Source Viewer",
            Page::Artifacts => "产物浏览器 Artifact Browser",
            Page::Diagnostics => "诊断分析 Diagnostic Viewer",
            Page::Settings => "应用配置 Settings",
        }
    }
}

/// Sidebar highlighting helpers.
impl Page {
    /// True when this entry owns `active` (§4.2).
    #[must_use]
    pub fn is_active_for(self, active: Page) -> bool {
        self == Page::nav_owner(active)
    }
}

/// The Task Center's status tabs (`全部 / Running / Completed / Partial / Failed`).
///
/// The prototype groups `Partial` with `Failed` in one tab; the filter keeps
/// them distinguishable in the rows themselves, which is what the "never hide
/// a partial state" rule requires (§9.3, M4 quality gates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskFilter {
    #[default]
    All,
    Running,
    Completed,
    PartialOrFailed,
}

impl TaskFilter {
    /// Tabs in bar order.
    pub const ALL: [TaskFilter; 4] = [
        TaskFilter::All,
        TaskFilter::Running,
        TaskFilter::Completed,
        TaskFilter::PartialOrFailed,
    ];

    /// The tab label, verbatim from the prototype.
    pub fn label(self) -> &'static str {
        match self {
            TaskFilter::All => "全部",
            TaskFilter::Running => "Running",
            TaskFilter::Completed => "Completed",
            TaskFilter::PartialOrFailed => "Partial / Failed",
        }
    }

    /// Whether a task status belongs under this tab. An unrecognised status is
    /// only ever shown by `All` — a filter never claims a state it cannot read
    /// (§9.3).
    #[must_use]
    pub fn matches(self, status: &str) -> bool {
        match crate::style::normalize_status(status).as_str() {
            "running" | "queued" | "dispatching" | "created" | "cancelling" => {
                matches!(self, TaskFilter::All | TaskFilter::Running)
            }
            "completed" | "completedwithwarnings" | "completewithwarnings" => {
                matches!(self, TaskFilter::All | TaskFilter::Completed)
            }
            "partial" => matches!(self, TaskFilter::All | TaskFilter::PartialOrFailed),
            "failed" | "cancelled" | "resourcelimited" | "interrupted" => {
                matches!(self, TaskFilter::All | TaskFilter::PartialOrFailed)
            }
            _ => self == TaskFilter::All,
        }
    }
}

/// The Source Viewer's bottom panel tabs (`问题 / 输出 / Source Map / 恢复详情`).
/// A tab is a *view over already-loaded data*, never a new query.
///
/// The two names VS Code owns outright come first: `问题` is its
/// `problems panel` and `输出` its `output` channel — the latter is where every
/// runtime fact the workbench can state but has no status-rail segment for is
/// written (data root, DPI, font chain, engine lifecycle), which is exactly the
/// job VS Code's Output channel does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Diagnostics,
    Output,
    SourceMap,
    Recovery,
}

impl BottomTab {
    /// Tabs in bar order.
    pub const ALL: [BottomTab; 4] = [
        BottomTab::Diagnostics,
        BottomTab::Output,
        BottomTab::SourceMap,
        BottomTab::Recovery,
    ];

    /// The tab label, verbatim from the VS Code panel tab bar.
    pub fn label(self) -> &'static str {
        match self {
            BottomTab::Diagnostics => "问题",
            BottomTab::Output => "输出",
            BottomTab::SourceMap => "Source Map",
            BottomTab::Recovery => "恢复详情",
        }
    }
}

/// Selects a table row, clearing the selection when the same row is pressed
/// again. Returns `true` when the row ended up selected.
#[must_use]
pub fn select_row<T: PartialEq>(slot: &mut Option<T>, value: T) -> bool {
    if slot.as_ref() == Some(&value) {
        *slot = None;
        false
    } else {
        *slot = Some(value);
        true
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

/// UI theme preference (M6-WF-01, TECH-013 §14.1). Carrying the choice across
/// sessions is a registered follow-up and nothing is written to disk for it now
/// (JRX-TECH-010 ADR-012); within a session it applies immediately.
///
/// Dark is the default, because the product targets Visual Studio Code and its
/// workbench opens in Default Dark+ on a machine with no theme preference set.
/// Light+ is kept as the alternate variant; no UI switch is offered for it yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// The VS Code Default Light+ variant.
    Light,
    /// The VS Code Default Dark+ variant (default).
    #[default]
    Dark,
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

/// Which path field a dialog or drag & drop result should land in.
///
/// Four pages take a filesystem path the user otherwise types by hand (§5.2,
/// §5.3, §5.4, §5.8). *Which* field receives a chosen path is a decision, not
/// rendering, so it is modelled as pure data the egui shell can only project
/// (§15.2). The file and folder variants stay separate because a class/jar
/// input may legitimately be either shape and the desktop never infers the
/// user's intent (§5.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickTarget {
    /// Inputs page source field, chosen through a file picker.
    InputFile,
    /// Inputs page source field, chosen through a folder picker.
    InputDirectory,
    /// Decompile page source field, chosen through a file picker.
    DecompileFile,
    /// Decompile page source field, chosen through a folder picker.
    DecompileDirectory,
    /// Projects page workspace field.
    ProjectDirectory,
    /// Artifacts page export-directory field.
    ExportDirectory,
}

/// One of the free-text path fields a pick result can be written into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathSlot {
    /// The Inputs page source path.
    Input,
    /// The Decompile page source path.
    Decompile,
    /// The Projects page workspace path.
    Project,
    /// The Artifacts page export directory.
    Export,
}

impl PickTarget {
    /// The field that receives this target's path.
    #[must_use]
    pub fn slot(self) -> PathSlot {
        match self {
            Self::InputFile | Self::InputDirectory => PathSlot::Input,
            Self::DecompileFile | Self::DecompileDirectory => PathSlot::Decompile,
            Self::ProjectDirectory => PathSlot::Project,
            Self::ExportDirectory => PathSlot::Export,
        }
    }

    /// Whether the picker asks for an existing directory rather than a file.
    #[must_use]
    pub fn is_directory(self) -> bool {
        matches!(
            self,
            Self::InputDirectory
                | Self::DecompileDirectory
                | Self::ProjectDirectory
                | Self::ExportDirectory
        )
    }

    /// Stable label reused as the dialog title suffix and in the status notice
    /// (§12.2: labels are fixed text, never generated per frame).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::InputFile => "input class / archive",
            Self::InputDirectory => "input directory",
            Self::DecompileFile => "decompile source",
            Self::DecompileDirectory => "decompile directory",
            Self::ProjectDirectory => "project workspace",
            Self::ExportDirectory => "export directory",
        }
    }

    /// Routes a dragged-and-dropped path onto the active page. Pages whose only
    /// field is a directory ignore a dropped file rather than storing a path
    /// that could only fail validation, and a page without any path field
    /// accepts nothing — nothing is guessed (§9.3).
    #[must_use]
    pub fn for_drop(page: Page, is_directory: bool) -> Option<Self> {
        match page {
            Page::Inputs => Some(if is_directory {
                Self::InputDirectory
            } else {
                Self::InputFile
            }),
            Page::Decompile => Some(if is_directory {
                Self::DecompileDirectory
            } else {
                Self::DecompileFile
            }),
            Page::Projects => is_directory.then_some(Self::ProjectDirectory),
            Page::Artifacts => is_directory.then_some(Self::ExportDirectory),
            _ => None,
        }
    }

    /// The page's primary path field, used by the clipboard shortcuts (§10.6).
    /// A page without a path field has nothing to copy or paste — the action is
    /// reported as unavailable rather than writing somewhere guessed (§9.3).
    #[must_use]
    pub fn for_page(page: Page) -> Option<Self> {
        match page {
            Page::Inputs => Some(Self::InputFile),
            Page::Decompile => Some(Self::DecompileFile),
            Page::Projects => Some(Self::ProjectDirectory),
            Page::Artifacts => Some(Self::ExportDirectory),
            _ => None,
        }
    }
}

/// The four path fields the pages expose, grouped so a picker or drop is routed
/// by a pure function instead of ad-hoc writes scattered through the egui shell
/// (§5.2, §5.3, §5.4, §5.8). They stay plain text: the pages still accept a
/// hand-typed path, which is the only input available headless.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathFields {
    /// Inputs page source path.
    pub input: String,
    /// Decompile page source path.
    pub decompile: String,
    /// Projects page workspace path.
    pub project: String,
    /// Artifacts page export directory.
    pub export_dir: String,
}

impl PathFields {
    /// Current text of one field.
    #[must_use]
    pub fn get(&self, slot: PathSlot) -> &str {
        match slot {
            PathSlot::Input => &self.input,
            PathSlot::Decompile => &self.decompile,
            PathSlot::Project => &self.project,
            PathSlot::Export => &self.export_dir,
        }
    }

    /// Stores a resolved path and returns the text written, so the caller can
    /// report it verbatim instead of re-formatting what will be submitted.
    pub fn set(&mut self, slot: PathSlot, path: &Path) -> String {
        let text = path.display().to_string();
        let field = match slot {
            PathSlot::Input => &mut self.input,
            PathSlot::Decompile => &mut self.decompile,
            PathSlot::Project => &mut self.project,
            PathSlot::Export => &mut self.export_dir,
        };
        *field = text.clone();
        text
    }

    /// Replaces a field's text from the clipboard paste and returns what was
    /// written. Pasted text is trimmed because a clipboard carry of a path list
    /// or a copied line often has surrounding whitespace, and a field holding it
    /// would only fail validation later; nothing else is rewritten (§5.3).
    pub fn paste(&mut self, slot: PathSlot, text: &str) -> String {
        let text = text.trim().to_string();
        let field = match slot {
            PathSlot::Input => &mut self.input,
            PathSlot::Decompile => &mut self.decompile,
            PathSlot::Project => &mut self.project,
            PathSlot::Export => &mut self.export_dir,
        };
        *field = text.clone();
        text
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
    /// Projects page search text, matched against the project name and id.
    pub project_query: String,
    /// Whether the Projects page shows its create form. The prototype opens a
    /// dialog from the header action; the Desktop reveals the same fields in
    /// place, so the toggle is page presentation state and nothing else (§5.2).
    pub project_form_open: bool,
    /// Task Center status tab (§5.6).
    pub task_filter: TaskFilter,
    /// Expanded bottom panel tab of the Source Viewer; `None` means collapsed.
    pub bottom_tab: Option<BottomTab>,
    /// Whether the explorer sidebar column is shown (VS Code `workbench.action
    /// .toggleSidebar`, driven by the activity rail's explorer icon).
    pub sidebar_open: bool,
    /// Whether the editor's find overlay is raised (VS Code `actions.find`).
    /// ⌘F opens and focuses it, the overlay's own cross closes it; the query text
    /// is kept either way, so hiding the layer never loses a search.
    pub find_open: bool,
    /// Explorer nodes the tree currently holds closed, keyed by the row's own
    /// identity: `pkg:com.demo` for a package, `type:<artifact id>:<line>` for a
    /// declared type. Empty means every node is open, which is what a reader sees
    /// the first time a jar loads.
    ///
    /// Each kind carries its own key rather than nesting by prefix, so closing a
    /// package cannot rewrite what a type was holding, and reopening the package
    /// leaves the inner folds where the reader left them.
    ///
    /// Deliberately not written to the data root, and deliberately not pruned when
    /// a task changes: a key no row reports can never be looked up, so a stale
    /// entry costs one comparison and cannot hide a file.
    pub explorer_collapsed: Vec<String>,
    /// Source files the reader has opened in the tree, by artifact id. Opposite
    /// polarity from every other fold, and deliberately starting empty: a file's
    /// types only exist in its source text, so revealing one costs a read and the
    /// tree must not ask for every file the moment a page is entered.
    pub explorer_units: Vec<String>,
    /// Selected Inputs row (manifest table).
    pub selected_input: Option<String>,
    /// Selected Artifacts row.
    pub selected_artifact: Option<String>,
    /// Selected Diagnostics row, whose evidence the detail pane shows.
    pub selected_diagnostic: Option<String>,
    /// Selected class in the Result Explorer list.
    pub selected_class: Option<String>,
    /// Whether a floating layer owns the keyboard right now (the native open
    /// dialog, an error detail sheet). gpui has no queryable popup registry, so
    /// the shell swaps its [`crate::commands::OVERLAY_CONTEXT`] in on this flag
    /// and a workbench shortcut such as ⌘W stops acting behind the layer (§10.6).
    /// Kept as explicit state, never inferred from a widget tree.
    ///
    /// A dropped menu bar counts as one of these layers: while a menu is open the
    /// keystrokes belong to the menu, and VS Code closes the tab under it if the
    /// workbench context keeps answering.
    pub overlay_open: bool,
    /// Which top-level menu is dropped open, if any (VS Code's menu bar).
    /// Exactly one menu can be open, and pressing its title again closes it.
    pub menu_open: Option<crate::menu::Menu>,
    /// Whether the bottom panel is maximised (VS Code's `面板最大化` toggle, the
    /// first icon of the panel toolbar). The panel keeps its tabs either way; only
    /// how much of the editor column it takes changes.
    pub panel_maximized: bool,
    /// Whether the explorer's file section is expanded. VS Code's sidebar is a
    /// stack of collapsible sections, and the section header — not a tree row —
    /// owns this fold.
    pub explorer_section_open: bool,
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
            project_query: String::new(),
            project_form_open: false,
            task_filter: TaskFilter::default(),
            bottom_tab: None,
            sidebar_open: true,
            find_open: false,
            explorer_collapsed: Vec::new(),
            explorer_units: Vec::new(),
            selected_input: None,
            selected_artifact: None,
            selected_diagnostic: None,
            selected_class: None,
            overlay_open: false,
            menu_open: None,
            panel_maximized: false,
            explorer_section_open: true,
        }
    }
}

impl DesktopState {
    /// Whether a project row survives the search box. An empty query shows
    /// everything; matching is case-insensitive over the name and the id, so a
    /// user can paste `PRJ-0192` or type `spring` (§5.5).
    #[must_use]
    pub fn matches_project(&self, name: &str, id: &str) -> bool {
        let query = self.project_query.trim().to_lowercase();
        query.is_empty()
            || name.to_lowercase().contains(&query)
            || id.to_lowercase().contains(&query)
    }

    /// Opens the bottom panel on `tab`, or collapses it when that tab is
    /// already showing (the prototype's tab bar toggles against its own panel).
    /// Returns the panel state after the press.
    ///
    /// A press that closes the panel also drops `panel_maximized`, which is the
    /// only thing keeping the editor stage hidden while the panel is up: leave it
    /// set and reopening the panel on another tab shows an empty editor column.
    pub fn toggle_bottom(&mut self, tab: BottomTab) -> Option<BottomTab> {
        let opened = self.bottom_tab != Some(tab);
        self.bottom_tab = opened.then_some(tab);
        if self.bottom_tab.is_none() {
            self.panel_maximized = false;
        }
        self.bottom_tab
    }

    /// Puts the bottom panel away, whatever tab it was showing — the `cross` at the
    /// panel's right end, which is the only control that closes it without having to
    /// know which tab is open. Clears the maximise flag for the same reason
    /// [`Self::toggle_bottom`] does.
    pub fn close_bottom(&mut self) {
        self.bottom_tab = None;
        self.panel_maximized = false;
    }

    /// Shows or hides the explorer column, returning the state after the press.
    /// Pure, so the rail's toggle is unit-testable without a window.
    pub fn toggle_sidebar(&mut self) -> bool {
        self.sidebar_open = !self.sidebar_open;
        self.sidebar_open
    }

    /// Raises or puts away the find overlay, returning the state after the press.
    pub fn toggle_find(&mut self) -> bool {
        self.find_open = !self.find_open;
        self.find_open
    }

    /// Drops `menu`, or closes it when it is already the open one. Returns what is
    /// open afterwards, so one press on a title can never leave two layers down.
    pub fn toggle_menu(&mut self, menu: crate::menu::Menu) -> Option<crate::menu::Menu> {
        let opened = self.menu_open != Some(menu);
        self.menu_open = opened.then_some(menu);
        self.menu_open
    }

    /// Puts every dropped menu away. A menu item, an outside press or a second
    /// press on the title all end in this call, so the layer cannot outlive the
    /// press that raised it.
    pub fn close_menu(&mut self) {
        self.menu_open = None;
    }

    /// Maximises or restores the bottom panel, returning the state after the press.
    pub fn toggle_panel_maximize(&mut self) -> bool {
        self.panel_maximized = !self.panel_maximized;
        self.panel_maximized
    }

    /// Collapses or expands the explorer's file section, returning the state after
    /// the press.
    pub fn toggle_explorer_section(&mut self) -> bool {
        self.explorer_section_open = !self.explorer_section_open;
        self.explorer_section_open
    }

    /// Collapses every node of the explorer tree at once, the way VS Code's
    /// `Collapse All` codicon does. `keys` is the whole node set the shell's data
    /// currently implies — packages and types, which live in the collapsed list —
    /// and the file nodes are emptied from their own open list, since a file shows
    /// its types only while it is held in [`Self::explorer_units`].
    ///
    /// The list is *replaced* rather than extended, so folds of files that are no
    /// longer in the index cannot accumulate. Nothing is read here, which is what
    /// makes the button legal under §7.1: it only moves geometry.
    pub fn collapse_all(&mut self, keys: &[String]) {
        self.explorer_collapsed = keys.to_vec();
        self.explorer_units.clear();
    }

    /// Whether the explorer shows what lives under `key`.
    #[must_use]
    pub fn node_open(&self, key: &str) -> bool {
        !self.explorer_collapsed.iter().any(|held| held == key)
    }

    /// Opens or closes one tree node, returning whether it is open after the
    /// press. Pure, so a twisty is unit-testable without a window.
    pub fn toggle_node(&mut self, key: &str) -> bool {
        match self.explorer_collapsed.iter().position(|held| held == key) {
            Some(at) => {
                self.explorer_collapsed.remove(at);
                true
            }
            None => {
                self.explorer_collapsed.push(key.to_owned());
                false
            }
        }
    }

    /// Whether the tree is showing one source file's types.
    #[must_use]
    pub fn unit_open(&self, artifact_id: &str) -> bool {
        self.explorer_units.iter().any(|held| held == artifact_id)
    }

    /// Opens or closes one source file, returning whether it is open after the
    /// press.
    pub fn toggle_unit(&mut self, artifact_id: &str) -> bool {
        match self
            .explorer_units
            .iter()
            .position(|held| held == artifact_id)
        {
            Some(at) => {
                self.explorer_units.remove(at);
                false
            }
            None => {
                self.explorer_units.push(artifact_id.to_owned());
                true
            }
        }
    }

    /// Reveals one source file's node without closing it again, for the case where
    /// something else already paid for its source.
    pub fn open_unit(&mut self, artifact_id: &str) {
        if !self.unit_open(artifact_id) {
            self.explorer_units.push(artifact_id.to_owned());
        }
    }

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

    /// Closes every tab except `artifact_id`, and focuses it. Returns the ids
    /// that were closed, so the caller can drop their loaded content (§13.2).
    ///
    /// An id that is not open closes nothing. A menu row can only ever be built
    /// for a tab that exists, so arriving here with one means a stale press, and
    /// wiping the strip on a stale press would be worse than ignoring it.
    pub fn close_other_tabs(&mut self, artifact_id: &str) -> Vec<String> {
        if !self.tabs.iter().any(|tab| tab.artifact_id == artifact_id) {
            return Vec::new();
        }
        let mut closed = Vec::new();
        let mut kept = Vec::with_capacity(1);
        for tab in std::mem::take(&mut self.tabs) {
            if tab.artifact_id == artifact_id {
                kept.push(tab);
            } else {
                closed.push(tab.artifact_id);
            }
        }
        self.tabs = kept;
        self.active_tab = Some(artifact_id.to_string());
        closed
    }

    /// Closes the tabs after `artifact_id` and returns their ids. Focus only
    /// moves when it was one of the closed tabs, in which case it lands on the
    /// anchor the press named — the tab the menu was opened on.
    pub fn close_tabs_to_right(&mut self, artifact_id: &str) -> Vec<String> {
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.artifact_id == artifact_id)
        else {
            return Vec::new();
        };
        let closed: Vec<String> = self
            .tabs
            .drain(index + 1..)
            .map(|tab| tab.artifact_id)
            .collect();
        if closed
            .iter()
            .any(|id| Some(id.as_str()) == self.active_tab.as_deref())
        {
            self.active_tab = Some(artifact_id.to_string());
        }
        closed
    }

    /// Closes every tab and returns their ids.
    pub fn close_all_tabs(&mut self) -> Vec<String> {
        let closed: Vec<String> = std::mem::take(&mut self.tabs)
            .into_iter()
            .map(|tab| tab.artifact_id)
            .collect();
        self.active_tab = None;
        closed
    }

    /// Focuses an existing tab; unknown ids are ignored honestly.
    pub fn select_tab(&mut self, artifact_id: &str) {
        if self.tabs.iter().any(|t| t.artifact_id == artifact_id) {
            self.active_tab = Some(artifact_id.to_string());
        }
    }

    /// Moves tab focus by `delta`, wrapping within the open tabs (keyboard tab
    /// cycling, §10.6). Returns the newly focused id, or `None` when no tab is
    /// open — an untabbed page never changes.
    pub fn cycle_tab(&mut self, delta: isize) -> Option<String> {
        if self.tabs.is_empty() {
            self.active_tab = None;
            return None;
        }
        let len = self.tabs.len() as isize;
        // When nothing is focused yet (or the id is stale), the starting point
        // is the position *before* the target, one `delta` away: forward lands
        // on the first tab, backward on the last, so the first press is never
        // a no-op.
        let unseated = if delta < 0 { len - 1 - delta } else { -delta };
        let current = self
            .tabs
            .iter()
            .position(|t| Some(t.artifact_id.as_str()) == self.active_tab.as_deref())
            .map_or(unseated, |index| index as isize);
        let next = (current + delta).rem_euclid(len) as usize;
        self.active_tab = Some(self.tabs[next].artifact_id.clone());
        self.active_tab.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The state only ever names the type through a full path, so a test that writes
    // `Menu::File` imports it itself rather than widening the module's surface.
    use crate::menu::Menu;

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

    /// Three tabs in open order, the shape every batch close is judged against.
    fn three_tabs() -> DesktopState {
        let mut state = DesktopState::default();
        for id in ["a-1", "a-2", "a-3"] {
            state.open_tab(id, id);
        }
        state
    }

    #[test]
    fn closing_the_others_keeps_one_tab_and_reports_what_left() {
        let mut state = three_tabs();
        state.select_tab("a-3");
        assert_eq!(
            state.close_other_tabs("a-2"),
            vec!["a-1".to_string(), "a-3".to_string()]
        );
        assert_eq!(
            state
                .tabs
                .iter()
                .map(|tab| tab.artifact_id.as_str())
                .collect::<Vec<_>>(),
            vec!["a-2"],
            "the strip keeps open order, not press order"
        );
        assert_eq!(state.active_tab.as_deref(), Some("a-2"));
        // A stale id from a menu that has since been closed touches nothing.
        assert!(state.close_other_tabs("gone").is_empty());
        assert_eq!(state.tabs.len(), 1);
    }

    #[test]
    fn closing_to_the_right_only_drops_the_tail() {
        let mut state = three_tabs();
        state.select_tab("a-1");
        assert_eq!(state.close_tabs_to_right("a-2"), vec!["a-3".to_string()]);
        assert_eq!(
            state.active_tab.as_deref(),
            Some("a-1"),
            "an untouched focus stays"
        );
        // When the focus is inside the tail it moves to the anchor.
        state.open_tab("a-3", "a-3");
        state.open_tab("a-4", "a-4");
        state.select_tab("a-3");
        assert_eq!(
            state.close_tabs_to_right("a-2"),
            vec!["a-3".to_string(), "a-4".to_string()]
        );
        assert_eq!(state.active_tab.as_deref(), Some("a-2"));
        // The last tab has nothing to its right; an unknown id has nothing either.
        assert!(state.close_tabs_to_right("a-2").is_empty());
        assert!(state.close_tabs_to_right("gone").is_empty());
        assert_eq!(state.tabs.len(), 2);
    }

    #[test]
    fn closing_all_empties_the_strip_and_the_focus() {
        let mut state = three_tabs();
        assert_eq!(
            state.close_all_tabs(),
            vec!["a-1".to_string(), "a-2".to_string(), "a-3".to_string()]
        );
        assert!(state.tabs.is_empty());
        assert_eq!(state.active_tab, None);
        assert!(
            state.close_all_tabs().is_empty(),
            "an empty strip closes nothing"
        );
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

    #[test]
    fn pick_targets_route_to_their_own_field() {
        // File and folder variants of one page share a slot but differ in the
        // dialog shape they ask for (§5.3).
        assert_eq!(PickTarget::InputFile.slot(), PathSlot::Input);
        assert_eq!(PickTarget::InputDirectory.slot(), PathSlot::Input);
        assert_eq!(PickTarget::DecompileFile.slot(), PathSlot::Decompile);
        assert_eq!(PickTarget::DecompileDirectory.slot(), PathSlot::Decompile);
        assert_eq!(PickTarget::ProjectDirectory.slot(), PathSlot::Project);
        assert_eq!(PickTarget::ExportDirectory.slot(), PathSlot::Export);
        assert!(!PickTarget::InputFile.is_directory());
        assert!(!PickTarget::DecompileFile.is_directory());
        assert!(PickTarget::InputDirectory.is_directory());
        assert!(PickTarget::ExportDirectory.is_directory());
        for target in [
            PickTarget::InputFile,
            PickTarget::InputDirectory,
            PickTarget::DecompileFile,
            PickTarget::DecompileDirectory,
            PickTarget::ProjectDirectory,
            PickTarget::ExportDirectory,
        ] {
            assert!(!target.label().is_empty());
        }
    }

    #[test]
    fn path_fields_store_and_read_back_per_slot() {
        let mut paths = PathFields::default();
        assert!(paths.get(PathSlot::Input).is_empty());
        let written = paths.set(PathSlot::Input, Path::new("/tmp/Constants.class"));
        assert_eq!(written, "/tmp/Constants.class");
        assert_eq!(paths.get(PathSlot::Input), "/tmp/Constants.class");
        // A pick never leaks into another page's field.
        assert!(paths.get(PathSlot::Decompile).is_empty());
        paths.set(PathSlot::Export, Path::new("/tmp/out"));
        assert_eq!(paths.get(PathSlot::Export), "/tmp/out");
        assert_eq!(paths.get(PathSlot::Input), "/tmp/Constants.class");
    }

    #[test]
    fn drop_routing_matches_the_active_page() {
        // File-or-directory pages take both shapes; a directory-only page
        // refuses a dropped file; a page with no path field refuses anything.
        assert_eq!(
            PickTarget::for_drop(Page::Inputs, true),
            Some(PickTarget::InputDirectory)
        );
        assert_eq!(
            PickTarget::for_drop(Page::Inputs, false),
            Some(PickTarget::InputFile)
        );
        assert_eq!(
            PickTarget::for_drop(Page::Decompile, false),
            Some(PickTarget::DecompileFile)
        );
        assert_eq!(
            PickTarget::for_drop(Page::Projects, true),
            Some(PickTarget::ProjectDirectory)
        );
        assert_eq!(PickTarget::for_drop(Page::Projects, false), None);
        assert_eq!(
            PickTarget::for_drop(Page::Artifacts, true),
            Some(PickTarget::ExportDirectory)
        );
        assert_eq!(PickTarget::for_drop(Page::Artifacts, false), None);
        for page in [
            Page::Dashboard,
            Page::Tasks,
            Page::Settings,
            Page::SourceViewer,
        ] {
            assert_eq!(PickTarget::for_drop(page, true), None);
            assert_eq!(PickTarget::for_drop(page, false), None);
        }
    }

    #[test]
    fn page_targets_exist_only_where_a_path_field_is_shown() {
        for page in [
            Page::Inputs,
            Page::Decompile,
            Page::Projects,
            Page::Artifacts,
        ] {
            let target = PickTarget::for_page(page).expect("this page carries a path field");
            assert!(!target.label().is_empty());
        }
        for page in [
            Page::Dashboard,
            Page::Tasks,
            Page::Results,
            Page::SourceViewer,
            Page::Diagnostics,
            Page::Settings,
        ] {
            assert_eq!(
                PickTarget::for_page(page),
                None,
                "{} copies or pastes nothing",
                page.title()
            );
        }
    }

    #[test]
    fn paste_trims_and_touches_one_field_only() {
        let mut fields = PathFields::default();
        // A clipboard carry of a path line keeps its internal spaces and its
        // trailing separator; only the surrounding whitespace is dropped.
        assert_eq!(fields.paste(PathSlot::Input, "  /tmp/A B/\n"), "/tmp/A B/");
        assert_eq!(fields.get(PathSlot::Input), "/tmp/A B/");
        assert_eq!(
            fields.get(PathSlot::Decompile),
            "",
            "no bleed across fields"
        );
        assert_eq!(fields.paste(PathSlot::Export, "\t\r\n"), "");
    }

    #[test]
    fn tab_cycling_wraps_and_leaves_an_empty_bar_alone() {
        let mut state = DesktopState::default();
        assert_eq!(state.cycle_tab(1), None, "no tabs, no move");
        for id in ["a", "b", "c"] {
            state.open_tab(id, id);
        }
        state.select_tab("a");
        assert_eq!(state.cycle_tab(1).as_deref(), Some("b"));
        state.select_tab("a");
        assert_eq!(
            state.cycle_tab(-1).as_deref(),
            Some("c"),
            "behind the first tab wraps to the last"
        );
        assert_eq!(
            state.cycle_tab(1).as_deref(),
            Some("a"),
            "and past the last"
        );
        // A stale focus id is replaced by a real tab instead of staying broken.
        state.active_tab = Some("gone".into());
        assert_eq!(state.cycle_tab(1).as_deref(), Some("a"));
        state.active_tab = Some("gone".into());
        assert_eq!(state.cycle_tab(-1).as_deref(), Some("c"));
    }

    #[test]
    fn the_workbench_starts_dark_as_vs_code_does() {
        assert_eq!(Theme::default(), Theme::Dark);
        assert_eq!(DesktopState::default().theme, Theme::Dark);
        // The explorer column is open from the first frame — VS Code ships with
        // the sidebar showing — and the bottom panel only exists once a tab is
        // pressed.
        let state = DesktopState::default();
        assert!(state.sidebar_open);
        assert_eq!(state.bottom_tab, None);
        // Every tree node starts open: a collapsed explorer on first load would
        // hide the very files it exists to show.
        assert!(state.explorer_collapsed.is_empty());
    }

    #[test]
    fn a_tree_node_holds_its_own_place_in_the_collapsed_set() {
        let mut state = DesktopState::default();
        assert!(state.node_open("pkg:com"), "open until one press says so");
        assert!(!state.toggle_node("pkg:com"), "the press closed it");
        assert!(!state.node_open("pkg:com"));
        // A type inside that package folds on its own terms, so closing the
        // package cannot rewrite it and reopening the package cannot reset it.
        assert!(!state.toggle_node("type:alpha:12"));
        assert!(
            state.toggle_node("pkg:com"),
            "the second press opened it again"
        );
        assert_eq!(state.explorer_collapsed, vec!["type:alpha:12".to_owned()]);
        // Pressing an already-open node twice cannot duplicate or drop it.
        assert!(!state.toggle_node("pkg:com"));
        assert!(state.toggle_node("pkg:com"));
        assert_eq!(state.explorer_collapsed, vec!["type:alpha:12".to_owned()]);
    }

    #[test]
    fn a_source_file_starts_closed_and_stays_where_the_reader_left_it() {
        let mut state = DesktopState::default();
        // Unlike a package, revealing a file's types costs a source read, so no
        // file is opened on the reader's behalf until they ask.
        assert!(!state.unit_open("alpha"));
        assert!(state.toggle_unit("alpha"), "the press opened it");
        // Revealing it again for the focused tab cannot stack a second entry, or
        // the first press after that would appear to do nothing.
        state.open_unit("alpha");
        state.open_unit("alpha");
        assert_eq!(state.explorer_units, vec!["alpha".to_owned()]);
        assert!(!state.toggle_unit("alpha"), "the next press closed it");
        state.open_unit("beta");
        assert!(state.unit_open("beta"));
        assert!(
            !state.unit_open("alpha"),
            "one file's fold is not another's"
        );
    }

    #[test]
    fn the_sidebar_toggle_reports_the_state_it_left() {
        let mut state = DesktopState::default();
        assert!(!state.toggle_sidebar());
        assert!(state.toggle_sidebar());
        assert!(!state.toggle_sidebar());
        assert!(!state.sidebar_open, "the last press closed the column");
    }

    #[test]
    fn the_find_overlay_starts_away_and_returns_the_state_it_left() {
        // ⌘F raises it, the cross puts it away: the flag is the only thing that
        // decides whether the editor column paints the layer (§12.2).
        let mut state = DesktopState::default();
        assert!(!state.find_open, "VS Code opens with no find layer");
        assert!(state.toggle_find());
        assert!(!state.toggle_find());
    }

    #[test]
    fn the_sidebar_covers_every_page_once() {
        // Results owns the source viewer, Settings lives in the footer: the bar
        // shows eight rows and still reaches all ten pages.
        assert_eq!(Page::NAV.len(), 8);
        assert!(!Page::NAV.contains(&Page::Settings));
        assert!(!Page::NAV.contains(&Page::SourceViewer));
        assert_eq!(Page::SourceViewer.nav_owner(), Page::Results);
        assert_eq!(Page::Results.nav_owner(), Page::Results);
        assert!(Page::Results.is_active_for(Page::SourceViewer));
        assert!(!Page::Inputs.is_active_for(Page::SourceViewer));
        for page in Page::ALL {
            assert!(!page.nav_label().is_empty());
            // The heading is bilingual: a Chinese phrase and the English term.
            assert!(
                page.heading().chars().any(|c| c as u32 >= 0x4E00)
                    && page.heading().chars().any(|c| c.is_ascii_alphabetic()),
                "{}: the heading must pair Chinese with the English term",
                page.title()
            );
        }
        assert_eq!(Page::Dashboard.nav_label(), "Dashboard");
        assert_eq!(Page::Tasks.nav_label(), "Tasks");
        assert_eq!(Page::Diagnostics.nav_label(), "Diagnostics");
    }

    #[test]
    fn task_tabs_partition_the_real_statuses() {
        assert_eq!(TaskFilter::ALL.len(), 4);
        assert!(TaskFilter::Running.matches("Running"));
        assert!(TaskFilter::Running.matches("Queued"));
        assert!(TaskFilter::Running.matches("Cancelling"));
        assert!(!TaskFilter::Running.matches("Completed"));
        assert!(TaskFilter::Completed.matches("Completed"));
        assert!(TaskFilter::Completed.matches("CompletedWithWarnings"));
        // Partial and Failed share a tab but never a label: both are shown.
        assert!(TaskFilter::PartialOrFailed.matches("Partial"));
        assert!(TaskFilter::PartialOrFailed.matches("Failed"));
        assert!(TaskFilter::PartialOrFailed.matches("ResourceLimited"));
        assert!(!TaskFilter::PartialOrFailed.matches("Running"));
        // `All` shows everything, including a status the app has never seen.
        assert!(
            TaskFilter::All.matches("SomethingNew"),
            "a new status would hide"
        );
        assert!(!TaskFilter::Completed.matches("SomethingNew"));
        // Separator spelling from the DTO layer agrees.
        assert!(!TaskFilter::PartialOrFailed.matches("completed_with_warnings"));
        assert!(TaskFilter::Completed.matches("completed_with_warnings"));
    }

    #[test]
    fn the_project_search_matches_name_or_id_and_trims() {
        let mut state = DesktopState::default();
        assert!(
            state.matches_project("spring-core", "PRJ-0192"),
            "empty shows all"
        );
        state.project_query = "  SPRING ".into();
        assert!(state.matches_project("spring-core-6.1.4", "PRJ-0192"));
        assert!(!state.matches_project("netty-handler", "PRJ-0189"));
        state.project_query = "prj-0189".into();
        assert!(
            state.matches_project("netty-handler", "PRJ-0189"),
            "an id is a valid search term"
        );
    }

    #[test]
    fn the_bottom_panel_toggles_against_its_own_tab() {
        let mut state = DesktopState::default();
        assert_eq!(
            state.toggle_bottom(BottomTab::SourceMap),
            Some(BottomTab::SourceMap)
        );
        // A different tab switches the panel instead of collapsing it.
        assert_eq!(
            state.toggle_bottom(BottomTab::Diagnostics),
            Some(BottomTab::Diagnostics)
        );
        assert_eq!(state.toggle_bottom(BottomTab::Diagnostics), None);
        assert_eq!(BottomTab::ALL.len(), 4);
        for tab in BottomTab::ALL {
            assert!(!tab.label().is_empty());
        }
    }

    #[test]
    fn maximising_the_panel_is_reversed_when_the_panel_goes_away() {
        let mut state = DesktopState::default();
        assert_eq!(state.bottom_tab, None, "the panel starts collapsed");
        assert!(!state.panel_maximized);
        state.toggle_bottom(BottomTab::Output);
        assert!(state.toggle_panel_maximize());
        // A press on the open tab collapses the panel, and a maximised panel is the one
        // thing that hides the editor's stage — so the flag has to go with it, or the
        // column would be left empty with no control that can refill it.
        assert_eq!(state.toggle_bottom(BottomTab::Output), None);
        assert!(
            !state.panel_maximized,
            "the editor's height comes back with the panel"
        );
        state.toggle_bottom(BottomTab::Recovery);
        state.toggle_panel_maximize();
        state.close_bottom();
        assert_eq!(state.bottom_tab, None);
        assert!(
            !state.panel_maximized,
            "the cross puts the panel away however it was raised, without naming the tab"
        );
    }

    #[test]
    fn a_dropped_menu_is_the_only_layer_the_bar_can_have() {
        let mut state = DesktopState::default();
        assert_eq!(
            state.menu_open, None,
            "no column is dropped on the first frame"
        );
        assert_eq!(state.toggle_menu(Menu::File), Some(Menu::File));
        // Moving along the bar swaps the layer instead of stacking a second one, which is
        // what lets a press on the next title be one press rather than a close and an
        // open.
        assert_eq!(state.toggle_menu(Menu::View), Some(Menu::View));
        assert_eq!(
            state.toggle_menu(Menu::View),
            None,
            "the open title closes itself"
        );
        state.toggle_menu(Menu::Run);
        state.close_menu();
        assert_eq!(
            state.menu_open, None,
            "and any row's press ends the same way"
        );
    }

    #[test]
    fn the_section_fold_and_the_tree_fold_are_separate_decisions() {
        let mut state = DesktopState::default();
        assert!(
            state.explorer_section_open,
            "VS Code leaves the file section expanded when the view opens"
        );
        assert!(!state.toggle_explorer_section());
        assert!(
            state.toggle_explorer_section(),
            "and the same header expands it back"
        );
        // Collapse All takes the node set the shell's data implies and shuts every one of
        // them. A tree node starts open and is folded by name; a file node starts shut and
        // is opened by name — two opposite lists, so the action has to reach both.
        state.toggle_unit("a");
        state.toggle_node("pkg:com.demo");
        assert!(state.unit_open("a"), "the file is expanded");
        assert!(
            !state.node_open("pkg:com.demo") && state.node_open("type:a:3"),
            "one package was folded by hand while the type under it is still showing"
        );
        state.collapse_all(&["pkg:com.demo".to_owned(), "type:a:3".to_owned()]);
        assert!(
            !state.node_open("pkg:com.demo") && !state.node_open("type:a:3"),
            "every node the shell names ends up folded, touched or not"
        );
        assert!(
            state.node_open("pkg:org.demo"),
            "a node the shell never named keeps its own state — the set is the tree, not a global switch"
        );
        assert!(
            !state.unit_open("a"),
            "and a file node, held as an open list rather than a closed one, is emptied with it"
        );
        // The list is replaced rather than extended, so folds of files that dropped out of
        // the index cannot pile up frame after frame.
        state.collapse_all(&["pkg:org.demo".to_owned()]);
        assert!(
            state
                .explorer_collapsed
                .iter()
                .all(|held| held != "pkg:com.demo"),
            "a collapse does not remember a package that is no longer there"
        );
    }

    #[test]
    fn a_second_click_on_the_same_row_clears_the_selection() {
        let mut picked = None;
        assert!(select_row(&mut picked, "ART-1"));
        assert_eq!(picked, Some("ART-1"));
        assert!(!select_row(&mut picked, "ART-1"), "same row deselects");
        assert_eq!(picked, None);
        assert!(
            select_row(&mut picked, "ART-2"),
            "another row takes the slot"
        );
        assert_eq!(picked, Some("ART-2"));
    }
}
