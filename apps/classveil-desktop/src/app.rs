//! The egui/eframe application shell (JRX-M5-WF-110 §4, §12.1).
//!
//! This is the **only** module that renders with egui (the narrow font-chain
//! exception is [`crate::fonts`]). It is a thin projection:
//! it renders [`crate::view`] models and folds [`crate::message`] events into
//! [`crate::state`]. No business rule, no persistence access and no long work
//! happen here — every query runs on a background executor and every decompile
//! runs on the [`crate::runtime`] worker, so the UI thread never blocks
//! (§7.1, §13.3, DT-018). Rendering itself is not unit-tested (headless CI has
//! no display); the tested surface is `view`/`runtime`/`state`/`bootstrap` plus
//! the decision layers this shell projects: `commands`, `fonts`, `filedialog`
//! (DT-027, DT-028).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use classveil_application::common::{ArtifactId, InputId, ProjectId, TaskId};
use classveil_application::dto::DecompileOptions;
use classveil_infrastructure::ApplicationContext;

use crate::commands::{self, Action, Key as ShortcutKey};
use crate::filedialog::{self, PickOutcome};
use crate::fonts::{self, Installed};
use crate::highlight::{self, Span, TokenKind};
use crate::message::DesktopMessage;
use crate::outline::{self, ClassOutline};
use crate::runtime::{DecompileSpec, TaskRunner, detect_input_source};
use crate::state::{DesktopState, Page, PathFields, PendingJump, PickTarget, Theme, ViewState};
use crate::view::{
    self, ArtifactItem, ConfigView, CountsView, DiagnosticItem, InputItem, InputScanView,
    IntegrityView, ProjectItem, ResultView, SourceMarker, SourceView, TaskItem, ViewResult,
};

/// The application context id used when none is selected yet (§4.3). The UI
/// only ever passes identifiers through the services, never paths.
const DEFAULT_PROJECT: &str = "desktop";

/// Rows of source rendered per viewport page (M6-WF-02 render budget).
pub const SOURCE_PAGE_ROWS: usize = 150;

/// A background query job: runs off the UI thread and returns a typed result.
pub type Job = Box<dyn FnOnce() -> Loaded + Send>;

/// What a background query resolved to, matched back onto a page's view state.
#[derive(Debug)]
pub enum Loaded {
    Projects(ViewResult<Vec<ProjectItem>>),
    Created(ViewResult<ProjectItem>),
    Inputs(ViewResult<Vec<InputItem>>),
    Scan(ViewResult<InputScanView>),
    Removed(ViewResult<InputId>),
    Tasks(ViewResult<Vec<TaskItem>>),
    Result(ViewResult<Option<ResultView>>),
    ArtifactIndex(ViewResult<Vec<(ArtifactId, String)>>),
    /// A source tab resolved for one artifact id (M6-WF-01 tabs).
    Source(String, ViewResult<SourceView>),
    Artifacts(ViewResult<Vec<ArtifactItem>>),
    Diagnostics(ViewResult<Vec<DiagnosticItem>>),
    Counts(ViewResult<CountsView>),
    Config(ViewResult<ConfigView>),
    Integrity(ViewResult<IntegrityView>),
    Exported(ViewResult<u64>),
    Validated(ViewResult<()>),
}

/// The eframe application (§12.1).
pub struct ClassveilApp {
    context: Arc<ApplicationContext>,
    services: Arc<classveil_application::assembly::ApplicationServices>,
    state: DesktopState,
    runner: TaskRunner,
    message_rx: Receiver<DesktopMessage>,
    loaded_rx: Receiver<Loaded>,
    jobs_tx: Sender<Job>,
    _loader: std::thread::JoinHandle<()>,
    // Per-page view state (§6.2). Kept as explicit states, never parallel bools.
    projects: ViewState<Vec<ProjectItem>>,
    inputs: ViewState<Vec<InputItem>>,
    scan: ViewState<InputScanView>,
    tasks: ViewState<Vec<TaskItem>>,
    result: ViewState<Option<ResultView>>,
    artifact_index: ViewState<Vec<(ArtifactId, String)>>,
    /// Per-tab source content and the outline derived from it (M6-WF-01).
    tab_content: HashMap<String, ViewState<SourceView>>,
    tab_outlines: HashMap<String, Vec<ClassOutline>>,
    /// Per-tab inline markers (M6-WF-02 uncertainty + fidelity bands).
    tab_markers: HashMap<String, Vec<SourceMarker>>,
    /// Paged source viewport state (M6-WF-02).
    first_row: usize,
    search: String,
    search_applied: String,
    search_hits: Vec<usize>,
    search_pos: usize,
    artifacts: ViewState<Vec<ArtifactItem>>,
    diagnostics: ViewState<Vec<DiagnosticItem>>,
    counts: ViewState<CountsView>,
    config: ViewState<ConfigView>,
    integrity: ViewState<IntegrityView>,
    notice: Option<String>,
    /// The four path fields the pages expose, held together so a dialog or a
    /// drag & drop can be routed through `PickTarget` instead of ad-hoc writes
    /// (M6 desktop UX).
    paths: PathFields,
    project_name: String,
    project_desc: String,
    /// One-shot request to move the keyboard into the find box (⌘F, §10.6).
    focus_find: bool,
    /// What the font fallback decided on the first frame, verbatim (§10.5).
    font_report: Option<String>,
    /// The pixels-per-point the backend reports, shown in the status bar so DPI
    /// scaling is *observable* instead of assumed (§10.4).
    scale: f32,
}

impl ClassveilApp {
    /// Builds the app over the shared application context (§3.2). Desktop holds
    /// only a shared `Arc` reference; it never re-initialises any component.
    pub fn new(context: Arc<ApplicationContext>) -> Self {
        let services = Arc::clone(&context.services);

        let (message_tx, message_rx) = channel::<DesktopMessage>();
        let (jobs_tx, jobs_rx) = channel::<Job>();
        let (loaded_tx, loaded_rx) = channel::<Loaded>();

        // A single background loader drains query jobs off the UI thread. When
        // the app drops, `jobs_tx` drops, `recv` errors and the thread exits
        // cleanly (§3.3 shutdown releases it).
        let _loader = std::thread::spawn(move || {
            while let Ok(job) = jobs_rx.recv() {
                let loaded = job();
                let _ = loaded_tx.send(loaded);
            }
        });

        let runner = TaskRunner::new(Arc::clone(&services), message_tx);

        Self {
            context,
            services,
            state: DesktopState::default(),
            runner,
            message_rx,
            loaded_rx,
            jobs_tx,
            _loader,
            projects: ViewState::Idle,
            inputs: ViewState::Idle,
            scan: ViewState::Idle,
            tasks: ViewState::Idle,
            result: ViewState::Idle,
            artifact_index: ViewState::Idle,
            tab_content: HashMap::new(),
            tab_outlines: HashMap::new(),
            tab_markers: HashMap::new(),
            first_row: 0,
            search: String::new(),
            search_applied: String::new(),
            search_hits: Vec::new(),
            search_pos: 0,
            artifacts: ViewState::Idle,
            diagnostics: ViewState::Idle,
            counts: ViewState::Idle,
            config: ViewState::Idle,
            integrity: ViewState::Idle,
            notice: None,
            paths: PathFields::default(),
            project_name: String::new(),
            project_desc: String::new(),
            focus_find: false,
            font_report: None,
            scale: 1.0,
        }
    }

    /// The resolved data root for the title bar (§4.1).
    pub fn data_root(&self) -> String {
        self.context.paths.root.display().to_string()
    }

