//! The egui/eframe application shell (JRX-M5-WF-110 §4, §12.1).
//!
//! This is the **only** module that depends on egui. It is a thin projection:
//! it renders [`crate::view`] models and folds [`crate::message`] events into
//! [`crate::state`]. No business rule, no persistence access and no long work
//! happen here — every query runs on a background executor and every decompile
//! runs on the [`crate::runtime`] worker, so the UI thread never blocks
//! (§7.1, §13.3, DT-018). Rendering itself is not unit-tested (headless CI has
//! no display); the tested surface is `view`/`runtime`/`state`/`bootstrap`.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use classveil_application::common::{ArtifactId, ProjectId, TaskId};
use classveil_application::dto::{DecompileOptions, InputSource};
use classveil_infrastructure::ApplicationContext;

use crate::message::DesktopMessage;
use crate::runtime::{DecompileSpec, TaskRunner};
use crate::state::{DesktopState, Page, ViewState};
use crate::view::{
    self, ArtifactItem, ClassView, ConfigView, CountsView, DiagnosticItem, IntegrityView,
    ProjectItem, ResultView, SourceView, TaskItem, ViewError, ViewResult,
};

/// The application context id used when none is selected yet (§4.3). The UI
/// only ever passes identifiers through the services, never paths.
const DEFAULT_PROJECT: &str = "desktop";

/// A background query job: runs off the UI thread and returns a typed result.
pub type Job = Box<dyn FnOnce() -> Loaded + Send>;

/// What a background query resolved to, matched back onto a page's view state.
#[derive(Debug)]
pub enum Loaded {
    Projects(ViewResult<Vec<ProjectItem>>),
    Tasks(ViewResult<Vec<TaskItem>>),
    Result(ViewResult<Option<ResultView>>),
    Source(ViewResult<SourceView>),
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
    tasks: ViewState<Vec<TaskItem>>,
    result: ViewState<Option<ResultView>>,
    source: ViewState<SourceView>,
    artifacts: ViewState<Vec<ArtifactItem>>,
    diagnostics: ViewState<Vec<DiagnosticItem>>,
    counts: ViewState<CountsView>,
    config: ViewState<ConfigView>,
    integrity: ViewState<IntegrityView>,
    notice: Option<String>,
    decompile_path: String,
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
            tasks: ViewState::Idle,
            result: ViewState::Idle,
            source: ViewState::Idle,
            artifacts: ViewState::Idle,
            diagnostics: ViewState::Idle,
            counts: ViewState::Idle,
            config: ViewState::Idle,
            integrity: ViewState::Idle,
            notice: None,
            decompile_path: String::new(),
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
            Loaded::Tasks(Ok(items)) => {
                self.tasks = list_or_empty(items);
            }
            Loaded::Tasks(Err(e)) => self.tasks = ViewState::Error(e.display()),
            Loaded::Result(Ok(Some(view))) => self.result = ViewState::Ready(Some(view)),
            Loaded::Result(Ok(None)) => self.result = ViewState::Empty,
            Loaded::Result(Err(e)) => self.result = ViewState::Error(e.display()),
            Loaded::Source(Ok(view)) => self.source = ViewState::Ready(view),
            Loaded::Source(Err(e)) => self.source = ViewState::Error(e.display()),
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
    }

    fn load_source(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.source = ViewState::Error("no task selected".into());
            return;
        };
        self.source = ViewState::Loading;
        let services = Arc::clone(&self.services);
        self.spawn(
            move || match view::find_source_artifact(&services, &task_id) {
                Ok(Some(id)) => Loaded::Source(view::present_source(&services, &id)),
                Ok(None) => Loaded::Source(Err(ViewError::new(
                    "CV-APP-NOT-001",
                    "no source artifact for this task",
                ))),
                Err(e) => Loaded::Source(Err(e)),
            },
        );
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

    fn load_diagnostics(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.diagnostics = ViewState::Error("no task selected".into());
            return;
        };
        self.diagnostics = ViewState::Loading;
        self.counts = ViewState::Loading;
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

    fn submit_decompile(&mut self, source_path: String) {
        let spec = DecompileSpec {
            project_id: self.project_id().to_string(),
            source: InputSource::ClassFile(std::path::PathBuf::from(source_path)),
            options: DecompileOptions::default(),
        };
        self.runner.submit_decompile(spec);
    }

    /// Loads a page's data when it becomes active, off the UI thread (§6.3).
    fn on_enter(&mut self, page: Page) {
        match page {
            Page::Projects => self.reload_projects(),
            Page::Tasks => self.reload_tasks(),
            Page::Settings => self.load_config(),
            Page::Results => self.load_result(),
            Page::SourceViewer => self.load_source(),
            Page::Artifacts => self.load_artifacts(),
            Page::Diagnostics => self.load_diagnostics(),
            Page::Dashboard | Page::Inputs | Page::Decompile => {}
        }
    }

    fn status_text(&self) -> String {
        let lifecycle = format!("{:?}", self.context.lifecycle.state());
        if self.state.busy {
            format!(
                "{lifecycle} · busy · {}",
                self.notice.clone().unwrap_or_default()
            )
        } else {
            match &self.notice {
                Some(n) => format!("{lifecycle} · {n}"),
                None => lifecycle,
            }
        }
    }
}

