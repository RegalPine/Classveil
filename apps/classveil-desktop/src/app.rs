//! The egui/eframe application shell (JRX-M5-WF-110 §4, §12.1).
//!
//! This module is the workbench *shell* — the toolbar, the navigation rail, the
//! status rail and the message plumbing — and one of the three modules that form
//! the crate's render surface, with [`crate::widgets`] (component primitives) and
//! [`crate::pages`] (page bodies); the narrow font-chain exception is
//! [`crate::fonts`]. It is a thin projection:
//! it renders [`crate::view`] models and folds [`crate::message`] events into
//! [`crate::state`]. No business rule, no persistence access and no long work
//! happen here — every query runs on a background executor and every decompile
//! runs on the [`crate::runtime`] worker, so the UI thread never blocks
//! (§7.1, §13.3, DT-018). Rendering itself is not unit-tested (headless CI has
//! no display); the tested surface is `view`/`runtime`/`state`/`bootstrap` plus
//! the decision layers this shell projects: `commands`, `fonts`, `filedialog`
//! (DT-027, DT-028).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use classveil_application::common::{ArtifactId, InputId, ProjectId, TaskId};
use classveil_application::dto::DecompileOptions;
use classveil_infrastructure::ApplicationContext;

use crate::commands::{self, Action, Key as ShortcutKey};
use crate::filedialog::{self, PickOutcome};
use crate::fonts::{self, Installed};
use crate::message::DesktopMessage;
use crate::outline::{self, ClassOutline};
use crate::runtime::{DecompileSpec, TaskRunner, detect_input_source};
use crate::state::{DesktopState, Page, PathFields, PathSlot, PickTarget, ViewState};
use crate::style::{self, Palette, Tone};
use crate::view::{
    self, ArtifactItem, ConfigView, CountsView, DiagnosticItem, InputItem, InputScanView,
    IntegrityView, ProjectItem, ResultView, SourceMarker, SourceView, TaskItem, ViewResult,
};
use crate::widgets::{self, Mark};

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
///
/// The fields are `pub(crate)` rather than private because the *render surface*
/// is split across three modules: this shell, [`crate::widgets`] (the component
/// primitives) and [`crate::pages`] (the prototype's page bodies). Page
/// rendering lives outside this file so the shell stays a readable description
/// of the workbench geometry; the fields are still invisible to every other
/// crate, so nothing outside the presentation layer can reach them.
pub struct ClassveilApp {
    pub(crate) context: Arc<ApplicationContext>,
    pub(crate) services: Arc<classveil_application::assembly::ApplicationServices>,
    pub(crate) state: DesktopState,
    pub(crate) runner: TaskRunner,
    pub(crate) message_rx: Receiver<DesktopMessage>,
    pub(crate) loaded_rx: Receiver<Loaded>,
    pub(crate) jobs_tx: Sender<Job>,
    pub(crate) _loader: std::thread::JoinHandle<()>,
    // Per-page view state (§6.2). Kept as explicit states, never parallel bools.
    pub(crate) projects: ViewState<Vec<ProjectItem>>,
    pub(crate) inputs: ViewState<Vec<InputItem>>,
    pub(crate) scan: ViewState<InputScanView>,
    pub(crate) tasks: ViewState<Vec<TaskItem>>,
    pub(crate) result: ViewState<Option<ResultView>>,
    pub(crate) artifact_index: ViewState<Vec<(ArtifactId, String)>>,
    /// Per-tab source content and the outline derived from it (M6-WF-01).
    pub(crate) tab_content: HashMap<String, ViewState<SourceView>>,
    pub(crate) tab_outlines: HashMap<String, Vec<ClassOutline>>,
    /// Per-tab inline markers (M6-WF-02 uncertainty + fidelity bands).
    pub(crate) tab_markers: HashMap<String, Vec<SourceMarker>>,
    /// Paged source viewport state (M6-WF-02).
    pub(crate) first_row: usize,
    pub(crate) search: String,
    pub(crate) search_applied: String,
    pub(crate) search_hits: Vec<usize>,
    pub(crate) search_pos: usize,
    pub(crate) artifacts: ViewState<Vec<ArtifactItem>>,
    pub(crate) diagnostics: ViewState<Vec<DiagnosticItem>>,
    pub(crate) counts: ViewState<CountsView>,
    pub(crate) config: ViewState<ConfigView>,
    pub(crate) integrity: ViewState<IntegrityView>,
    pub(crate) notice: Option<String>,
    /// The four path fields the pages expose, held together so a dialog or a
    /// drag & drop can be routed through `PickTarget` instead of ad-hoc writes
    /// (M6 desktop UX).
    pub(crate) paths: PathFields,
    /// The Decompile wizard's option step. These are the real
    /// [`DecompileOptions`] the submission carries, so the wizard can never show
    /// a control that changes nothing (§5.4).
    pub(crate) options: DecompileOptions,
    /// One-shot request to move the keyboard into the find box (⌘F, §10.6).
    pub(crate) focus_find: bool,
    /// What the font fallback decided on the first frame, verbatim (§10.5).
    pub(crate) font_report: Option<String>,
    /// The pixels-per-point the backend reports, shown in the status bar so DPI
    /// scaling is *observable* instead of assumed (§10.4).
    pub(crate) scale: f32,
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