    fn project_id(&self) -> ProjectId {
        ProjectId::from(
            self.state
                .selected_project
                .as_deref()
                .unwrap_or(DEFAULT_PROJECT),
        )
    }

    fn task_id(&self) -> Option<TaskId> {
        self.state.selected_task.as_deref().map(TaskId::from)
    }

    /// Enqueues a query so it runs off the UI thread (§7.1).
    fn spawn<F>(&self, job: F)
    where
        F: FnOnce() -> Loaded + Send + 'static,
    {
        let _ = self.jobs_tx.send(Box::new(job));
    }

    /// Folds background messages into UI state (§6.3, §7.2).
    fn consume_messages(&mut self) {
        while let Ok(message) = self.message_rx.try_recv() {
            match message {
                DesktopMessage::TaskSubmitted { task_id } => {
                    self.state.busy = true;
                    self.state.selected_task = Some(task_id);
                    self.state.navigate(Page::Tasks);
                }
                DesktopMessage::TaskProgress {
                    task_id,
                    stage,
                    completed,
                    total,
                } => {
                    // Only real counts reach the view; nothing is estimated.
                    let matches = self
                        .state
                        .selected_task
                        .as_deref()
                        .is_some_and(|id| id == task_id);
                    if matches {
                        self.notice = Some(format!(
                            "running{}{}",
                            stage.map(|s| format!(" · {s}")).unwrap_or_default(),
                            match (completed, total) {
                                (Some(c), Some(t)) => format!(" · {c}/{t}"),
                                _ => String::new(),
                            }
                        ));
                    }
                }
                DesktopMessage::TaskFinished(outcome) => {
                    self.state.busy = false;
                    self.notice = None;
                    self.state.selected_task = Some(outcome.task_id);
                }
                DesktopMessage::ActionFailed { message } => {
                    self.state.busy = false;
                    self.notice = Some(message);
                }
            }
        }
    }

    /// Applies a completed background load to the right view state (§6.2).
    fn apply_loaded(&mut self, loaded: Loaded) {
        match loaded {
            Loaded::Projects(Ok(items)) => {
                self.projects = list_or_empty(items);
            }
            Loaded::Projects(Err(e)) => self.projects = ViewState::Error(e.display()),
            Loaded::Created(Ok(project)) => {
                self.notice = Some(format!("created project {}", project.id));
                self.state.selected_project = Some(project.id);
                self.reload_projects();
            }
            Loaded::Created(Err(e)) => self.notice = Some(e.display()),
            Loaded::Inputs(Ok(items)) => {
                self.inputs = list_or_empty(items);
            }
            Loaded::Inputs(Err(e)) => self.inputs = ViewState::Error(e.display()),
            Loaded::Scan(Ok(scan)) => {
                self.scan = ViewState::Ready(scan);
                self.reload_inputs();
            }
            Loaded::Scan(Err(e)) => self.scan = ViewState::Error(e.display()),
            Loaded::Removed(Ok(id)) => {
                self.notice = Some(format!("removed input {id}"));
                self.reload_inputs();
            }
            Loaded::Removed(Err(e)) => self.notice = Some(e.display()),
            Loaded::Tasks(Ok(items)) => {
                self.tasks = list_or_empty(items);
            }
            Loaded::Tasks(Err(e)) => self.tasks = ViewState::Error(e.display()),
            Loaded::Result(Ok(Some(view))) => self.result = ViewState::Ready(Some(view)),
            Loaded::Result(Ok(None)) => self.result = ViewState::Empty,
            Loaded::Result(Err(e)) => self.result = ViewState::Error(e.display()),
            Loaded::ArtifactIndex(Ok(list)) => {
                let auto_open = list.first().cloned();
                self.artifact_index = list_or_empty(list);
                // First index load on the viewer page focuses the first
                // source, so "open a class" is one click from a task (M6-WF-01).
                if self.state.tabs.is_empty()
                    && self.state.active_page == Page::SourceViewer
                    && let Some((id, name)) = auto_open
                {
                    self.open_source_tab(id.as_str(), &name);
                }
            }
            Loaded::ArtifactIndex(Err(e)) => self.artifact_index = ViewState::Error(e.display()),
            Loaded::Source(artifact_id, Ok(src)) => {
                let markers = view::uncertainty_markers(&src.text);
                let outlines = outline::outline_of(&src.text);
                self.tab_markers.insert(artifact_id.clone(), markers);
                self.tab_outlines.insert(artifact_id.clone(), outlines);
                self.tab_content.insert(artifact_id, ViewState::Ready(src));
                // A locate requested before the tab loaded lands now
                // (M6-WF-03).
                self.consume_pending_jump();
            }
            Loaded::Source(artifact_id, Err(e)) => {
                self.tab_content
                    .insert(artifact_id, ViewState::Error(e.display()));
            }
            Loaded::Artifacts(Ok(items)) => {
                self.artifacts = list_or_empty(items);
            }
            Loaded::Artifacts(Err(e)) => self.artifacts = ViewState::Error(e.display()),
            Loaded::Diagnostics(Ok(items)) => {
                self.diagnostics = list_or_empty(items);
            }
            Loaded::Diagnostics(Err(e)) => self.diagnostics = ViewState::Error(e.display()),
            Loaded::Counts(Ok(counts)) => self.counts = ViewState::Ready(counts),
            Loaded::Counts(Err(e)) => self.counts = ViewState::Error(e.display()),
            Loaded::Config(Ok(config)) => self.config = ViewState::Ready(config),
            Loaded::Config(Err(e)) => self.config = ViewState::Error(e.display()),
            Loaded::Integrity(Ok(view)) => self.integrity = ViewState::Ready(view),
            Loaded::Integrity(Err(e)) => self.integrity = ViewState::Error(e.display()),
            Loaded::Exported(Ok(bytes)) => self.notice = Some(format!("exported {bytes} bytes")),
            Loaded::Exported(Err(e)) => self.notice = Some(e.display()),
            Loaded::Validated(Ok(())) => self.notice = Some("configuration is valid".into()),
            Loaded::Validated(Err(e)) => self.notice = Some(e.display()),
        }
    }

    fn consume_loaded(&mut self) {
        while let Ok(loaded) = self.loaded_rx.try_recv() {
            self.apply_loaded(loaded);
        }
    }

    // --- path picking (native dialog + drag & drop, M6 desktop UX) ---

    /// Opens the platform dialog for one target and records the result. The
    /// panel is modal, so this blocks the update call only — decompiles run on
    /// the runtime worker and keep progressing behind it (§7.1, DT-018).
    fn browse(&mut self, target: PickTarget) {
        let slot = target.slot();
        let start = filedialog::start_dir(self.paths.get(slot));
        match filedialog::pick(target, start.as_deref()) {
            PickOutcome::Picked(path) => self.record_path(target, &path),
            PickOutcome::Cancelled => {
                self.notice = Some(format!("{}: selection cancelled", target.label()));
            }
            PickOutcome::Unavailable(message) => {
                self.notice = Some(format!("{}: {message}", target.label()));
            }
        }
    }

    /// Stores a resolved path in the field its target owns and reports the text
    /// verbatim, so the status bar shows exactly what will be submitted. Nothing
    /// is acted on automatically: choosing a path is not the same as asking for
    /// a scan or a decompile (§5.3, §5.4).
    fn record_path(&mut self, target: PickTarget, path: &Path) {
        let stored = self.paths.set(target.slot(), path);
        self.notice = Some(format!("{}: {stored}", target.label()));
    }