impl eframe::App for ClassveilApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.consume_messages();
        self.consume_loaded();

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
                if ui.button("Reload").clicked() {
                    self.reload_projects();
                }
                let snapshot = self.projects.clone();
                match snapshot {
                    ViewState::Ready(items) => {
                        for item in items {
                            let selected =
                                self.state.selected_project.as_deref() == Some(item.id.as_str());
                            if ui
                                .selectable_label(selected, format!("{} — {}", item.id, item.name))
                                .clicked()
                            {
                                self.state.selected_project = Some(item.id.clone());
                            }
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
                        for item in items {
                            let selected =
                                self.state.selected_task.as_deref() == Some(item.id.as_str());
                            let label = format!(
                                "{}  {:?}  {}",
                                item.id,
                                item.status,
                                progress_line(&item.progress)
                            );
                            if ui.selectable_label(selected, label).clicked() {
                                self.state.selected_task = Some(item.id.clone());
                            }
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
                match snapshot {
                    ViewState::Ready(Some(view)) => render_result(ui, &view),
                    ViewState::Ready(None) => {
                        ui.label("No result.");
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::SourceViewer => {
                if ui.button("Load source").clicked() {
                    self.load_source();
                }
                let snapshot = self.source.clone();
                match snapshot {
                    ViewState::Ready(src) => {
                        ui.label(format!("{} ({} lines)", src.display_name, src.line_count));
                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.monospace(&src.text);
                        });
                    }
                    other => render_placeholder(ui, &other),
                }
            }
            Page::Artifacts => {
                if ui.button("Reload").clicked() {
                    self.load_artifacts();
                }
                let snapshot = self.artifacts.clone();
                match snapshot {
                    ViewState::Ready(items) => {
                        for item in items {
                            let id = item.id.clone();
                            let readable = item.readable;
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{}  {}  {}  {}",
                                    id, item.artifact_type, item.status, item.display_name
                                ));
                            });
                            if readable && ui.button(format!("verify {id}")).clicked() {
                                self.verify_artifact(ArtifactId::from(id.as_str()));
                            }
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
                if ui.button("Reload").clicked() {
                    self.load_diagnostics();
                }
                let snapshot = self.diagnostics.clone();
                match snapshot {
                    ViewState::Ready(items) => {
                        for d in items {
                            ui.label(format!("[{}] {} {}", d.severity, d.code, d.message));
                        }
                    }
                    other => render_placeholder(ui, &other),
                }
                let counts_snapshot = self.counts.clone();
                if let ViewState::Ready(counts) = counts_snapshot {
                    ui.label(format!(
                        "counts: total {} fatal {} error {} warning {} info {} trace {}",
                        counts.total,
                        counts.fatal,
                        counts.error,
                        counts.warning,
                        counts.info,
                        counts.trace
                    ));
                }
            }
            Page::Settings => {
                ui.horizontal(|ui| {
                    if ui.button("Load config").clicked() {
                        self.load_config();
                    }
                    if ui.button("Validate").clicked() {
                        let services = Arc::clone(&self.services);
                        self.spawn(move || Loaded::Validated(view::validate_config(&services)));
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
                ui.label("Enter an absolute .class path; the task runs on a background worker:");
                ui.label(format!("project: {:?}", self.state.selected_project));
                let mut path = self.decompile_path.clone();
                ui.text_edit_singleline(&mut path);
                self.decompile_path = path;
                if ui.button("Submit decompile").clicked() {
                    let submitted = self.decompile_path.clone();
                    if !submitted.is_empty() {
                        self.submit_decompile(submitted);
                    }
                }
            }
            Page::Inputs | Page::Dashboard => {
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

fn render_result(ui: &mut egui::Ui, view: &ResultView) {
    ui.label(format!(
        "status {} · total {} · completed {} · partial {} · unsupported {} · failed {}",
        view.status,
        view.total_classes,
        view.completed_classes,
        view.partial_classes,
        view.unsupported_classes,
        view.failed_classes
    ));
    for class in &view.classes {
        render_class(ui, class);
    }
}

fn render_class(ui: &mut egui::Ui, class: &ClassView) {
    ui.indent(class.id.as_str(), |ui| {
        ui.label(format!(
            "{}  [{}]  methods {} (partial {}, failed {})",
            class.class_id,
            class.status,
            class.method_total,
            class.method_partial,
            class.method_failed
        ));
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
        Page::Inputs => "Select a project, then register an input (scanner-backed).",
        Page::Dashboard => "Recent projects and tasks, live counts (see other pages).",
        _ => "",
    }
}