        let mut app = Self {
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
            options: DecompileOptions::default(),
            focus_find: false,
            font_report: None,
            scale: 1.0,
        };
        // Guarantee an owning project from launch: a decompile registers its
        // input against `project_id()`, and `register_input` rejects an unknown
        // project (§6.5). Loading the list here lets `apply_loaded` select the
        // most recent project or create the default one, so "pick a file →
        // decompile" never fails on a missing workspace.
        app.reload_projects();
        app
    }

    /// The resolved data root for the title bar (§4.1).
    pub fn data_root(&self) -> String {
        self.context.paths.root.display().to_string()
    }

    pub(crate) fn project_id(&self) -> ProjectId {
        ProjectId::from(
            self.state
                .selected_project
                .as_deref()
                .unwrap_or(DEFAULT_PROJECT),
        )
    }

    pub(crate) fn task_id(&self) -> Option<TaskId> {
        self.state.selected_task.as_deref().map(TaskId::from)
    }

    /// Enqueues a query so it runs off the UI thread (§7.1).
    pub(crate) fn spawn<F>(&self, job: F)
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
                    // Single screen: once the task is terminal, load the class
                    // index so the browser pane lists the generated sources
                    // (§5.6). A partial/failed task still lists what exists.
                    self.load_artifact_index();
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
                // A decompile needs an owning project, so the shell guarantees
                // one is selected: reuse the most recent project, or create the
                // default the first time the workspace is empty (§5.4). Guarded
                // by `is_none` so a deliberate user choice is never overridden.
                if self.state.selected_project.is_none() {
                    match items.first() {
                        Some(first) => self.state.selected_project = Some(first.id.clone()),
                        None => self.ensure_default_project(),
                    }
                }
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
                // Focus the first source automatically so "open a file → read
                // source" needs no extra click once the decompile finishes.
                if self.state.tabs.is_empty()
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
    pub(crate) fn browse(&mut self, target: PickTarget) {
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
            // A drop is an intent to decompile that input: the last dropped path
            // wins and is submitted straight away — no project, task or input
            // screen stands in between (single-screen flow).
            let stored = self.paths.set(PathSlot::Decompile, &path);
            self.submit_decompile(stored);
        }
    }

    // --- keyboard shortcuts & font fallback (M6-WF-06, TECH-019 §10.4-§10.6) ---

    /// The host platform, for the shortcut labels and the font candidate list.
    /// `std::env::consts::OS` is the only platform name these tables are keyed
    /// by; nothing else about the host is assumed (§10.5).
    pub(crate) fn os(&self) -> &'static str {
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
    pub(crate) fn apply_action(
        &mut self,
        ctx: &egui::Context,
        action: Action,
        pasted: Option<String>,
    ) {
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

    pub(crate) fn reload_projects(&mut self) {
        self.projects = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Projects(view::present_projects(&services, 100)));
    }

    pub(crate) fn reload_tasks(&mut self) {
        self.tasks = ViewState::Loading;
        let services = Arc::clone(&self.services);
        let project_id = self.project_id();
        self.spawn(move || Loaded::Tasks(view::present_tasks(&services, &project_id, 100)));
    }

    pub(crate) fn load_result(&mut self) {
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
    pub(crate) fn load_artifact_index(&mut self) {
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
    pub(crate) fn open_source_tab(&mut self, artifact_id: &str, label: &str) {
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

    pub(crate) fn ensure_tab_loaded(&mut self, artifact_id: &str) {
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
    pub(crate) fn reset_viewport(&mut self) {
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
    pub(crate) fn advance_search(&mut self, text: &str, forward: bool) -> Option<usize> {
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

    /// Lands a pending locate once its outline is available; an unresolvable
    /// anchor is reported, never guessed at (M6-WF-03).
    pub(crate) fn consume_pending_jump(&mut self) {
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

    pub(crate) fn reload_inputs(&mut self) {
        self.inputs = ViewState::Loading;
        let services = Arc::clone(&self.services);
        let project_id = self.project_id();
        self.spawn(move || Loaded::Inputs(view::present_inputs(&services, &project_id, 100)));
    }

    /// Creates the default project the first time the app runs against an empty
    /// workspace, so "pick a file → decompile" never fails on a missing owning
    /// project (§5.4). `Loaded::Created` then selects it and re-reads the list.
    fn ensure_default_project(&mut self) {
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            Loaded::Created(view::create_project(
                &services,
                DEFAULT_PROJECT.to_string(),
                Some("Classveil 桌面默认项目".to_string()),
                None,
            ))
        });
    }

    pub(crate) fn cancel_one(&mut self, task_id: String) {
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

    pub(crate) fn export_one(&mut self, artifact_id: String, display_name: String) {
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

    pub(crate) fn submit_decompile(&mut self, source_path: String) {
        let spec = DecompileSpec {
            project_id: self.project_id().to_string(),
            source: detect_input_source(Path::new(&source_path)),
            options: self.options,
        };
        self.runner.submit_decompile(spec);
    }

    /// The single-screen entry point: pick a class / jar / war / zip / directory
    /// and decompile it immediately. The owning project and the input
    /// registration stay behind the submission (`TaskRunner::drive`), so the
    /// user never sees a project, task or input concept.
    pub(crate) fn open_and_decompile(&mut self, target: PickTarget) {
        self.browse(target);
        let raw = self.paths.decompile.trim().to_string();
        if raw.is_empty() {
            return; // dialog cancelled: nothing to submit
        }
        self.submit_decompile(raw);
    }

    pub(crate) fn load_diagnostics(&mut self) {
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

    pub(crate) fn load_config(&mut self) {
        self.config = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Config(view::present_config(&services)));
    }

    pub(crate) fn load_artifacts(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.artifacts = ViewState::Error("no task selected".into());
            return;
        };
        self.artifacts = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::Artifacts(view::present_artifacts(&services, &task_id)));
    }

    /// Loads a page's data when it becomes active, off the UI thread (§6.3).
    pub(crate) fn on_enter(&mut self, page: Page) {
        match page {
            Page::Projects => self.reload_projects(),
            Page::Inputs => self.reload_inputs(),
            Page::Tasks => self.reload_tasks(),
            Page::Settings => self.load_config(),
            Page::Results => self.load_result(),
            Page::SourceViewer => self.load_artifact_index(),
            Page::Artifacts => self.load_artifacts(),
            Page::Diagnostics => self.load_diagnostics(),
            // The Dashboard states that every number comes from a live
            // Application Services query, so entering it re-reads the two lists
            // its cards and rail are derived from. Artifact and diagnostic
            // totals need a selected task, which the Dashboard must not assume —
            // those cells stay empty markers until a page reports them (§7.4).
            Page::Dashboard => {
                self.reload_projects();
                self.reload_tasks();
            }
            // The wizard's first step picks a project, so it needs the list.
            Page::Decompile => self.reload_projects(),
        }
    }

    // ---------------------------------------------------------------- shell

    /// The palette this frame paints with. Every surface asks for it instead of
    /// holding a colour, so one `Theme` switch re-skins the whole workbench
    /// (§14.1) and the same page code renders under both palettes.
    #[must_use]
    pub(crate) fn palette(&self) -> &'static Palette {
        style::palette(self.state.theme)
    }

    /// The lifecycle label the status rail and the sidebar's AppContext row
    /// report. It is read from the shared context, never inferred (§6.3).
    #[must_use]
    pub(crate) fn lifecycle_label(&self) -> String {
        format!("{:?}", self.context.lifecycle.state())
    }

    /// The 44px main toolbar: identity, the current context and the actions that
    /// belong to no single page. The prototype's `Help` icon is deliberately
    /// absent — the Desktop has no help target to open, and a control that
    /// nothing backs is a false affordance (§12.2).
    fn render_toolbar(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        let p = self.palette();
        let root = self.data_root();
        let mut open_file = false;
        let mut open_dir = false;
        ui.horizontal(|ui| {
            widgets::logomark(ui, p, Mark::Code);
            ui.label(widgets::title(p, "Classveil"));
            ui.label(widgets::faint(p, "Java 反编译器"));
            ui.separator();
            if widgets::button_mark(
                ui,
                p,
                widgets::ButtonKind::Primary,
                Mark::Folder,
                "打开文件…",
            )
            .clicked()
            {
                open_file = true;
            }
            if widgets::button_mark(
                ui,
                p,
                widgets::ButtonKind::Outlined,
                Mark::Inbox,
                "打开目录…",
            )
            .clicked()
            {
                open_dir = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::chip(ui, p, p.container_lowest, |ui| {
                    widgets::mark(ui, Mark::Folder, widgets::MARK_SM, style::color(p.primary));
                    ui.label(widgets::mono(p, widgets::fit_text(&root, 44)))
                        .on_hover_text(root.clone());
                });
            });
        });
        if open_file {
            self.open_and_decompile(PickTarget::DecompileFile);
        }
        if open_dir {
            self.open_and_decompile(PickTarget::DecompileDirectory);
        }
    }

    /// The 28px status rail. Left: the lifecycle dot, the busy marker and the
    /// current notice. Right: the platform facts the cross-platform checklist
    /// has to make visible — the verified font chain and the reported scale —
    /// because both are measured, never assumed (§10.4, §10.5).
    fn render_statusbar(&self, ui: &mut egui::Ui) {
        let p = self.palette();
        let lifecycle = self.lifecycle_label();
        ui.horizontal(|ui| {
            widgets::dot_status(ui, p, style::tone_for_status(&lifecycle), &lifecycle);
            if self.state.busy {
                widgets::vsep(ui, p);
                widgets::dot_status(ui, p, Tone::Info, "反编译中");
            }
            if let Some(notice) = &self.notice {
                widgets::vsep(ui, p);
                ui.label(widgets::muted(p, notice.clone()));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(widgets::mono_muted(p, format!("{:.2}px/pt", self.scale)));
                if let Some(report) = &self.font_report {
                    ui.label(widgets::mono_muted(p, report.clone()));
                }
            });
        });
    }
}

impl eframe::App for ClassveilApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // The design system is applied at the *head* of the frame: panels read
        // `Visuals` as they are built, so a theme switch lands on this frame
        // instead of the one after it.
        style::apply(ctx, self.state.theme);
        self.ensure_fonts(ctx);
        self.scale = ctx.pixels_per_point();
        self.consume_messages();
        self.consume_loaded();
        self.consume_drops(ctx);
        self.consume_shortcuts(ctx);

        let p = self.palette();
        let surface = style::color(p.surface);
        let hairline = style::hairline(p);
        // Panels keep the prototype's exact geometry: 44px toolbar, 216px rail,
        // 28px status rail. `resizable(false)` is what makes those numbers
        // guarantees rather than defaults (design system `layout` block).
        egui::TopBottomPanel::top("toolbar")
            .exact_height(style::layout::TOOLBAR)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(style::color(p.container_low))
                    .stroke(hairline)
                    .inner_margin(egui::Margin::symmetric(
                        style::space::LG as i8,
                        style::space::SM as i8,
                    )),
            )
            .show(ctx, |ui| self.render_toolbar(ui, ctx));

        egui::TopBottomPanel::bottom("status")
            .exact_height(style::layout::STATUS)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(style::color(p.container_low))
                    .stroke(hairline)
                    .inner_margin(egui::Margin::symmetric(
                        style::space::LG as i8,
                        (style::space::SM - 4.0) as i8,
                    )),
            )
            .show(ctx, |ui| self.render_statusbar(ui));

        // One screen, no navigation rail: Classveil is a decompiler, not a
        // project workbench. The single body opens an input, runs the engine in
        // the background and browses the generated Java source.
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(surface)
                    .inner_margin(style::space::SECTION),
            )
            .show(ctx, |ui| self.render_decompiler(ui));

        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

fn list_or_empty<T>(items: Vec<T>) -> ViewState<Vec<T>> {
    if items.is_empty() {
        ViewState::Empty
    } else {
        ViewState::Ready(items)
    }
}