    /// Folds dropped files into the active page's path field. The winit backend
    /// hands over absolute paths, so a class / jar / folder can be dropped
    /// instead of typed. A single-value field means the last drop wins, and a
    /// page that cannot take the path says so rather than swallowing the
    /// gesture (§9.3).
    fn consume_drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect::<Vec<_>>()
        });
        for path in dropped {
            match PickTarget::for_drop(self.state.active_page, path.is_dir()) {
                Some(target) => self.record_path(target, &path),
                None => {
                    self.notice = Some(format!(
                        "{} cannot be dropped on {}; use Browse on Inputs or Decompile",
                        path.display(),
                        self.state.active_page.title()
                    ));
                }
            }
        }
    }

    // --- keyboard shortcuts & font fallback (M6-WF-06, TECH-019 §10.4-§10.6) ---

    /// The host platform, for the shortcut labels and the font candidate list.
    /// `std::env::consts::OS` is the only platform name these tables are keyed
    /// by; nothing else about the host is assumed (§10.5).
    fn os(&self) -> &'static str {
        std::env::consts::OS
    }

    /// Installs the CJK font fallback once and records what it decided.
    /// Failure is a report, never a panic — a host without any candidate font
    /// keeps egui's bundled glyphs (§10.5).
    fn ensure_fonts(&mut self, ctx: &egui::Context) {
        if self.font_report.is_some() {
            return;
        }
        let os = self.os();
        let outcome = fonts::install(
            ctx,
            os,
            |path| Path::new(path).exists(),
            |path| std::fs::read(path).ok(),
        );
        self.font_report = Some(match outcome {
            Installed::Extended { family } => format!("font fallback: {family}"),
            Installed::Builtin { reason } => format!("fonts: {reason}"),
        });
    }

    /// Maps an egui physical key onto the binding-table key.
    fn shortcut_key(key: egui::Key) -> ShortcutKey {
        match key {
            egui::Key::F => ShortcutKey::F,
            egui::Key::W => ShortcutKey::W,
            egui::Key::Tab => ShortcutKey::Tab,
            egui::Key::F3 => ShortcutKey::F3,
            egui::Key::F5 => ShortcutKey::F5,
            egui::Key::Escape => ShortcutKey::Escape,
            _ => ShortcutKey::Other,
        }
    }

    /// Resolves the frame's key and clipboard events through the unified command
    /// map (§10.6:按键判断不散落在界面里). Bindings are *exact*, so a stale
    /// modifier state can only make an action not fire, never fire the wrong one.
    fn consume_shortcuts(&mut self, ctx: &egui::Context) {
        let (keys, clipboard) = ctx.input(|i| {
            let pressed: Vec<egui::Key> = i
                .raw
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        ..
                    } => Some(*key),
                    _ => None,
                })
                .collect();
            let clipboard = i.raw.events.iter().find_map(|event| match event {
                egui::Event::Copy => Some(commands::Event::Copy),
                egui::Event::Paste(_) => Some(commands::Event::Paste),
                egui::Event::Cut => Some(commands::Event::Cut),
                _ => None,
            });
            let pasted = i.raw.events.iter().rev().find_map(|event| match event {
                egui::Event::Paste(text) => Some(text.clone()),
                _ => None,
            });
            let modifiers = commands::Modifiers {
                command: i.modifiers.command,
                shift: i.modifiers.shift,
                alt: i.modifiers.alt,
            };
            (pressed, (clipboard, pasted, modifiers))
        });
        let (clipboard_event, pasted, modifiers) = clipboard;

        // A popup owns Escape (and any focused text field owns typing), so the
        // frame is skipped while one is open rather than acting behind it.
        let popup_open = egui::Popup::is_any_open(ctx);
        let mut fired = None;
        if !popup_open {
            for key in keys {
                if let Some(action) = commands::action_for(Self::shortcut_key(key), modifiers) {
                    fired = Some(action);
                    break;
                }
            }
        }
        if let Some(action) = fired {
            self.apply_action(ctx, action, None);
            return;
        }
        // The backend converts ⌘C / ⌘V into Copy / Paste events before any key
        // reaches us, so clipboard commands ride that stream. When a text widget
        // has focus the gesture belongs to the widget — desktop never steals it.
        let text_owns_clipboard = ctx.memory(|m| m.focused().is_some());
        if let Some(event) = clipboard_event
            && !text_owns_clipboard
            && let Some(action) = commands::action_for_event(event)
        {
            self.apply_action(ctx, action, pasted);
        }
    }

    /// The loaded source text of the focused tab, when there is one.
    fn active_source_text(&self) -> Option<String> {
        let id = self.state.active_tab.as_deref()?;
        match self.tab_content.get(id) {
            Some(ViewState::Ready(src)) => Some(src.text.clone()),
            _ => None,
        }
    }

    /// Performs one shortcut action. Every branch reports through `notice`, so a
    /// key press that cannot be honoured says so instead of doing nothing
    /// silently (§9.3).
    fn apply_action(&mut self, ctx: &egui::Context, action: Action, pasted: Option<String>) {
        match action {
            Action::FindFocus => {
                if self.state.active_tab.is_none() {
                    self.notice = Some("no source tab is open to search".into());
                } else {
                    self.state.navigate(Page::SourceViewer);
                    self.focus_find = true;
                }
            }
            Action::FindNext | Action::FindPrev => {
                let forward = action == Action::FindNext;
                if self.search.is_empty() {
                    self.notice = Some(format!(
                        "type a search term first ({})",
                        commands::shortcut_label(Action::FindFocus, self.os())
                    ));
                } else if let Some(text) = self.active_source_text() {
                    match self.advance_search(&text, forward) {
                        Some(line) => {
                            self.first_row = line.saturating_sub(1 + SOURCE_PAGE_ROWS / 2);
                            self.notice = Some(format!("hit at line {line}"));
                        }
                        None => {
                            self.notice =
                                Some(format!("\"{}\" is nowhere in this source", self.search));
                        }
                    }
                } else {
                    self.notice = Some("no source tab is open to search".into());
                }
            }
            Action::CloseTab => match self.state.active_tab.clone() {
                Some(id) => {
                    self.tab_content.remove(&id);
                    self.tab_outlines.remove(&id);
                    self.tab_markers.remove(&id);
                    let remains = self.state.close_tab(&id).is_some();
                    if remains {
                        self.reset_viewport();
                    }
                    self.notice = Some(if remains {
                        "tab closed".into()
                    } else {
                        "all tabs closed".into()
                    });
                }
                None => self.notice = Some("no tab to close".into()),
            },
            Action::NextTab | Action::PrevTab => {
                let delta = if action == Action::NextTab { 1 } else { -1 };
                match self.state.cycle_tab(delta) {
                    Some(id) => {
                        self.reset_viewport();
                        self.ensure_tab_loaded(&id);
                    }
                    None => self.notice = Some("no source tab is open".into()),
                }
            }
            Action::Refresh => {
                let page = self.state.active_page;
                self.on_enter(page);
                self.notice = Some(format!("reloading {}", page.title()));
            }
            Action::CancelTask => match (self.state.busy, self.state.selected_task.clone()) {
                (true, Some(id)) => self.cancel_one(id),
                (false, _) => self.notice = Some("no task is running".into()),
                (true, None) => self.notice = Some("a task is running but none is selected".into()),
            },
            Action::CopyPath | Action::PastePath => {
                let Some(target) = PickTarget::for_page(self.state.active_page) else {
                    self.notice = Some(format!(
                        "{} has no path field to {}",
                        self.state.active_page.title(),
                        if action == Action::CopyPath {
                            "copy"
                        } else {
                            "paste"
                        }
                    ));
                    return;
                };
                if action == Action::CopyPath {
                    let text = self.paths.get(target.slot()).to_string();
                    if text.is_empty() {
                        self.notice = Some(format!("{} is empty", target.label()));
                    } else {
                        ctx.copy_text(text.clone());
                        self.notice = Some(format!("copied {}: {text}", target.label()));
                    }
                } else {
                    match pasted.filter(|t| !t.trim().is_empty()) {
                        Some(text) => {
                            let stored = self.paths.paste(target.slot(), &text);
                            self.notice = Some(format!("{}: {stored}", target.label()));
                        }
                        None => self.notice = Some("clipboard holds no path".into()),
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    // --- page actions (each defers IO off the UI thread) ---

    fn reload_projects(&mut self) {
        self.projects = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Projects(view::present_projects(&services, 100)));
    }

    fn reload_tasks(&mut self) {
        self.tasks = ViewState::Loading;
        let services = Arc::clone(&self.services);
        let project_id = self.project_id();
        self.spawn(move || Loaded::Tasks(view::present_tasks(&services, &project_id, 100)));
    }

    fn load_result(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.result = ViewState::Error("no task selected".into());
            return;
        };
        self.result = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Result(view::present_result(&services, &task_id)));
        self.load_artifact_index();
    }

    /// Loads the (artifact id, display name) index of the selected task's
    /// available sources — the join key for class → source tabs (M6-WF-01).
    fn load_artifact_index(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.artifact_index = ViewState::Error("no task selected".into());
            return;
        };
        self.artifact_index = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::ArtifactIndex(view::source_artifacts(&services, &task_id)));
    }

    /// Opens (or focuses) a source tab and makes the viewer active; loading a
    /// tab the first time runs off the UI thread (M6-WF-01, TECH-013 §13.2).
    fn open_source_tab(&mut self, artifact_id: &str, label: &str) {
        let switched = self.state.active_tab.as_deref() != Some(artifact_id);
        let created = self.state.open_tab(artifact_id, label);
        if switched {
            self.reset_viewport();
        }
        self.state.navigate(Page::SourceViewer);
        if created || !self.tab_content.contains_key(artifact_id) {
            self.ensure_tab_loaded(artifact_id);
        }
    }

    fn ensure_tab_loaded(&mut self, artifact_id: &str) {
        let already = self
            .tab_content
            .get(artifact_id)
            .is_some_and(|s| matches!(s, ViewState::Loading | ViewState::Ready(_)));
        if already {
            return;
        }
        self.tab_content
            .insert(artifact_id.to_string(), ViewState::Loading);
        let services = Arc::clone(&self.services);
        let id = ArtifactId::from(artifact_id);
        let key = artifact_id.to_string();
        self.spawn(move || Loaded::Source(key, view::present_source(&services, &id)));
    }

    /// Resets the viewer viewport when the focused tab changes (M6-WF-02).
    fn reset_viewport(&mut self) {
        self.first_row = 0;
        self.search.clear();
        self.search_applied.clear();
        self.search_hits.clear();
        self.search_pos = 0;
    }

    /// Advances the in-source search, re-running it when the query changed;
    /// returns the line to land on (M6-WF-02). A freshly typed query lands on
    /// its **first** hit — cycling only starts with the next press, so the first
    /// Enter/F3 never skips a match.
    fn advance_search(&mut self, text: &str, forward: bool) -> Option<usize> {
        let fresh_query = self.search != self.search_applied;
        if fresh_query {
            self.search_hits = view::find_matches(text, &self.search);
            self.search_applied = self.search.clone();
            self.search_pos = 0;
        }
        if self.search_hits.is_empty() {
            return None;
        }
        if fresh_query {
            return self.search_hits.first().copied();
        }
        let len = self.search_hits.len();
        self.search_pos = if forward {
            (self.search_pos + 1) % len
        } else {
            (self.search_pos + len - 1) % len
        };
        self.search_hits.get(self.search_pos).copied()
    }

    /// Requests a source-location jump from a diagnostic row (M6-WF-03):
    /// resolves the class's artifact through the index, opens/focuses its tab
    /// and lands on the method/type line once content exists.
    fn locate_diagnostic(&mut self, d: &DiagnosticItem) {
        let Some(class_id) = d.class_id.clone() else {
            self.notice = Some("diagnostic has no class context to locate".into());
            return;
        };
        let target = match &self.artifact_index {
            ViewState::Ready(list) => list
                .iter()
                .find(|(_, name)| view::source_matches_class(name, &class_id))
                .map(|(id, name)| (id.to_string(), name.clone())),
            _ => None,
        };
        let Some((artifact_id, name)) = target else {
            self.notice = Some(format!("no source artifact indexed for {class_id}"));
            return;
        };
        self.state.pending_jump = Some(PendingJump {
            artifact_id: artifact_id.clone(),
            class_id,
            method_id: d.method_id.clone(),
        });
        self.open_source_tab(&artifact_id, &name);
        self.consume_pending_jump();
    }

    /// Lands a pending locate once its outline is available; an unresolvable
    /// anchor is reported, never guessed at (M6-WF-03).
    fn consume_pending_jump(&mut self) {
        let Some(jump) = self.state.pending_jump.clone() else {
            return;
        };
        let Some(rows) = self.tab_outlines.get(&jump.artifact_id) else {
            return;
        };
        let line = jump
            .method_id
            .as_ref()
            .and_then(|m| {
                rows.iter().find_map(|c| {
                    c.methods
                        .iter()
                        .find(|e| m.contains(&e.name) || e.name.contains(m.as_str()))
                        .map(|e| e.line)
                })
            })
            .or_else(|| {
                let simple = jump.class_id.rsplit('.').next().unwrap_or(&jump.class_id);
                rows.iter()
                    .find(|c| c.name == simple || simple.contains(&c.name))
                    .map(|c| c.line)
            });
        match line {
            Some(line) => {
                self.first_row = line.saturating_sub(76);
                self.state.pending_jump = None;
                self.notice = Some(format!("located line {line}"));
            }
            None => {
                self.state.pending_jump = None;
                self.notice = Some(format!(
                    "no source position for {} ({}); see the Diagnostics list",
                    jump.class_id,
                    jump.method_id.unwrap_or_else(|| "class-level".into())
                ));
            }
        }
    }

    fn reload_inputs(&mut self) {
        self.inputs = ViewState::Loading;
        let services = Arc::clone(&self.services);
        let project_id = self.project_id();
        self.spawn(move || Loaded::Inputs(view::present_inputs(&services, &project_id, 100)));
    }

    fn scan_input(&mut self) {
        let raw = self.paths.input.trim().to_string();
        if raw.is_empty() {
            self.scan = ViewState::Error("enter a class, jar, zip or directory path".into());
            return;
        }
        self.scan = ViewState::Loading;
        let services = Arc::clone(&self.services);
        let project_id = self.project_id();
        self.spawn(move || {
            let source = detect_input_source(Path::new(&raw));
            Loaded::Scan(view::present_input_scan(&services, &project_id, source))
        });
    }

    fn remove_input_row(&mut self, input_id: String) {
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            Loaded::Removed(
                view::remove_input(&services, &InputId::from(input_id.as_str()))
                    .map(move |_| InputId::from(input_id.as_str())),
            )
        });
    }

    fn create_new_project(&mut self) {
        let name = self.project_name.trim().to_string();
        if name.is_empty() {
            self.notice = Some("project name is required".into());
            return;
        }
        let description =
            (!self.project_desc.trim().is_empty()).then(|| self.project_desc.trim().to_string());
        let path = (!self.paths.project.trim().is_empty())
            .then(|| PathBuf::from(self.paths.project.trim()));
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            Loaded::Created(view::create_project(&services, name, description, path))
        });
    }

    fn cancel_one(&mut self, task_id: String) {
        self.tasks = ViewState::Loading;
        let services = Arc::clone(&self.services);
        let project_id = self.project_id();
        self.spawn(move || {
            // "Requested" is not "completed": re-read the list afterwards so
            // the row shows the authoritative state (§5.5, DT-007).
            let _ = view::cancel_task(&services, &TaskId::from(task_id.as_str()));
            Loaded::Tasks(view::present_tasks(&services, &project_id, 100))
        });
    }

    fn export_one(&mut self, artifact_id: String, display_name: String) {
        let dir = self.paths.export_dir.trim().to_string();
        if dir.is_empty() {
            self.notice = Some("set an export directory first".into());
            return;
        }
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            let target = Path::new(&dir).join(&display_name);
            Loaded::Exported(view::export_artifact(
                &services,
                &ArtifactId::from(artifact_id.as_str()),
                &target,
            ))
        });
    }

    fn submit_decompile(&mut self, source_path: String) {
        let spec = DecompileSpec {
            project_id: self.project_id().to_string(),
            source: detect_input_source(Path::new(&source_path)),
            options: DecompileOptions::default(),
        };
        self.runner.submit_decompile(spec);
    }

    fn load_diagnostics(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.diagnostics = ViewState::Error("no task selected".into());
            return;
        };
        self.diagnostics = ViewState::Loading;
        self.counts = ViewState::Loading;
        // The locate flow needs the class → source index too (M6-WF-03).
        self.load_artifact_index();
        let services = Arc::clone(&self.services);
        let counts_task = task_id.clone();
        self.spawn(move || {
            Loaded::Diagnostics(view::present_diagnostics(
                &services,
                &task_id,
                Vec::new(),
                200,
            ))
        });
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            Loaded::Counts(view::present_diagnostic_counts(&services, &counts_task))
        });
    }

    fn load_config(&mut self) {
        self.config = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Config(view::present_config(&services)));
    }

    fn verify_artifact(&mut self, artifact_id: ArtifactId) {
        self.integrity = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Integrity(view::verify_artifact(&services, &artifact_id)));
    }

    fn load_artifacts(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.artifacts = ViewState::Error("no task selected".into());
            return;
        };
        self.artifacts = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Artifacts(view::present_artifacts(&services, &task_id)));
    }

    /// Loads a page's data when it becomes active, off the UI thread (§6.3).
    fn on_enter(&mut self, page: Page) {
        match page {
            Page::Projects => self.reload_projects(),
            Page::Inputs => self.reload_inputs(),
            Page::Tasks => self.reload_tasks(),
            Page::Settings => self.load_config(),
            Page::Results => self.load_result(),
            Page::SourceViewer => self.load_artifact_index(),
            Page::Artifacts => self.load_artifacts(),
            Page::Diagnostics => self.load_diagnostics(),
            Page::Dashboard | Page::Decompile => {}
        }
    }

    /// Paged, line-numbered, colorized source view with search, method
    /// navigation and inline uncertainty markers (M6-WF-02, TECH-013 §12.3).
    /// Only one page of galleys is built per frame; the lexer runs to the
    /// window start so block-comment state stays exact without a full layout.
    #[allow(clippy::too_many_lines)]
    fn render_source_page(&mut self, ui: &mut egui::Ui, artifact_id: &str, src: &SourceView) {
        const PAGE_ROWS: usize = SOURCE_PAGE_ROWS;
        ui.label(format!("{} ({} lines)", src.display_name, src.line_count));

        // Method navigation dropdown from the WF-01 outline (locate & jump).
        let methods: Vec<(String, usize)> = self
            .tab_outlines
            .get(artifact_id)
            .map(|rows| {
                rows.iter()
                    .flat_map(|c| {
                        c.methods
                            .iter()
                            .map(|m| (format!("{}.{}()", c.name, m.name), m.line))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut goto: Option<usize> = None;
        if !methods.is_empty() {
            egui::ComboBox::from_id_salt("method-jump")
                .selected_text("goto method…")
                .show_ui(ui, |ui| {
                    for (label, line) in &methods {
                        if ui.selectable_label(false, label).clicked() {
                            goto = Some(*line);
                        }
                    }
                });
        }
        if let Some(rows) = self.tab_outlines.get(artifact_id) {
            render_outline(ui, rows);
        }

        // Search row: substring hits, Enter/next/prev cycling.
        ui.horizontal(|ui| {
            ui.label("find:");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(180.0)
                    .hint_text("substring"),
            );
            // ⌘F / Ctrl+F asks for the find box; the request is consumed here,
            // on the frame that owns the widget id, and never re-asked (§10.6).
            if self.focus_find {
                resp.request_focus();
                self.focus_find = false;
            }
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let next = ui.button("next").clicked();
            let prev = ui.button("prev").clicked();
            if (resp.lost_focus() && enter) || next {
                goto = self.advance_search(&src.text, true).or(goto);
            } else if prev {
                goto = self.advance_search(&src.text, false).or(goto);
            }
            if !self.search_hits.is_empty() {
                ui.label(format!(
                    "{} of {} hits",
                    self.search_pos + 1,
                    self.search_hits.len()
                ));
            } else if !self.search.is_empty() && self.search_applied == self.search {
                ui.label("no matches");
            }
        });
        if let Some(line) = goto {
            self.first_row = line.saturating_sub(1 + PAGE_ROWS / 2);
        }

        // Paging controls (visible-window rendering, §12.6 render budget).
        let total = src.text.lines().count();
        ui.horizontal(|ui| {
            if ui.button("▲ page").clicked() {
                self.first_row = self.first_row.saturating_sub(PAGE_ROWS);
            }
            if ui.button("▼ page").clicked() {
                self.first_row = (self.first_row + PAGE_ROWS).min(total.saturating_sub(1));
            }
            let from = (self.first_row + 1).min(total);
            let to = (self.first_row + PAGE_ROWS).min(total);
            ui.label(format!("lines {from}–{to} of {total}"));
            if ui.button("top").clicked() {
                self.first_row = 0;
            }
        });

        // Build the owned window before rendering so the draw closure never
        // borrows `self`.
        let hits = &self.search_hits;
        let markers = &self.tab_markers;
        let window_start = self.first_row;
        let window_end = (self.first_row + PAGE_ROWS).min(total);
        let mut lexer = highlight::LineState::default();
        let mut rows: Vec<RenderedRow> = Vec::new();
        for (idx, line) in src.text.lines().enumerate() {
            if idx >= window_end {
                break;
            }
            let spans = highlight::highlight_line(line, &mut lexer);
            let number = idx + 1;
            if idx >= window_start {
                let marker = markers
                    .get(artifact_id)
                    .and_then(|ms| ms.iter().find(|m| m.line == number).cloned());
                rows.push(RenderedRow {
                    number,
                    spans,
                    hit: hits.contains(&number),
                    marker,
                });
            }
        }
        let text_color = ui.visuals().text_color();
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        egui::ScrollArea::vertical()
            .id_salt("source-body")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for row in &rows {
                    ui.horizontal(|ui| {
                        let num_color = if row.hit {
                            egui::Color32::from_rgb(86, 156, 214)
                        } else {
                            text_color.gamma_multiply(0.45)
                        };
                        ui.label(
                            egui::RichText::new(format!("{:>5}", row.number))
                                .monospace()
                                .color(num_color),
                        );
                        let mut job = egui::text::LayoutJob::default();
                        for span in &row.spans {
                            job.append(
                                &span.text,
                                0.0,
                                egui::TextFormat {
                                    font_id: egui::FontId::monospace(row_height),
                                    color: span_color(span.kind, text_color),
                                    ..Default::default()
                                },
                            );
                        }
                        ui.label(job);
                        if let Some(marker) = &row.marker {
                            ui.label(
                                egui::RichText::new(format!("● {}", marker.code))
                                    .color(marker_color(&marker.severity)),
                            )
                            .on_hover_text(format!(
                                "[{}] {} — {}",
                                marker.severity, marker.code, marker.text
                            ));
                        }
                    });
                }
            });
    }

    /// The status line: lifecycle, then the platform facts the cross-platform
    /// checklist needs (font decision and scale factor), then the notice.
    /// DPI and the font fallback stay visible because both are reported by the
    /// backend rather than assumed (§10.4, §10.5).
    fn status_text(&self) -> String {
        let lifecycle = format!("{:?}", self.context.lifecycle.state());
        let mut line = format!(
            "{lifecycle} · {}",
            self.font_report.clone().unwrap_or_default()
        );
        line.push_str(&format!(" · {:.2}px/pt", self.scale));
        if self.state.busy {
            format!(
                "{line} · busy · {}",
                self.notice.clone().unwrap_or_default()
            )
        } else {
            match &self.notice {
                Some(n) => format!("{line} · {n}"),
                None => line,
            }
        }
    }
}

impl eframe::App for ClassveilApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ensure_fonts(ctx);
        self.scale = ctx.pixels_per_point();
        self.consume_messages();
        self.consume_loaded();
        self.consume_drops(ctx);
        self.consume_shortcuts(ctx);

        egui::TopBottomPanel::top("title").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Classveil");
                ui.separator();
                ui.label(self.data_root());
            });
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(self.status_text());
            });
        });

        egui::SidePanel::left("navigation")
            .default_width(160.0)
            .show(ctx, |ui| {
                for page in Page::ALL {
                    if ui
                        .selectable_value(&mut self.state.active_page, page, page.title())
                        .clicked()
                    {
                        self.on_enter(page);
                    }
                }
            });

        egui::CentralPanel::default().show(ctx, |ui| {
            let page = self.state.active_page;
            ui.heading(page.title());
            self.render_page(ui, page);
        });

        // Session theme (M6-WF-01, TECH-013 §14.1).
        ctx.set_visuals(match self.state.theme {
            Theme::Dark => egui::Visuals::dark(),
            Theme::Light => egui::Visuals::light(),
        });

        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

impl ClassveilApp {
    /// Renders one page. Snapshots are cloned out of `self` so the borrow of a
    /// view state never overlaps a mutation of the selection state (§6.3).
    #[allow(clippy::too_many_lines)]
    fn render_page(&mut self, ui: &mut egui::Ui, page: Page) {
        match page {
            Page::Projects => {
                let mut browse_workspace = false;
                ui.group(|ui| {
                    ui.label("Create project:");
                    ui.horizontal(|ui| {
                        ui.label("name");
                        ui.text_edit_singleline(&mut self.project_name);
                    });
                    ui.horizontal(|ui| {
                        ui.label("desc");
                        ui.text_edit_singleline(&mut self.project_desc);
                    });
                    ui.horizontal(|ui| {
                        ui.label("path");
                        ui.text_edit_singleline(&mut self.paths.project);
                        if ui.button("Browse…").clicked() {
                            browse_workspace = true;
                        }
                    });
                    if ui.button("Create").clicked() {
                        self.create_new_project();
                    }
                });
                if browse_workspace {
                    self.browse(PickTarget::ProjectDirectory);
                }
                if ui.button("Reload").clicked() {
                    self.reload_projects();
                }
                let snapshot = self.projects.clone();
                match snapshot {
                    ViewState::Ready(items) => {
                        for item in items {
                            let selected =
                                self.state.selected_project.as_deref() == Some(item.id.as_str());
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        selected,
                                        format!("{} — {}", item.id, item.name),
                                    )
                                    .clicked()
                                {
                                    self.state.selected_project = Some(item.id.clone());
                                }
                                if ui.button("open").clicked() {
                                    self.state.selected_project = Some(item.id.clone());
                                    self.notice = Some(format!("project {} open", item.id));
                                }
                            });
                        }
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::Inputs => {
                let mut browse = None;
                ui.horizontal(|ui| {
                    ui.label("Class / JAR / ZIP / directory:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.paths.input)
                            .hint_text("absolute path, or pick / drop one below"),
                    );
                });
                ui.horizontal(|ui| {
                    if ui.button("Scan & register").clicked() {
                        self.scan_input();
                    }
                    if ui.button("Reload list").clicked() {
                        self.reload_inputs();
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Browse file…").clicked() {
                        browse = Some(PickTarget::InputFile);
                    }
                    if ui.button("Browse folder…").clicked() {
                        browse = Some(PickTarget::InputDirectory);
                    }
                    ui.label("or drop a class / jar / folder onto the window");
                });
                if let Some(target) = browse {
                    self.browse(target);
                }
                let scan_snapshot = self.scan.clone();
                ui.group(|ui| match scan_snapshot {
                    ViewState::Ready(s) => {
                        ui.label(format!(
                            "scan {} · entries {} · classes {} · rejected {} · warnings {} · errors {}",
                            s.status,
                            s.total_entries,
                            s.class_entries,
                            s.rejected_entries,
                            s.warning_count,
                            s.error_count
                        ));
                    }
                    other => render_placeholder(ui, &other),
                });
                let list = self.inputs.clone();
                match list {
                    ViewState::Ready(items) => {
                        for item in items {
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{}  {}  {}  classes {:?}  [{}]",
                                    item.id, item.kind, item.name, item.class_count, item.status
                                ));
                                if ui.button("remove").clicked() {
                                    self.remove_input_row(item.id.clone());
                                }
                            });
                        }
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::Tasks => {
                if ui.button("Reload").clicked() {
                    self.reload_tasks();
                }
                let snapshot = self.tasks.clone();
                match snapshot {
                    ViewState::Ready(items) => {
                        let mut cancel: Option<String> = None;
                        for item in items {
                            let selected =
                                self.state.selected_task.as_deref() == Some(item.id.as_str());
                            let label = format!(
                                "{}  {:?}  {}",
                                item.id,
                                item.status,
                                progress_line(&item.progress)
                            );
                            ui.horizontal(|ui| {
                                if ui.selectable_label(selected, label).clicked() {
                                    self.state.selected_task = Some(item.id.clone());
                                }
                                if !item.status.is_terminal() && ui.button("cancel").clicked() {
                                    cancel = Some(item.id.clone());
                                }
                            });
                        }
                        if let Some(id) = cancel {
                            self.cancel_one(id);
                        }
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::Results => {
                if ui.button("Load result").clicked() {
                    self.load_result();
                }
                let snapshot = self.result.clone();
                let index = self.artifact_index.clone();
                let mut open_class: Option<String> = None;
                match snapshot {
                    ViewState::Ready(Some(view)) => {
                        open_class = render_result(ui, &view, &index);
                    }
                    ViewState::Ready(None) => {
                        ui.label("No result.");
                    }
                    other => render_placeholder(ui, &other),
                }
                if let Some(class_id) = open_class {
                    let matched = match &self.artifact_index {
                        ViewState::Ready(list) => list
                            .iter()
                            .find(|(_, name)| view::source_matches_class(name, &class_id))
                            .map(|(id, name)| (id.to_string(), name.clone())),
                        _ => None,
                    };
                    match matched {
                        Some((id, name)) => self.open_source_tab(&id, &name),
                        None => {
                            self.notice =
                                Some(format!("no available source artifact for {class_id}"));
                        }
                    }
                }
            }
            Page::SourceViewer => {
                let tabs = self.state.tabs.clone();
                let active = self.state.active_tab.clone();
                let mut select: Option<String> = None;
                let mut close: Option<String> = None;
                if !tabs.is_empty() {
                    ui.horizontal(|ui| {
                        for tab in &tabs {
                            let is_active = active.as_deref() == Some(tab.artifact_id.as_str());
                            if ui.selectable_label(is_active, &tab.label).clicked() {
                                select = Some(tab.artifact_id.clone());
                            }
                            if ui.button("×").clicked() {
                                close = Some(tab.artifact_id.clone());
                            }
                            ui.separator();
                        }
                    });
                }
                if let Some(id) = select {
                    self.state.select_tab(&id);
                    self.reset_viewport();
                    self.ensure_tab_loaded(&id);
                }
                if let Some(id) = close {
                    self.tab_content.remove(&id);
                    self.tab_outlines.remove(&id);
                    self.tab_markers.remove(&id);
                    if self.state.close_tab(&id).is_some() {
                        self.reset_viewport();
                    }
                }
                if ui.button("Reload sources of selected task").clicked() {
                    self.load_artifact_index();
                }
                let active = self.state.active_tab.clone();
                match active {
                    None => {
                        ui.label(
                            "No source open. Select a task, then Result Explorer → open source.",
                        );
                    }
                    Some(id) => {
                        let content = self
                            .tab_content
                            .get(&id)
                            .cloned()
                            .unwrap_or(ViewState::Idle);
                        match content {
                            ViewState::Ready(src) => {
                                self.render_source_page(ui, &id, &src);
                            }
                            other => render_placeholder(ui, &other),
                        }
                    }
                }
            }
            Page::Artifacts => {
                if ui.button("Reload").clicked() {
                    self.load_artifacts();
                }
                let mut browse_export = false;
                ui.horizontal(|ui| {
                    ui.label("Export directory:");
                    ui.text_edit_singleline(&mut self.paths.export_dir);
                    if ui.button("Browse…").clicked() {
                        browse_export = true;
                    }
                });
                if browse_export {
                    self.browse(PickTarget::ExportDirectory);
                }
                let snapshot = self.artifacts.clone();
                match snapshot {
                    ViewState::Ready(items) => {
                        let mut view_source: Option<(String, String)> = None;
                        let mut export: Option<(String, String)> = None;
                        for item in items {
                            let id = item.id.clone();
                            let readable = item.readable;
                            let name = item.display_name.clone();
                            let is_source = item.artifact_type == "SourceCode";
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{}  {}  {}  {}",
                                    id, item.artifact_type, item.status, name
                                ));
                                if readable && ui.button("verify").clicked() {
                                    self.verify_artifact(ArtifactId::from(id.as_str()));
                                }
                                if readable && is_source && ui.button("view").clicked() {
                                    view_source = Some((id.clone(), name.clone()));
                                }
                                if readable && ui.button("export").clicked() {
                                    export = Some((id.clone(), name.clone()));
                                }
                            });
                        }
                        if let Some((id, name)) = view_source {
                            self.open_source_tab(&id, &name);
                        }
                        if let Some((id, name)) = export {
                            self.export_one(id, name);
                        }
                    }
                    other => render_placeholder(ui, &other),
                }
                // Verify result for the selected artifact (§5.8).
                let integrity_snapshot = self.integrity.clone();
                match integrity_snapshot {
                    ViewState::Ready(view) => {
                        let tone = if view.valid { "ok" } else { "broken reference" };
                        ui.label(format!(
                            "integrity: {} [{}] {:?}",
                            view.status, tone, view.detail
                        ));
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::Diagnostics => {
                ui.horizontal(|ui| {
                    if ui.button("Reload").clicked() {
                        self.load_diagnostics();
                    }
                    ui.separator();
                    let f = &mut self.state.diag_filters;
                    ui.checkbox(&mut f.fatal, "Fatal");
                    ui.checkbox(&mut f.error, "Error");
                    ui.checkbox(&mut f.warning, "Warning");
                    ui.checkbox(&mut f.info, "Info");
                    ui.checkbox(&mut f.trace, "Trace");
                    ui.label("code~");
                    ui.text_edit_singleline(&mut f.code_query);
                });
                let snapshot = self.diagnostics.clone();
                let mut locate: Option<DiagnosticItem> = None;
                match snapshot {
                    ViewState::Ready(items) => {
                        let filters = self.state.diag_filters.clone();
                        let shown = items
                            .iter()
                            .filter(|d| filters.passes(&d.severity, &d.code))
                            .count();
                        for d in items
                            .iter()
                            .filter(|d| filters.passes(&d.severity, &d.code))
                        {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!("{:>6}", d.severity))
                                        .color(marker_color(&d.severity)),
                                );
                                ui.label(format!("{}  {}", d.code, d.message));
                                if d.class_id.is_some() && ui.button("locate").clicked() {
                                    locate = Some(d.clone());
                                }
                            });
                        }
                        ui.label(format!("showing {shown} of {}", items.len()));
                    }
                    other => render_placeholder(ui, &other),
                }
                if let Some(d) = locate {
                    self.locate_diagnostic(&d);
                }
                let counts_snapshot = self.counts.clone();
                if let ViewState::Ready(counts) = counts_snapshot {
                    // Severity-bucketed counts, colour-coded like the rows
                    // (M6-WF-03 quality summary).
                    ui.horizontal(|ui| {
                        ui.label(format!("total {}", counts.total));
                        if counts.fatal > 0 {
                            ui.label(
                                egui::RichText::new(format!("■fatal {}", counts.fatal))
                                    .color(marker_color("Fatal")),
                            );
                        }
                        if counts.error > 0 {
                            ui.label(
                                egui::RichText::new(format!("■error {}", counts.error))
                                    .color(marker_color("Error")),
                            );
                        }
                        if counts.warning > 0 {
                            ui.label(
                                egui::RichText::new(format!("■warning {}", counts.warning))
                                    .color(marker_color("Warning")),
                            );
                        }
                        if counts.info > 0 {
                            ui.label(format!("■info {}", counts.info));
                        }
                        if counts.trace > 0 {
                            ui.label(format!("■trace {}", counts.trace));
                        }
                    });
                }
            }
            Page::Settings => {
                ui.horizontal(|ui| {
                    ui.label("Theme:");
                    if ui.radio(self.state.theme == Theme::Dark, "Dark").clicked() {
                        self.state.theme = Theme::Dark;
                    }
                    if ui
                        .radio(self.state.theme == Theme::Light, "Light")
                        .clicked()
                    {
                        self.state.theme = Theme::Light;
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Load config").clicked() {
                        self.load_config();
                    }
                    if ui.button("Validate").clicked() {
                        let services = Arc::clone(&self.services);
                        self.spawn(move || Loaded::Validated(view::validate_config(&services)));
                    }
                });
                // Shortcut help, generated from the binding table itself so the
                // panel cannot drift from what the shell actually handles (§10.6).
                ui.group(|ui| {
                    ui.label(format!("Keyboard shortcuts on {}:", self.os()));
                    for action in commands::bound_actions() {
                        ui.horizontal(|ui| {
                            ui.label(commands::shortcut_label(action, self.os()));
                            ui.label(format!("{action:?}"));
                        });
                    }
                });
                let snapshot = self.config.clone();
                match snapshot {
                    ViewState::Ready(cfg) => {
                        ui.label(format!(
                            "log level: {}   console: {}   file: {}",
                            cfg.log_level, cfg.console_enabled, cfg.file_enabled
                        ));
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::Decompile => {
                ui.label(
                    "Pick a .class / .jar / .zip path or directory (or type an absolute path); the task runs on a background worker:",
                );
                ui.label(format!("project: {:?}", self.state.selected_project));
                let mut browse = None;
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.paths.decompile)
                            .hint_text("absolute path, or pick / drop one"),
                    );
                    if ui.button("Browse file…").clicked() {
                        browse = Some(PickTarget::DecompileFile);
                    }
                    if ui.button("Browse folder…").clicked() {
                        browse = Some(PickTarget::DecompileDirectory);
                    }
                });
                if let Some(target) = browse {
                    self.browse(target);
                }
                if ui.button("Submit decompile").clicked() {
                    let submitted = self.paths.decompile.clone();
                    if !submitted.is_empty() {
                        self.submit_decompile(submitted);
                    }
                }
            }
            Page::Dashboard => {
                ui.label(placeholder_for(page));
            }
        }
    }
}

/// Renders the non-ready view states distinctly (§9.3); a failure is never
/// collapsed into an empty view.
fn render_placeholder<T: std::fmt::Debug>(ui: &mut egui::Ui, state: &ViewState<T>) {
    match state {
        ViewState::Idle => {
            ui.label("Not loaded.");
        }
        ViewState::Loading => {
            ui.spinner();
            ui.label("Loading…");
        }
        ViewState::Empty => {
            ui.label("No records.");
        }
        ViewState::Error(message) => {
            ui.colored_label(egui::Color32::RED, message);
        }
        ViewState::Ready(_) => {}
    }
}

fn list_or_empty<T>(items: Vec<T>) -> ViewState<Vec<T>> {
    if items.is_empty() {
        ViewState::Empty
    } else {
        ViewState::Ready(items)
    }
}

/// Renders the result tree and returns the class id whose source the user
/// asked to open (M6-WF-01). Partial/Unsupported/Failed stay separate rows —
/// never averaged, never collapsed (§5.6, DT-010).
fn render_result(
    ui: &mut egui::Ui,
    view: &ResultView,
    index: &ViewState<Vec<(ArtifactId, String)>>,
) -> Option<String> {
    ui.label(format!(
        "status {} · total {} · completed {} · partial {} · unsupported {} · failed {}",
        view.status,
        view.total_classes,
        view.completed_classes,
        view.partial_classes,
        view.unsupported_classes,
        view.failed_classes
    ));
    render_quality_bar(
        ui,
        view.completed_classes,
        view.partial_classes,
        view.unsupported_classes,
        view.failed_classes,
    );
    let mut open = None;
    for class in &view.classes {
        ui.indent(class.id.as_str(), |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{}  [{}]", class.class_id, class.status))
                        .color(status_color(&class.status)),
                );
                ui.label(format!(
                    "methods {} (partial {}, failed {})",
                    class.method_total, class.method_partial, class.method_failed
                ));
                render_quality_bar(
                    ui,
                    class.method_total
                        .saturating_sub(class.method_partial + class.method_failed),
                    class.method_partial,
                    0,
                    class.method_failed,
                );
            });
            let has_source = matches!(
                index,
                ViewState::Ready(list)
                    if list.iter().any(|(_, name)| view::source_matches_class(name, &class.class_id))
            );
            if has_source && ui.button("open source").clicked() {
                open = Some(class.class_id.clone());
            }
        });
    }
    open
}

/// Four-bucket quality bar: Complete / Partial / Unsupported / Failed stay
/// visibly distinct — the plan's “Partial/Unsupported/Failed 状态清晰表达”
/// (M6-WF-03; never averaged, never collapsed).
fn render_quality_bar(
    ui: &mut egui::Ui,
    completed: u64,
    partial: u64,
    unsupported: u64,
    failed: u64,
) {
    ui.horizontal(|ui| {
        if completed > 0 {
            ui.label(
                egui::RichText::new(format!("■complete {completed}"))
                    .color(egui::Color32::from_rgb(96, 180, 100)),
            );
        }
        if partial > 0 {
            ui.label(
                egui::RichText::new(format!("■partial {partial}"))
                    .color(egui::Color32::from_rgb(220, 170, 50)),
            );
        }
        if unsupported > 0 {
            ui.label(
                egui::RichText::new(format!("■unsupported {unsupported}"))
                    .color(egui::Color32::from_rgb(190, 160, 219)),
            );
        }
        if failed > 0 {
            ui.label(
                egui::RichText::new(format!("■failed {failed}"))
                    .color(egui::Color32::from_rgb(244, 71, 71)),
            );
        }
    });
}

/// Result/quality status colour, shared by task and class badges (M6-WF-03).
fn status_color(status: &str) -> egui::Color32 {
    match status {
        "Complete" | "Completed" => egui::Color32::from_rgb(96, 180, 100),
        "Partial" => egui::Color32::from_rgb(220, 170, 50),
        "Unsupported" => egui::Color32::from_rgb(190, 160, 219),
        "Failed" | "Cancelled" => egui::Color32::from_rgb(244, 71, 71),
        _ => egui::Color32::LIGHT_GRAY,
    }
}

/// One pre-computed source row for the paged viewer (M6-WF-02).
struct RenderedRow {
    number: usize,
    spans: Vec<Span>,
    hit: bool,
    marker: Option<SourceMarker>,
}

/// Token-kind → color mapping, tuned for both themes via alpha (M6-WF-02).
fn span_color(kind: TokenKind, base: egui::Color32) -> egui::Color32 {
    match kind {
        TokenKind::Keyword => egui::Color32::from_rgb(86, 156, 214),
        TokenKind::Type => egui::Color32::from_rgb(78, 201, 176),
        TokenKind::Annotation => egui::Color32::from_rgb(190, 160, 219),
        TokenKind::String | TokenKind::Char => egui::Color32::from_rgb(206, 145, 120),
        TokenKind::Number => egui::Color32::from_rgb(181, 206, 168),
        TokenKind::Comment => egui::Color32::from_rgb(106, 153, 85),
        TokenKind::Normal => base,
    }
}

fn marker_color(severity: &str) -> egui::Color32 {
    match severity {
        "Fatal" | "fatal" | "Error" | "error" => egui::Color32::from_rgb(244, 71, 71),
        "Warning" | "warning" => egui::Color32::from_rgb(220, 170, 50),
        "uncertain" => egui::Color32::from_rgb(190, 160, 219),
        _ => egui::Color32::from_rgb(96, 160, 220),
    }
}

/// Class/method/field outline panel above the source text (M6-WF-01, the
/// Class Explorer view over a loaded source tab).
fn render_outline(ui: &mut egui::Ui, rows: &[ClassOutline]) {
    ui.group(|ui| {
        ui.label("Structure:");
        if rows.is_empty() {
            ui.label("no types detected in this source");
            return;
        }
        for class in rows {
            let qualified = if class.package.is_empty() {
                class.name.clone()
            } else {
                format!("{}.{}", class.package, class.name)
            };
            ui.label(format!(
                "{} {} (line {})",
                class.kind, qualified, class.line
            ));
            for field in &class.fields {
                ui.label(format!("    field  {}  (line {})", field.name, field.line));
            }
            for method in &class.methods {
                ui.label(format!(
                    "    method {}  (line {})",
                    method.name, method.line
                ));
            }
        }
    });
}

fn progress_line(progress: &classveil_application::dto::TaskProgress) -> String {
    match (progress.completed_units, progress.total_units) {
        (Some(c), Some(t)) => format!("{c}/{t}"),
        _ => progress
            .current_stage
            .clone()
            .unwrap_or_else(|| "unknown".into()),
    }
}

fn placeholder_for(page: Page) -> &'static str {
    match page {
        Page::Dashboard => "Recent projects and tasks, live counts (see other pages).",
        _ => "",
    }
}
