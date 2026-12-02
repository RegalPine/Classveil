//! The gpui application shell (JRX-M5-WF-110 §4, §12.1).
//!
//! This module is the workbench *shell* — the VS Code title bar, the activity
//! rail, the status rail, the layout decisions that tie them to the editor column
//! and the message plumbing — and one of the four modules that form the crate's
//! render surface, with [`crate::widgets`] (component primitives), [`crate::pages`]
//! (the screen body) and [`crate::input`] (the text field gpui 0.2.2 does not
//! ship). It is a thin projection: it renders [`crate::view`] models and folds
//! [`crate::message`] events into [`crate::state`]. No business rule, no
//! persistence access and no long work happen here — every query runs on a
//! background loader thread and every decompile on the [`crate::runtime`]
//! worker, so the UI thread never blocks (§7.1, §13.3, DT-018). gpui exposes no
//! list of draw commands to assert on, so what the headless tests cover is the
//! render *decision* ([`Workbench::body_plan`], [`Workbench::layout_plan`],
//! [`Workbench::tab_bar_model`], [`Workbench::breadcrumb`],
//! [`Workbench::panel_plan`]), the decision layers this shell projects
//! (`commands`, `fonts`, `filedialog` — DT-027, DT-028) and, through
//! `#[gpui::test]`, one real first frame (`tests/gpui_smoke.rs`).
//!
//! The shell is a gpui *view*: [`Render`] replaces `eframe::App::update`, and
//! there is no periodic repaint behind it. A frame happens when
//! [`Context::notify`] or [`Window::refresh`] says so — a message arriving on
//! either channel, a press, a keystroke. Idle costs nothing, which is the whole
//! point of the migration.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::sync::mpsc::channel;

use classveil_application::common::{ArtifactId, InputId, ProjectId, TaskId};
use classveil_application::dto::DecompileOptions;
use classveil_infrastructure::ApplicationContext;
use futures::StreamExt;
use futures::channel::mpsc::UnboundedSender;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, FileDropEvent, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, TextRun, UniformListScrollHandle, Window, div, px,
};

use crate::commands::{self, Action as Command};
use crate::filedialog::{self, PickOutcome};
use crate::fonts::Installed;
use crate::highlight::LineState;
use crate::input::TextInput;
use crate::menu::{self, Menu};
use crate::message::DesktopMessage;
use crate::outline::{self, ClassOutline};
use crate::runtime::{DecompileSpec, TaskRunner, detect_input_source};
use crate::selection::{Anchor, Selection};
use crate::state::{BottomTab, DesktopState, Page, PathFields, PathSlot, PickTarget, ViewState};
use crate::style::{self, Palette, Tone, layout, space, text};
use crate::view::{
    self, ArtifactItem, ConfigView, CountsView, DiagnosticItem, InputItem, InputScanView,
    IntegrityView, PackageClaim, ProjectItem, ResultView, SourceMarker, SourceView, TaskExport,
    TaskItem, ViewResult,
};
use crate::widgets::theme::{self, pt};
use crate::widgets::{self, Mark};

/// The application context id used when none is selected yet (§4.3). The UI
/// only ever passes identifiers through the services, never paths.
const DEFAULT_PROJECT: &str = "desktop";

/// Rows one viewport step moves by (M6-WF-02 render budget). The source list is
/// virtualised, so this is no longer how many rows are *painted* — it is the
/// width of the `行 N–M / 总行` readout the status rail carries.
pub const SOURCE_PAGE_ROWS: usize = 150;

/// The editor tab's context menu, while it is open.
///
/// The tab is named by id rather than by slot: the strip can gain, lose or
/// reorder a tab between the right-click and the frame that draws the menu, and
/// a row that acted on "whatever is in slot 3" would close a file the reader
/// never pointed at (§9.3). `at` is the window point the press carried, which is
/// all a context menu has to anchor to — gpui 0.2.2 gives a paint-time caller no
/// way to read a sibling's bounds (see [`crate::app::menu_left`]).
pub(crate) struct TabMenu {
    pub artifact: String,
    pub at: Point<Pixels>,
}

/// The fixed height of one source row. `uniform_list` requires every item to be
/// the same height, so the number is a contract rather than an estimate — and it
/// is the editor metric from `style::layout`, not a per-frame measurement.
pub const SOURCE_ROW: Pixels = px(layout::SOURCE_ROW);

/// How many lines a locate leaves above the line it landed on, so the reader sees
/// the declaration in its surroundings instead of glued to the pane's top edge.
/// The viewport is roughly [`layout::SOURCE_ROW`]s tall, not [`SOURCE_PAGE_ROWS`]
/// of them, which is why the context is counted in lines and kept small.
pub const LOCATE_CONTEXT: usize = 3;

/// The line index a locate puts at the top of the viewport.
///
/// `total` is the focused file's line count, or `0` when the file is still on a
/// worker and nothing is known about it. A target past the end of a file that *is*
/// known — a stale outline line, or a jump to `L9999` — is pulled back to the last
/// line that exists rather than scrolled to anyway, because the band would then
/// mark a row nobody can reach (§9.3).
#[must_use]
fn locate_top(line: usize, total: usize) -> usize {
    let top = line.saturating_sub(1 + LOCATE_CONTEXT);
    if total == 0 { top } else { top.min(total - 1) }
}

/// A background query job: runs off the UI thread and returns a typed result.
pub type Job = Box<dyn FnOnce() -> Loaded + Send>;

/// Whether the explorer has asked the source files where they live, and what came
/// back (§9.3).
///
/// Kept apart from [`Workbench::source_packages`] because "no file declared a
/// package" and "no one has asked yet" have to stay distinguishable: the first is a
/// fact about the jar and the second is a fact about this shell.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum PackageScan {
    #[default]
    Idle,
    Reading,
    Ready,
    Failed(String),
}

/// What the index answers about the class a widened submission was started from.
///
/// Four answers because the flow has four situations, and collapsing them would make
/// a shell either open the wrong file or wait forever for a read that already failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OriginHit {
    /// Nothing was widened, so there is nothing to reveal.
    None,
    /// The clicked class's source: this is the file to open.
    One(ArtifactId, String),
    /// The evidence needed to answer has not arrived yet — the index is still on a
    /// worker, or the package read that separates two same-named files is.
    Waiting,
    /// No artifact answers to that class, or two do and nothing separates them.
    Absent,
}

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
    /// A source read on behalf of the explorer tree, which needs a file's types
    /// without the editor having to show that file.
    Outline(String, ViewResult<SourceView>),
    /// What each source file of a task declared as its own package, keyed by the
    /// task it was read for so a switch mid-scan cannot file one jar's folders onto
    /// another.
    Packages(String, ViewResult<Vec<(ArtifactId, PackageClaim)>>),
    Artifacts(ViewResult<Vec<ArtifactItem>>),
    Diagnostics(ViewResult<Vec<DiagnosticItem>>),
    Counts(ViewResult<CountsView>),
    Config(ViewResult<ConfigView>),
    Integrity(ViewResult<IntegrityView>),
    Exported(ViewResult<u64>),
    /// A whole task written out under the package directories its sources declare.
    TaskExport(ViewResult<TaskExport>),
    Validated(ViewResult<()>),
    /// The result of a native dialog that ran off the UI thread, so the window
    /// keeps painting while the panel is up (§7.1).
    Picked(PickTarget, PickOutcome),
}

/// Which of the three states the single screen is in, and what the loaded one
/// would paint.
///
/// gpui exposes no observable list of draw commands the way egui's
/// `FullOutput::shapes` did, so the headless test asserts one level *up*: the
/// decision the body takes, not the pixels it produces. Keeping it a pure
/// function of shell state is what makes that possible (§9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BodyPlan {
    /// Nothing is browsable: the open prompt, plus the index error when there is
    /// one (a finished task with no readable source is reported, not hidden).
    Idle { error: bool },
    /// A decompile is in flight: the progress card, echoing the real notice only.
    Running { notice: Option<String> },
    /// Sources are browsable: the class list plus the focused source pane.
    Loaded {
        /// How many classes the artifact index reports.
        classes: usize,
        /// The focused tab, when one is open.
        selected: Option<String>,
        /// How many source rows the viewport covers.
        rows: usize,
    },
}

/// What the bottom panel would show, as data (§9.3).
///
/// Same shape of contract as [`BodyPlan`]: the panel's five appearances stay
/// distinguishable and a failed load is *never* folded into an empty list, which
/// is the one way a diagnostics panel can lie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelPlan {
    /// No panel tab is pressed, so the panel is collapsed.
    Hidden,
    /// A diagnostics load is in flight.
    Loading,
    /// The panel is open and has nothing to report.
    Empty,
    /// Findings are on screen, with the two counts a reader triages them by.
    Ready {
        /// Rows the panel paints.
        rows: usize,
        /// Rows whose severity maps to the error role.
        errors: usize,
        /// Rows whose severity maps to the warning role.
        warnings: usize,
    },
    /// The load failed: the message is shown verbatim, not downgraded (§9.3).
    Error {
        /// The failure text as the shared error model reported it.
        message: String,
    },
}

/// One status-rail segment, as the shell decides it before any painting.
///
/// A rail is the region easiest to lie with, so its inventory *is* the promise: a
/// segment exists only when the data behind it answered (§9.3). Keeping the list as
/// plain values is what lets a headless test state the order VS Code uses, that the two
/// problem counters are the only items a press reaches, and that no process self-test —
/// scale, font chain, lifecycle — is still printed here after moving to the 输出 panel
/// (§10.4, §10.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusSegment {
    /// The element id, which doubles as the segment's name in the tests.
    pub(crate) id: &'static str,
    /// The leading glyph.
    pub(crate) mark: Mark,
    /// The state colour; `None` is plain rail ink.
    pub(crate) tone: Option<Tone>,
    /// The text, already formatted.
    pub(crate) text: String,
    /// Which end of the rail draws it, since that alignment is part of the VS Code
    /// contract rather than a layout free choice (§6.2).
    pub(crate) side: RailSide,
    /// Whether a press opens the 问题 panel. VS Code gives the rail exactly one such
    /// command, so every other segment is inert (§12.2).
    pub(crate) opens_problems: bool,
}

/// Which end of the status rail a segment belongs to.
///
/// VS Code left-aligns the workspace's own state and right-aligns what the focused
/// editor reports, with one growing spacer between the groups; a reader who has seen
/// the editor's `Ln 12, Col 4` never looks for it on the left (§6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RailSide {
    Left,
    Right,
}

/// One row the explorer's package tree paints, already flattened.
///
/// The shape is Eclipse's Package Explorer: a package is a single node carrying its
/// whole dotted name, a `.java` file hangs beneath it, and a file opens into the
/// types it declares, each of those into its fields and methods. What the sidebar's
/// outline section used to show for the focused file alone, this tree now shows for
/// whichever file the reader opens.
///
/// A tree and a plan are the same idea: what the list shows is decided ahead of the
/// element tree, so a headless test can state that a closed package hides its files,
/// that a file still being read says so rather than painting as one with no types,
/// and that a file the class rows never placed stays visible at the root instead of
/// vanishing into a package the data did not report (§9.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExplorerRow {
    /// A package, named whole rather than split into a folder chain.
    Package {
        /// Levels from the tree's root; always zero, since a package *is* a root.
        depth: usize,
        /// Dotted package name — also the key its fold is kept under.
        path: String,
        /// Whether the package's files are showing.
        open: bool,
        /// Compilation units in it, so a closed node still reports its size.
        files: usize,
    },
    /// One generated source file — Eclipse's compilation unit.
    File {
        /// Levels from the tree's root.
        depth: usize,
        /// The artifact pressing the row opens.
        artifact_id: String,
        /// File name as the artifact list reports it.
        name: String,
        /// Whether this file is the focused editor.
        active: bool,
        /// Whether its declared types are showing.
        open: bool,
        /// Types found in its source, once they have been read.
        types: usize,
    },
    /// A type declared by that file.
    Type {
        /// Levels from the tree's root.
        depth: usize,
        /// The file the type was found in, so the row can land on its line.
        artifact_id: String,
        /// `class` | `interface` | `enum` | `record` | `@interface`.
        kind: String,
        /// Simple type name.
        name: String,
        /// 1-based line of the type keyword.
        line: usize,
        /// Whether its members are showing.
        open: bool,
        /// Fields plus methods, so a closed type still reports its size.
        members: usize,
    },
    /// A field or enum constant, `signature` copied from the declaration.
    Field {
        /// Levels from the tree's root.
        depth: usize,
        /// The file it was read out of, which a click needs to focus that tab.
        artifact_id: String,
        /// Member name.
        name: String,
        /// Declaration text, collapsed and truncated by the outline.
        signature: String,
        /// 1-based line, which is what a click jumps to.
        line: usize,
    },
    /// A method or constructor.
    Method {
        /// Levels from the tree's root.
        depth: usize,
        /// The file it was read out of, which a click needs to focus that tab.
        artifact_id: String,
        /// Member name.
        name: String,
        /// Declaration text, collapsed and truncated by the outline.
        signature: String,
        /// 1-based line, which is what a click jumps to.
        line: usize,
    },
    /// Under a file whose types are still on their way from the artifact store.
    Reading {
        /// Levels from the tree's root.
        depth: usize,
    },
    /// Under a file whose source could not be read: the message as reported, not an
    /// empty node (§9.3).
    Failed {
        /// Levels from the tree's root.
        depth: usize,
        /// What the read came back saying.
        message: String,
    },
}

/// Where one file's outline fetch stands, kept out of [`ExplorerRow`] so a twisty
/// cannot start a second read behind itself and a failure is not retried by every
/// repaint (§7.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OutlineRead {
    /// The read is on a worker.
    Reading,
    /// It came back wrong, and the text is what the tree shows under the file.
    Failed(String),
}

/// What a file's node is able to show right now.
enum UnitRead<'a> {
    /// Its types, as the outline found them.
    Loaded(&'a [ClassOutline]),
    /// On a worker.
    Reading,
    /// Its source could not be read.
    Failed(&'a str),
    /// Never asked for. The row stays a leaf rather than claiming the file holds no
    /// types when none were read (§9.3).
    Unread,
}

/// What building the tree needs besides the file list.
struct TreeContext<'a> {
    state: &'a DesktopState,
    outlines: &'a HashMap<String, Vec<ClassOutline>>,
    reads: &'a HashMap<String, OutlineRead>,
    active: Option<&'a str>,
}

impl TreeContext<'_> {
    /// Resolves one file's node against the two caches that could answer it.
    fn unit(&self, artifact_id: &str) -> UnitRead<'_> {
        if let Some(rows) = self.outlines.get(artifact_id) {
            return UnitRead::Loaded(rows);
        }
        match self.reads.get(artifact_id) {
            Some(OutlineRead::Reading) => UnitRead::Reading,
            Some(OutlineRead::Failed(message)) => UnitRead::Failed(message),
            _ => UnitRead::Unread,
        }
    }
}

/// Which package each source file belongs to, as `(artifact id, name, package)`.
///
/// The package comes from the file's own bytes — a generated `Foo.java` opens with
/// `package io.github.x;`, and that statement is the decompiler's output, not
/// something a store has to have kept a copy of. The artifact index deliberately
/// carries no path (§5.8), which is why the read happens in
/// [`view::scan_source_packages`] rather than being a field already at hand.
///
/// A file with no answer yet (`None` below) sits at the root: the tree lists what it
/// knows and [`Workbench::explorer_note`] says why the rest is ungrouped, rather than
/// filing a source under a package nothing reported (§9.3).
fn package_paths(
    files: &[(ArtifactId, String)],
    claims: &HashMap<String, PackageClaim>,
) -> Vec<(String, String, String)> {
    files
        .iter()
        .map(|(artifact, name)| {
            let package = match claims.get(artifact.as_str()) {
                Some(PackageClaim::Declared(package)) => package.clone(),
                _ => String::new(),
            };
            (artifact.to_string(), name.clone(), package)
        })
        .collect()
}

/// The key a package node's fold is kept under, built in one place so the row and
/// the press handler cannot disagree about which node they are naming.
fn package_key(package: &str) -> String {
    format!("pkg:{package}")
}

/// The key a type node's fold is kept under. The line is part of it because a file
/// may declare two types of the same simple name across nested scopes, and the
/// outline reports each one by where it sits.
fn type_key(artifact_id: &str, line: usize) -> String {
    format!("type:{artifact_id}:{line}")
}

/// The error and warning totals of one diagnostic list, in that order.
///
/// One function rather than two passes written out twice, because the status rail's
/// counters and the 问题 panel's header have to agree about what counts as an error
/// (§9.3).
fn severity_counts(rows: &[DiagnosticItem]) -> (usize, usize) {
    (
        rows.iter()
            .filter(|row| style::tone_for_severity(&row.severity) == Tone::Error)
            .count(),
        rows.iter()
            .filter(|row| style::tone_for_severity(&row.severity) == Tone::Warning)
            .count(),
    )
}

/// The left edge of the menu dropped from bar `slot`.
///
/// The bar places its titles in fixed [`layout::MENU_ITEM`] slots behind one
/// [`space::SM`] of padding, so a dropped column can be aligned to the title that
/// opened it by arithmetic alone — gpui 0.2.2 offers a paint-time caller no way to
/// read a sibling's bounds, and guessing it from measured text would leave a menu
/// whose left edge depended on how wide 文件 happens to render.
#[must_use]
pub fn menu_left(slot: usize) -> Pixels {
    pt(space::SM) + pt(layout::MENU_ITEM) * slot as f32
}

/// Writes the tree: every package as one node, its files beneath it, and for each
/// file the reader has opened the types its source declares.
///
/// A package the engine reported as `com.demo` stays one label rather than becoming
/// a `com` › `demo` chain, because that is how Eclipse presents packages by default —
/// it keeps a deep package tree from costing two indents per segment before any file
/// is in sight.
fn flatten_tree(
    entries: &[(String, String, String)],
    cx: &TreeContext<'_>,
    out: &mut Vec<ExplorerRow>,
) {
    // Grouping is a single map because packages are not nested. `BTreeMap` rather
    // than `HashMap` because the explorer has to list the same packages in the same
    // order every frame: an unordered map would reshuffle the tree on each repaint
    // and make the element ids lie about which row is which.
    let mut groups: BTreeMap<&str, Vec<&(String, String, String)>> = BTreeMap::new();
    for entry in entries {
        groups.entry(entry.2.as_str()).or_default().push(entry);
    }
    for (package, mut units) in groups {
        units.sort_by(|left, right| left.1.cmp(&right.1));
        if package.is_empty() {
            // Default-package files sit at the root the way Eclipse lists them,
            // rather than under a folder name no class row ever reported (§9.3).
            for (artifact_id, name, _) in units {
                push_unit(artifact_id, name, 0, cx, out);
            }
            continue;
        }
        let key = package_key(package);
        let open = cx.state.node_open(&key);
        out.push(ExplorerRow::Package {
            depth: 0,
            files: units.len(),
            path: package.to_owned(),
            open,
        });
        if open {
            for (artifact_id, name, _) in units {
                push_unit(artifact_id, name, 1, cx, out);
            }
        }
    }
}

/// Writes one source file and, once the reader has opened it, what its source
/// declares.
fn push_unit(
    artifact_id: &str,
    name: &str,
    depth: usize,
    cx: &TreeContext<'_>,
    out: &mut Vec<ExplorerRow>,
) {
    let open = cx.state.unit_open(artifact_id);
    let read = cx.unit(artifact_id);
    let types = match &read {
        UnitRead::Loaded(rows) => rows.len(),
        _ => 0,
    };
    out.push(ExplorerRow::File {
        types,
        name: name.to_owned(),
        open,
        depth,
        active: cx.active == Some(artifact_id),
        artifact_id: artifact_id.to_owned(),
    });
    if !open {
        return;
    }
    match read {
        UnitRead::Loaded(rows) => {
            // Source order, because that is what the outline reports: it says where
            // each declaration sits in the file the reader is about to scroll, and
            // re-sorting them would be a choice the data does not make.
            //
            // Member types are *not* nested under their outer type here. A
            // `ClassOutline` carries no parent link, so the nesting would have to
            // come from a name prefix — a guess, and one the row would present as
            // fact (§9.3).
            for class in rows {
                let key = type_key(artifact_id, class.line);
                let open = cx.state.node_open(&key);
                out.push(ExplorerRow::Type {
                    members: class.fields.len() + class.methods.len(),
                    name: class.name.clone(),
                    line: class.line,
                    kind: class.kind.clone(),
                    open,
                    depth: depth + 1,
                    artifact_id: artifact_id.to_owned(),
                });
                if !open {
                    continue;
                }
                for field in &class.fields {
                    out.push(ExplorerRow::Field {
                        name: field.name.clone(),
                        signature: field.signature.clone(),
                        line: field.line,
                        depth: depth + 2,
                        artifact_id: artifact_id.to_owned(),
                    });
                }
                for method in &class.methods {
                    out.push(ExplorerRow::Method {
                        name: method.name.clone(),
                        signature: method.signature.clone(),
                        line: method.line,
                        depth: depth + 2,
                        artifact_id: artifact_id.to_owned(),
                    });
                }
            }
        }
        UnitRead::Reading => out.push(ExplorerRow::Reading { depth: depth + 1 }),
        UnitRead::Failed(message) => out.push(ExplorerRow::Failed {
            message: message.to_owned(),
            depth: depth + 1,
        }),
        UnitRead::Unread => {}
    }
}

/// One artifact's source, sliced once per generation instead of once per frame.
///
/// `SourceView::text` is kept behind an [`Rc`] so a row lookup is a borrow: the
/// old code cloned the whole model every frame to iterate it, which for a 30k-line
/// decompile meant megabytes of copying per repaint.
pub(crate) struct SourceText {
    /// The file name the Artifact Service published.
    pub display_name: String,
    /// The whole published source. `pub(crate)` because a find runs over it from
    /// the render surface without copying it.
    pub text: String,
    /// The byte range of every line, in order, without its terminator.
    ranges: Vec<Range<usize>>,
}

impl SourceText {
    fn new(view: &SourceView) -> Rc<Self> {
        let mut ranges = Vec::with_capacity(view.line_count.max(1));
        let mut offset = 0usize;
        for line in view.text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']).len();
            ranges.push(offset..offset + body);
            offset += line.len();
        }
        Rc::new(Self {
            display_name: view.display_name.clone(),
            text: view.text.clone(),
            ranges,
        })
    }

    /// The text of line `ix` (0-based), without its terminator.
    #[must_use]
    pub fn line(&self, ix: usize) -> &str {
        self.ranges
            .get(ix)
            .map(|range| &self.text[range.clone()])
            .unwrap_or("")
    }

    /// The line count, derived once — the same figure `view::SourceView` reports.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.ranges.len()
    }
}

/// The render-side cache of the focused source pane (M6-WF-02).
///
/// Holding the lexer checkpoints here is what turns 翻页 from `O(first_row)` per
/// frame into `O(rows since the last scanned line)` per *session*: line `i` is
/// coloured from the checkpoint before it, and a checkpoint is computed once.
/// The cache belongs to one artifact generation; the shell drops it whenever the
/// tab, the content or the query changes.
pub(crate) struct SourceBody {
    /// The artifact this cache was built for.
    pub id: String,
    pub text: Rc<SourceText>,
    /// `anchors[i]` is the block-comment state *before* line `i` (0-based);
    /// `anchors[0]` is always the default state.
    anchors: RefCell<Vec<LineState>>,
    /// Rows the colorer has actually run over, by index. A far page jump seeds
    /// `anchors` across the gap without landing in here, so a frame's colouring
    /// work stays bounded by the rows it paints (§12.1 render budget).
    colored: RefCell<HashMap<usize, Vec<crate::highlight::Span>>>,
    /// The find hits, as 1-based line numbers, in document order.
    pub hits: Vec<usize>,
    /// Markers by line number, so a row lookup is a hash and not a scan.
    pub markers: HashMap<usize, SourceMarker>,
}

impl SourceBody {
    /// Builds a generation for one loaded source.
    #[must_use]
    pub fn new(id: &str, view: &SourceView, markers: &[SourceMarker], hits: Vec<usize>) -> Self {
        Self::from_text(id, SourceText::new(view), markers, hits)
    }

    /// Builds a generation around text that has already been sliced.
    ///
    /// Split out because the caller that adopts an already-loaded tab holds a
    /// borrow of the tab map, and `&mut self` cannot be taken until that text is
    /// an owned handle (M6-WF-02: switching tabs copies a pointer, not the file).
    #[must_use]
    pub fn from_text(
        id: &str,
        text: Rc<SourceText>,
        markers: &[SourceMarker],
        hits: Vec<usize>,
    ) -> Self {
        Self {
            id: id.to_owned(),
            text,
            anchors: RefCell::new(vec![LineState::default()]),
            colored: RefCell::new(HashMap::new()),
            hits,
            markers: markers
                .iter()
                .map(|marker| (marker.line, marker.clone()))
                .collect(),
        }
    }

    /// The syntax spans of line `ix` (0-based), extending the checkpoint cache to
    /// cover it first. Returns nothing past the end of the file.
    #[must_use]
    pub fn spans(&self, ix: usize) -> Vec<crate::highlight::Span> {
        let total = self.text.line_count();
        if ix >= total {
            return Vec::new();
        }
        if let Some(hit) = self.colored.borrow().get(&ix) {
            return hit.clone();
        }
        // Seeding the state for every row above `ix` is a character scan, not a
        // lexing pass: without block comments there is nothing to carry, so a
        // jump to the end of a 30k-line file pays for the scan once and for the
        // colorer only on the rows it actually paints.
        {
            let mut anchors = self.anchors.borrow_mut();
            while anchors.len() <= ix {
                let start = anchors.len() - 1;
                let mut state = anchors[start];
                crate::highlight::block_comment_tail(self.text.line(start), &mut state);
                anchors.push(state);
            }
        }
        let mut state = self.anchors.borrow()[ix];
        let spans = crate::highlight::highlight_line(self.text.line(ix), &mut state);
        self.colored.borrow_mut().insert(ix, spans.clone());
        spans
    }

    /// How many distinct rows the colorer has coloured. Test seam for the "a page
    /// turn lexes only the rows it paints" invariant — seeding `anchors` across a
    /// gap is deliberately not counted, since it colours nothing.
    #[cfg(test)]
    #[must_use]
    pub fn scanned(&self) -> usize {
        self.colored.borrow().len()
    }
}

/// The workbench view (§12.1).
///
/// The fields are `pub(crate)` rather than private because the *render surface*
/// is split across modules: this shell, [`crate::widgets`] (the component
/// primitives) and [`crate::pages`] (the prototype's screen body). Page rendering
/// lives outside this file so the shell stays a readable description of the
/// workbench geometry; the fields are still invisible to every other crate, so
/// nothing outside the presentation layer can reach them.
pub struct Workbench {
    pub(crate) context: Arc<ApplicationContext>,
    pub(crate) services: Arc<classveil_application::assembly::ApplicationServices>,
    pub(crate) state: DesktopState,
    pub(crate) runner: TaskRunner,
    /// Every producer of [`Loaded`] shares this one sender: the loader thread and
    /// the dialog task alike.
    pub(crate) loaded_tx: UnboundedSender<Loaded>,
    pub(crate) jobs_tx: Sender<Job>,
    pub(crate) _loader: std::thread::JoinHandle<()>,
    // Per-page view state (§6.2). Kept as explicit states, never parallel bools.
    pub(crate) projects: ViewState<Vec<ProjectItem>>,
    pub(crate) inputs: ViewState<Vec<InputItem>>,
    pub(crate) scan: ViewState<InputScanView>,
    pub(crate) tasks: ViewState<Vec<TaskItem>>,
    pub(crate) result: ViewState<Option<ResultView>>,
    pub(crate) artifact_index: ViewState<Vec<(ArtifactId, String)>>,
    /// Which package each source file declared for itself, by artifact id.
    pub(crate) source_packages: HashMap<String, PackageClaim>,
    /// Where that read is, so an ungrouped tree can say whether it is in flight,
    /// failed, or genuinely flat (§9.3).
    pub(crate) package_scan: PackageScan,
    /// Per-tab source content and the outline derived from it (M6-WF-01).
    pub(crate) tab_content: HashMap<String, ViewState<SourceView>>,
    pub(crate) tab_outlines: HashMap<String, Vec<ClassOutline>>,
    /// Which source reads the explorer has asked for, so one twisty cannot queue a
    /// second one and a failed read is not retried on every repaint (§7.1).
    pub(crate) outline_reads: HashMap<String, OutlineRead>,
    /// Per-tab inline markers (M6-WF-02 uncertainty + fidelity bands).
    pub(crate) tab_markers: HashMap<String, Vec<SourceMarker>>,
    /// The source viewport's top line (M6-WF-02), mirrored into
    /// [`Workbench::source_scroll`] so the virtualised list and the readout agree.
    pub(crate) first_row: usize,
    /// The line the last locate landed on, 1-based.
    ///
    /// Kept apart from [`Workbench::first_row`] on purpose: the viewport moves —
    /// the wheel, a page turn, a scroll back to the top — and the line the reader
    /// clicked remains the line they clicked. It is also what lets a locate asked
    /// for while the file was still being read get carried out once its bytes
    /// arrive, when the real line count can finally be clamped against.
    pub(crate) located: Option<usize>,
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
    /// Paths the process was launched with that have not been submitted yet.
    ///
    /// A submission registers its input against [`Workbench::project_id`], and at
    /// window-build time the session's project is still being created on the loader
    /// thread. Submitting then uses the `DEFAULT_PROJECT` literal the store has never
    /// heard of, `register_input` answers with an unknown-project error, and the one
    /// trace is a rail notice beside a body that still reads as a cold start — the
    /// field holds the jar and nothing runs. The paths wait here until a project
    /// actually owns them (§5.4).
    pub(crate) pending_open: Vec<PathBuf>,
    /// The class a widened submission was started from, by declared name.
    ///
    /// A double-clicked `.class` is opened as the package tree it declares, which
    /// buries the file the reader actually clicked under every sibling package. The
    /// worker reports that class here so the result view can land the editor on it
    /// instead of on whichever artifact the store listed first (§5.7). It is `None`
    /// whenever nothing was widened, so the ordinary flow keeps its own default.
    pub(crate) pending_origin: Option<String>,
    /// What the last submission was opened as, kept for the 输出 panel after the
    /// rail has moved on to progress counts (§5.3, §16.3).
    pub(crate) input_report: Option<String>,
    /// The Decompile wizard's option step. These are the real
    /// [`DecompileOptions`] the submission carries, so the wizard can never show
    /// a control that changes nothing (§5.4).
    pub(crate) options: DecompileOptions,
    // --- render-surface state: entities, scroll positions, caches ---
    /// The in-source find field. An entity so the caret and selection survive a
    /// rebuild, which a retained-mode frame does between every keystroke.
    pub(crate) find_input: Entity<TextInput>,
    /// The virtualised source list's viewport.
    pub(crate) source_scroll: UniformListScrollHandle,
    /// The class list's viewport.
    pub(crate) class_scroll: ScrollHandle,
    /// A scroll the shell asked for and the next frame has to carry out, because
    /// a handle only takes effect while its list is laying out.
    pub(crate) pending_scroll: Option<usize>,
    /// The paths the in-flight drag is offering, captured on `Entered` and acted
    /// on at `Submit` (gpui hands the list only on entry).
    pub(crate) pending_drop: Vec<PathBuf>,
    /// The focused source's sliced text and lexer checkpoints (M6-WF-02).
    pub(crate) body: Option<SourceBody>,
    /// What the reader has selected in the source pane, as two points in the
    /// focused tab's own line numbering ([`crate::selection`]).
    ///
    /// A range, not a string: the text is regenerated by a reload or a tab switch,
    /// and a copy of it would either go stale or highlight bytes the file no longer
    /// has. [`Workbench::selected_text`] reads it out of the live document instead
    /// (§9.3).
    pub(crate) selection: Option<Selection>,
    /// Whether a selection drag is under way. A move only extends while the button
    /// is still down, so hover cannot repaint the band (§12.1).
    pub(crate) dragging: bool,
    /// The open editor-tab context menu, if any.
    pub(crate) context_menu: Option<TabMenu>,
    /// One-shot request to move the keyboard into the find box (⌘F, §10.6).
    pub(crate) focus_find: bool,
    /// The shell's own focus target. gpui resolves a key binding against the
    /// *focus path*, so a window with nothing focused cannot hear ⌘F at all —
    /// the root node has to be focusable and focused for the shortcuts to work
    /// before the first click.
    pub(crate) focus_handle: FocusHandle,
    /// What the font fallback decided on the first frame, verbatim (§10.5).
    pub(crate) font_report: Option<String>,
    /// The scale factor the window reports, shown in the status rail so DPI is
    /// *observable* instead of assumed (§10.4).
    pub(crate) scale: f32,
    /// How many frames the shell has been asked to draw, and nothing more. Only
    /// the test build pays for it: it is the headless form of the migration's
    /// one quantified rendering target — an idle workbench repaints never.
    #[cfg(test)]
    pub(crate) renders: usize,
}

impl Workbench {
    /// Builds the workbench over the shared application context (§3.2). Desktop
    /// holds only a shared `Arc` reference; it never re-initialises any component.
    ///
    /// The two message channels are `futures` unbounded ones rather than
    /// `std::sync::mpsc`, because the reader is a `Stream` the shell can `await`
    /// inside a task on gpui's foreground executor. That is what replaces egui's
    /// 250 ms repaint poll: instead of asking "is anything new?" four times a
    /// second, the parked future wakes the moment a producer sends (§7.2).
    pub fn new(context: Arc<ApplicationContext>, cx: &mut Context<Self>) -> Self {
        let services = Arc::clone(&context.services);

        let (message_tx, message_rx) = futures::channel::mpsc::unbounded::<DesktopMessage>();
        let (loaded_tx, loaded_rx) = futures::channel::mpsc::unbounded::<Loaded>();
        let (jobs_tx, jobs_rx) = channel::<Job>();

        // A single background loader drains query jobs off the UI thread. When
        // the app drops, `jobs_tx` drops, `recv` errors and the thread exits
        // cleanly (§3.3 shutdown releases it).
        let delivery = loaded_tx.clone();
        let _loader = std::thread::spawn(move || {
            while let Ok(job) = jobs_rx.recv() {
                let loaded = job();
                let _ = delivery.unbounded_send(loaded);
            }
        });

        let runner = TaskRunner::new(Arc::clone(&services), message_tx);

        let mut app = Self {
            context,
            services,
            state: DesktopState::default(),
            runner,
            loaded_tx,
            jobs_tx,
            _loader,
            projects: ViewState::Idle,
            inputs: ViewState::Idle,
            scan: ViewState::Idle,
            tasks: ViewState::Idle,
            result: ViewState::Idle,
            artifact_index: ViewState::Idle,
            source_packages: HashMap::new(),
            package_scan: PackageScan::Idle,
            tab_content: HashMap::new(),
            tab_outlines: HashMap::new(),
            outline_reads: HashMap::new(),
            tab_markers: HashMap::new(),
            first_row: 0,
            located: None,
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
            pending_open: Vec::new(),
            pending_origin: None,
            input_report: None,
            options: DecompileOptions::default(),
            find_input: cx.new(|cx| {
                TextInput::new(cx)
                    .with_placeholder("查找 substring")
                    .mono(false)
            }),
            source_scroll: UniformListScrollHandle::new(),
            class_scroll: ScrollHandle::new(),
            pending_scroll: None,
            pending_drop: Vec::new(),
            body: None,
            selection: None,
            dragging: false,
            context_menu: None,
            focus_find: false,
            #[cfg(test)]
            renders: 0,
            focus_handle: cx.focus_handle(),
            font_report: None,
            scale: 1.0,
        };

        // Enter in the find box runs the search, exactly as 下一个 does. The old
        // shell polled `key_pressed(Enter)` next to `lost_focus`; a field that
        // reports its own commit replaces both (§10.6). It is attached here rather
        // than in the builder because the handler needs the shell's entity, which
        // only exists once the view has been built.
        let shell = cx.entity();
        let typed = cx.entity();
        app.find_input.update(cx, |field, _| {
            // Immediate mode repainted the shell every 250 ms, so reading the
            // query back in `render` was enough. A retained field repaints only
            // itself: without this the shell would search against the *previous*
            // query whenever ⌘F-then-F3 is used (§10.6).
            field.set_on_change(move |text, _window, app| {
                let query = text.to_owned();
                typed.update(app, |this, _cx| {
                    if this.search != query {
                        this.search = query;
                    }
                });
            });
            field.set_on_submit(move |text, _window, app| {
                let query = text.to_owned();
                shell.update(app, |this, cx| {
                    // The frame read-back would otherwise be a frame late.
                    this.search = query;
                    this.apply_action(Command::FindNext, cx);
                    cx.notify();
                });
            });
        });

        // The two pumps. `WeakEntity` means a released workbench ends the task
        // instead of leaking a live future, and `cx.notify()` inside the update
        // is what schedules the repaint the poll used to guarantee (§6.3).
        cx.spawn(async move |weak: gpui::WeakEntity<Self>, cx| {
            let mut message_rx = message_rx;
            while let Some(message) = message_rx.next().await {
                let updated = weak.update(cx, |this, cx| {
                    this.apply_message(message);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |weak: gpui::WeakEntity<Self>, cx| {
            let mut loaded_rx = loaded_rx;
            while let Some(loaded) = loaded_rx.next().await {
                let updated = weak.update(cx, |this, cx| {
                    this.apply_loaded(loaded, cx);
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        // Guarantee an owning project from launch: a decompile registers its
        // input against `project_id()`, and `register_input` rejects an unknown
        // project (§6.5). The store starts empty, so this creates the session's one
        // project rather than adopting a saved one, and "pick a file → decompile"
        // never fails on a missing workspace.
        app.reload_projects();
        app
    }

    /// The resolved data root, reported on the panel's 输出 channel (§4.1).
    ///
    /// It is where a manual export lands, and where an earlier build kept its
    /// database and artifacts. A launch creates nothing here and reads nothing back.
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

    /// Folds one background message into UI state (§6.3, §7.2).
    fn apply_message(&mut self, message: DesktopMessage) {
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
            DesktopMessage::InputPlaced { origin, notice } => {
                // What the chosen path was opened as is decided on the worker, so this
                // is the only place the reader learns that a clicked class widened into
                // a package tree — or why it did not. The rail shows the sentence now
                // and the 输出 panel keeps it after progress has taken the rail over
                // (§5.3, §16.3).
                self.pending_origin = origin;
                self.input_report = Some(notice.clone());
                self.notice = Some(notice);
            }
        }
    }

    /// Applies a completed background load to the right view state (§6.2).
    ///
    /// `app` is only needed to clear the find field when a tab changes: that text
    /// lives in a gpui entity, so it cannot be reached through `&mut self`.
    fn apply_loaded(&mut self, loaded: Loaded, app: &mut App) {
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
                // A project adopted off this list is the second of the two moments a
                // launched submission becomes valid; the other is `Loaded::Created`.
                self.flush_pending_open();
                self.projects = list_or_empty(items);
                // The explorer hangs off a selected task and a launch selects none, so
                // the task list is asked here instead of waiting for a page visit the
                // single-screen workbench no longer makes (§5.4). Bounded by the same
                // `is_none` guard the adoption below uses, and by the list not having
                // been asked already.
                if self.state.selected_task.is_none() && matches!(self.tasks, ViewState::Idle) {
                    self.reload_tasks();
                }
            }
            Loaded::Projects(Err(e)) => self.projects = ViewState::Error(e.display()),
            Loaded::Created(Ok(project)) => {
                self.notice = Some(format!("created project {}", project.id));
                self.state.selected_project = Some(project.id);
                self.reload_projects();
                // The project a launch was waiting for has just come into existence,
                // so this is where a double-clicked jar stops being a field value and
                // becomes a task.
                self.flush_pending_open();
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
                // The explorer hangs off a selected task, and a decompile never
                // selects the task it just finished, so the tree would ask for the
                // artifact index, hear "no task selected" and stay blank. When the
                // list arrives with nothing picked, the newest terminal task *of
                // this session* is adopted — guarded by `is_none`, so a deliberate
                // choice is never overridden, the same way the project is (§5.4).
                // No earlier process can appear in `items`: nothing outlives a run.
                let adopt = self.state.selected_task.is_none();
                let newest = adopt.then(|| {
                    items
                        .iter()
                        .filter(|task| task.status.is_terminal())
                        .max_by(|left, right| {
                            left.created_at
                                .cmp(&right.created_at)
                                .then_with(|| left.id.cmp(&right.id))
                        })
                        .map(|task| task.id.clone())
                });
                self.tasks = list_or_empty(items);
                if let Some(Some(id)) = newest {
                    self.state.selected_task = Some(id);
                    self.load_result();
                }
            }
            Loaded::Tasks(Err(e)) => self.tasks = ViewState::Error(e.display()),
            Loaded::Result(Ok(Some(view))) => self.result = ViewState::Ready(Some(view)),
            Loaded::Result(Ok(None)) => self.result = ViewState::Empty,
            Loaded::Result(Err(e)) => self.result = ViewState::Error(e.display()),
            Loaded::ArtifactIndex(Ok(list)) => {
                self.artifact_index = list_or_empty(list);
                // The tree cannot group a single file until the files themselves
                // have said where they live, so the scan rides in on the index.
                self.scan_source_packages();
                // Focus a source without asking for a second click: the class the
                // reader double-clicked when one was widened, and otherwise the first
                // file the run produced (§5.6, §5.7). A reveal still waiting on the
                // package read holds the frame open — settling it with the default
                // file now would make the wait pointless.
                if !self.reveal_origin(app) && self.pending_origin.is_none() {
                    self.open_first_source(app);
                }
            }
            Loaded::ArtifactIndex(Err(e)) => self.artifact_index = ViewState::Error(e.display()),
            Loaded::Source(artifact_id, Ok(src)) => {
                let markers = view::uncertainty_markers(&src.text);
                let outlines = outline::outline_of(&src.text);
                // A freshly loaded generation invalidates the sliced text and the
                // lexer checkpoints along with it.
                self.set_body(Some(SourceBody::new(
                    &artifact_id,
                    &src,
                    &markers,
                    self.search_hits.clone(),
                )));
                self.tab_markers.insert(artifact_id.clone(), markers);
                self.tab_outlines.insert(artifact_id.clone(), outlines);
                self.outline_reads.remove(&artifact_id);
                // Read before the id moves into the cache: a locate only replays
                // for the file the editor is showing, because `body` is shared and
                // a background tab's arrival must not move the viewport the reader
                // is looking through.
                let focused = self.state.active_tab.as_deref() == Some(artifact_id.as_str());
                self.tab_content.insert(artifact_id, ViewState::Ready(src));
                // A locate the reader asked for while this file was on a worker
                // lands now, with the real line count to clamp against; a pending
                // jump from the diagnostics panel is the later request, so it runs
                // after it (M6-WF-03).
                if focused {
                    self.apply_locate();
                }
                // A locate requested before the tab loaded lands now
                // (M6-WF-03).
                self.consume_pending_jump();
            }
            Loaded::Outline(artifact_id, Ok(src)) => {
                // The tree needs a file's types, not its editor, so this is the one
                // source read that must not touch `body` — an expansion in the
                // sidebar cannot be allowed to change what the reader is looking at.
                let outlines = outline::outline_of(&src.text);
                // The bytes are the generation a tab would fetch, so they are worth
                // caching unless a tab is already waiting on its own copy.
                if !matches!(
                    self.tab_content.get(&artifact_id),
                    Some(ViewState::Loading | ViewState::Ready(_))
                ) {
                    self.tab_content
                        .insert(artifact_id.clone(), ViewState::Ready(src));
                }
                self.tab_outlines.insert(artifact_id, outlines);
            }
            Loaded::Outline(artifact_id, Err(e)) => {
                self.outline_reads
                    .insert(artifact_id, OutlineRead::Failed(e.display()));
            }
            Loaded::Packages(task_id, Ok(claims)) => {
                // A scan that answers for a task the reader has since left is
                // dropped rather than merged: filing this jar's files under the
                // folders of the previous one would be a guess wearing data's
                // clothes.
                if self.state.selected_task.as_deref() != Some(task_id.as_str()) {
                    return;
                }
                for (id, claim) in claims {
                    self.source_packages.insert(id.to_string(), claim);
                }
                self.package_scan = PackageScan::Ready;
                // Two same-named files could only be told apart by what each one
                // declares, so a reveal that had to wait for this read is settled here
                // (§5.7). A reader who has meanwhile opened a file keeps it, and the
                // request is dropped rather than left to fire at some later index.
                if self.pending_origin.is_some() {
                    if self.state.active_tab.is_none() {
                        self.reveal_origin(app);
                    } else {
                        self.pending_origin = None;
                    }
                }
            }
            Loaded::Packages(task_id, Err(e)) => {
                if self.state.selected_task.as_deref() != Some(task_id.as_str()) {
                    return;
                }
                self.package_scan = PackageScan::Failed(e.display());
                // The read that could have disambiguated is not coming, so the wait ends
                // here: one file's package may still be settled from what did arrive, and
                // otherwise the ordinary first file beats an empty editor (§9.3).
                if self.pending_origin.is_some() {
                    if self.state.active_tab.is_none() {
                        self.reveal_origin(app);
                    } else {
                        self.pending_origin = None;
                    }
                }
            }
            Loaded::Source(artifact_id, Err(e)) => {
                self.set_body(None);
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
            Loaded::TaskExport(Ok(summary)) => self.notice = Some(export_notice(&summary)),
            Loaded::TaskExport(Err(e)) => self.notice = Some(e.display()),
            Loaded::Validated(Ok(())) => self.notice = Some("configuration is valid".into()),
            Loaded::Validated(Err(e)) => self.notice = Some(e.display()),
            Loaded::Picked(target, outcome) => {
                self.state.overlay_open = false;
                match outcome {
                    // A pick is recorded first; only the *decompile* targets treat
                    // choosing a source as the request itself (§5.4). An export or
                    // input pick just fills its field.
                    PickOutcome::Picked(path) => {
                        self.record_path(target, &path);
                        if submits_on_pick(target) {
                            let stored = self.paths.get(target.slot()).trim().to_string();
                            if !stored.is_empty() {
                                self.submit_decompile(stored);
                            }
                        }
                    }
                    PickOutcome::Cancelled => {
                        self.notice = Some(format!("{}: selection cancelled", target.label()));
                    }
                    PickOutcome::Unavailable(message) => {
                        self.notice = Some(format!("{}: {message}", target.label()));
                    }
                }
            }
        }
    }

    // --- path picking (native dialog + drag & drop, M6 desktop UX) ---

    /// Opens the platform dialog for one target on a dedicated thread and folds
    /// the answer back in through [`Loaded::Picked`].
    ///
    /// A native open panel is modal *to the user* but it no longer gets to be
    /// modal to the frame loop: running it here keeps the workbench painting and
    /// keeps task messages flowing while it is up (§7.1, DT-018). While it is
    /// open the shell marks [`DesktopState::overlay_open`], which is what stops a
    /// workbench shortcut acting on a screen the user cannot see (§10.6).
    ///
    /// The thread is a plain [`std::thread`], deliberately *not* the background
    /// executor: on Windows gpui dispatches background tasks onto the WinRT
    /// thread pool, whose threads are COM **MTA**. rfd's shell backend needs an
    /// **STA** (`CoInitializeEx(APARTMENTTHREADED)`), which fails there with
    /// `RPC_E_CHANGED_MODE` — a failure rfd silently reports as "cancelled",
    /// so the dialog never appears. A fresh thread lets rfd pick its own
    /// apartment, exactly like rfd's own async implementation does.
    pub(crate) fn browse(&mut self, target: PickTarget, _cx: &mut App) {
        let start = filedialog::start_dir(self.paths.get(target.slot()));
        self.state.overlay_open = true;
        self.notice = Some(format!("{}: 选择中…", target.label()));
        let delivery = self.loaded_tx.clone();
        std::thread::spawn(move || {
            let outcome = filedialog::pick(target, start.as_deref());
            let _ = delivery.unbounded_send(Loaded::Picked(target, outcome));
        });
    }

    /// Stores a resolved path in the field its slot owns and reports the text
    /// verbatim, so the status rail shows exactly what will be submitted. Nothing
    /// is acted on automatically: choosing a path is not the same as asking for
    /// a scan or a decompile (§5.3, §5.4).
    fn record_path(&mut self, target: PickTarget, path: &Path) {
        let stored = self.paths.set(target.slot(), path);
        self.notice = Some(format!("{}: {stored}", target.label()));
    }

    /// Folds dropped files into the decompile field. The platform hands over
    /// absolute paths, so a class / jar / folder can be dropped instead of typed.
    /// A single-value field means the last drop wins, and a drop is an intent to
    /// decompile: the path is submitted straight away, because no project, task
    /// or input screen stands in between (single-screen flow).
    fn apply_drop(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            let stored = self.paths.set(PathSlot::Decompile, &path);
            self.submit_decompile(stored);
        }
    }

    /// Opens what the process was launched with.
    ///
    /// This is the double-click entry: Windows starts the exe with the jar's path as
    /// its only argument, and the terminal equivalent is `--open <path>`. The paths go
    /// through [`Workbench::apply_drop`] rather than a second submission chain, so a
    /// jar arriving from the shell is classified, queued and reported exactly like one
    /// dragged onto the window (§5.4, single-screen flow).
    ///
    /// A launch, unlike a drag, arrives before the session's project does: `new` has
    /// only queued the read that will find or create it. Submitting into that gap
    /// registers the input against a project the store rejects, so the paths are held
    /// in [`Workbench::pending_open`] and [`Workbench::flush_pending_open`] releases
    /// them the moment a project exists to own them.
    ///
    /// No launch notice is written here on purpose. The runtime answers within the
    /// first message — project, then `running · <stage>` — and a sentence that is
    /// overwritten before the shell has painted once is decoration the user cannot
    /// read, not a report. An empty vector is the ordinary start and does nothing.
    pub fn open_startup_paths(&mut self, paths: Vec<PathBuf>) {
        if self.state.selected_project.is_some() {
            self.apply_drop(paths);
        } else {
            self.pending_open = paths;
        }
    }

    /// Releases launched paths now that a project exists to own them. Both places
    /// where `selected_project` goes from none to one call this, so the wait ends on
    /// the fact that makes a submission valid rather than on a timer (§5.4).
    fn flush_pending_open(&mut self) {
        if self.pending_open.is_empty() || self.state.selected_project.is_none() {
            return;
        }
        let paths = std::mem::take(&mut self.pending_open);
        self.apply_drop(paths);
    }

    // --- font fallback (TECH-019 §10.5) ---

    /// The host platform, for the shortcut labels and the font candidate list.
    /// `std::env::consts::OS` is the only platform name these tables are keyed
    /// by; nothing else about the host is assumed (§10.5).
    pub(crate) fn os(&self) -> &'static str {
        std::env::consts::OS
    }

    /// The query the find box holds, as the shell saw it. The field is a separate
    /// entity, so this is the only way to prove from outside that a keystroke
    /// moved the keyboard into it and that the value came back.
    #[must_use]
    pub fn find_query(&self) -> &str {
        &self.search
    }

    /// The text the decompile field holds, as the shell saw it. The only outside
    /// view of a submitted path, which is what lets a test prove that a path
    /// arriving from the command line reached the same field a drag writes (§13.1).
    #[must_use]
    pub fn decompile_field(&self) -> &str {
        self.paths.get(PathSlot::Decompile)
    }

    /// The task the shell is following. A launched path that only filled the field
    /// leaves this `None`, so this is the difference between "the argument arrived"
    /// and "the workbench is working on it" — the second half is what the reported
    /// bug was missing (§13.1).
    #[must_use]
    pub fn selected_task(&self) -> Option<&str> {
        self.state.selected_task.as_deref()
    }

    /// Launched paths that are still waiting for an owning project. Non-zero right
    /// after a launch is correct; non-zero once a project exists means the launch was
    /// dropped on the floor, which is the regression this counts (§5.4).
    #[must_use]
    pub fn pending_open_count(&self) -> usize {
        self.pending_open.len()
    }

    /// Whether the session has an owning project yet — the exact precondition a
    /// launched submission waits on, so a test has to be able to see it (§5.4).
    #[must_use]
    pub fn has_project(&self) -> bool {
        self.state.selected_project.is_some()
    }

    /// How many source tabs the shell has opened. This is the far end of the chain a
    /// double-click starts: a task that registered but never produced a readable file
    /// would still leave the reader staring at the open prompt (§5.6).
    #[must_use]
    pub fn open_tab_count(&self) -> usize {
        self.state.tabs.len()
    }

    /// Records what the font fallback decided, once. Failure is a report, never a
    /// panic — a host without any candidate font keeps gpui's own faces (§10.5).
    ///
    /// The registration itself already happened in `main` against the
    /// [`gpui::TextSystem`]; this shell only surfaces the outcome in the rail.
    pub fn report_fonts(&mut self, outcome: Installed) {
        if self.font_report.is_some() {
            return;
        }
        self.font_report = Some(match outcome {
            Installed::Extended { family } => format!("font fallback: {family}"),
            Installed::Builtin { reason } => format!("fonts: {reason}"),
        });
    }

    // --- command dispatch (TECH-019 §10.6) ---

    /// Performs one shortcut action. Every branch reports through `notice`, so a
    /// key press that cannot be honoured says so instead of doing nothing
    /// silently (§9.3).
    ///
    /// The routing is gpui's keymap, not a per-frame input poll: `commands`
    /// declares the bindings, `main` hands them to [`gpui::App::bind_keys`] and
    /// the shell listens for the resulting actions on its own key context.
    pub(crate) fn apply_action(&mut self, action: Command, cx: &mut App) {
        match action {
            Command::FindFocus => {
                if self.state.active_tab.is_none() {
                    self.notice = Some("no source tab is open to search".into());
                } else {
                    self.state.navigate(Page::SourceViewer);
                    // The overlay must exist before the caret can move into it, so
                    // raising the layer and focusing the field are one decision —
                    // otherwise ⌘F would focus a field the frame does not draw.
                    self.state.find_open = true;
                    self.focus_find = true;
                }
            }
            Command::FindNext | Command::FindPrev => {
                let forward = action == Command::FindNext;
                if self.search.is_empty() {
                    self.notice = Some(format!(
                        "type a search term first ({})",
                        commands::shortcut_label(Command::FindFocus, self.os())
                    ));
                } else if let Some(text) = self.source_text() {
                    // Borrowed through an `Rc`, never cloned: the text behind the
                    // cache is already the focused tab's (`search` resets with it).
                    match self.advance_search(&text.text, forward) {
                        Some(line) => {
                            self.locate(line);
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
            Command::CloseTab => match self.state.active_tab.clone() {
                Some(id) => self.drop_tab(&id, cx),
                None => self.notice = Some("no tab to close".into()),
            },
            Command::NextTab | Command::PrevTab => {
                let delta = if action == Command::NextTab { 1 } else { -1 };
                match self.state.cycle_tab(delta) {
                    Some(id) => {
                        self.reset_viewport(cx);
                        self.ensure_tab_loaded(&id);
                        self.state.open_unit(&id);
                    }
                    None => self.notice = Some("no source tab is open".into()),
                }
            }
            Command::Refresh => {
                let page = self.state.active_page;
                self.on_enter(page);
                self.notice = Some(format!("reloading {}", page.title()));
            }
            Command::CancelTask => match (self.state.busy, self.state.selected_task.clone()) {
                (true, Some(id)) => self.cancel_one(id),
                (false, _) => self.notice = Some("no task is running".into()),
                (true, None) => self.notice = Some("a task is running but none is selected".into()),
            },
            Command::CopyPath => {
                // A selection wins: ⌘C is asked for over the text the reader pointed
                // at. Only when nothing is selected does the shortcut fall back to
                // the page's path field, which is what it has always copied (§10.6).
                let selected = self.selected_text();
                if !selected.is_empty() {
                    let characters = selected.chars().count();
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(selected));
                    self.notice = Some(format!("copied {characters} characters"));
                    return;
                }
                let Some(target) = PickTarget::for_page(self.state.active_page) else {
                    self.notice = Some(format!(
                        "{} has no path field to copy",
                        self.state.active_page.title()
                    ));
                    return;
                };
                let text = self.paths.get(target.slot()).to_string();
                if text.is_empty() {
                    self.notice = Some(format!("{} is empty", target.label()));
                } else {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                    self.notice = Some(format!("copied {}: {text}", target.label()));
                }
            }
            Command::PastePath => {
                let Some(target) = PickTarget::for_page(self.state.active_page) else {
                    self.notice = Some(format!(
                        "{} has no path field to paste",
                        self.state.active_page.title()
                    ));
                    return;
                };
                // gpui hands clipboard gestures to the focused widget, so a workbench
                // paste only ever reaches this branch when no field owns it. The text
                // is read here rather than passed in by an event.
                let pasted = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .filter(|text| !text.trim().is_empty());
                match pasted {
                    Some(text) => {
                        let stored = self.paths.paste(target.slot(), &text);
                        self.notice = Some(format!("{}: {stored}", target.label()));
                    }
                    None => self.notice = Some("clipboard holds no path".into()),
                }
            }
        }
    }

    /// Moves the viewport so line `line` (1-based) sits near the top of the editor
    /// and marks it as the line the reader asked for (M6-WF-02, M6-WF-03).
    ///
    /// The target is recorded, not merely turned into an offset. A locate can be
    /// asked for against a file whose source is still on a worker, and gpui drops a
    /// scroll request whose list has not been laid out yet; recording the line lets
    /// [`Workbench::apply_locate`] run again the moment its lines exist.
    pub(crate) fn locate(&mut self, line: usize) {
        self.located = Some(line);
        self.apply_locate();
    }

    /// Re-derives the viewport from [`Workbench::located`] against the lines the
    /// focused file actually has.
    pub(crate) fn apply_locate(&mut self) {
        let Some(line) = self.located else {
            return;
        };
        let total = self.body.as_ref().map_or(0, |body| body.text.line_count());
        self.first_row = locate_top(line, total);
        self.pending_scroll = Some(self.first_row);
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
        // Artifact ids are unique per task, so the previous task's answers cannot be
        // reused — carrying them over would draw one jar's folders over another's
        // files.
        self.source_packages.clear();
        self.package_scan = PackageScan::Idle;
        let services = Arc::clone(&self.services);
        self.spawn(move || Loaded::ArtifactIndex(view::source_artifacts(&services, &task_id)));
    }

    /// Asks every source file of the selected task which package it declares.
    ///
    /// The read is IO, so it goes to the loader thread and never to a repaint
    /// (§7.1); one message carries the whole task's answers rather than one per file,
    /// because 233 arrivals would each ask for a repaint of the same tree.
    fn scan_source_packages(&mut self) {
        let Some(task_id) = self.task_id() else {
            return;
        };
        if !matches!(&self.artifact_index, ViewState::Ready(rows) if !rows.is_empty()) {
            return;
        }
        self.package_scan = PackageScan::Reading;
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            Loaded::Packages(
                task_id.to_string(),
                view::scan_source_packages(&services, &task_id),
            )
        });
    }

    /// Which file of the loaded index holds the class the reader clicked, when a
    /// widened submission named one (§5.7).
    ///
    /// A generated source is filed under its *simple* type name — `Counter.java`, not
    /// `com.example.util.Counter.java` — so the match runs through
    /// [`view::source_matches_class`], which also lets an outer class answer for its
    /// `$Nested` members. When two packages hold that name, the tie is broken by the
    /// package the file itself declared, read off its own bytes; nothing is decided by
    /// preferring one over the other.
    fn origin_hit(&self) -> OriginHit {
        let Some(origin) = self.pending_origin.as_deref() else {
            return OriginHit::None;
        };
        let ViewState::Ready(rows) = &self.artifact_index else {
            // The index is still on a worker, and its arrival runs this again.
            return OriginHit::Waiting;
        };
        let hits: Vec<(ArtifactId, String)> = rows
            .iter()
            .filter(|(_, name)| view::source_matches_class(name, origin))
            .cloned()
            .collect();
        match hits.as_slice() {
            [] => OriginHit::Absent,
            [only] => OriginHit::One(only.0.clone(), only.1.clone()),
            many => {
                // More than one file carries the type name, so only the package each
                // one declared separates them; before that read lands, an answer would
                // be a coin flip (§9.3).
                if matches!(self.package_scan, PackageScan::Idle | PackageScan::Reading) {
                    return OriginHit::Waiting;
                }
                let Some((package, _simple)) = origin.rsplit_once('.') else {
                    // A name with no package left has nothing to separate them with.
                    return OriginHit::Absent;
                };
                let mut agreed = many
                    .iter()
                    .filter(|(id, _)| {
                        matches!(
                            self.source_packages.get(id.as_str()),
                            Some(PackageClaim::Declared(declared)) if *declared == package
                        )
                    })
                    .cloned();
                let Some(chosen) = agreed.next() else {
                    return OriginHit::Absent;
                };
                // Two files still claim the same package and name: no way to tell them
                // apart, so the ordinary first file takes over.
                if agreed.next().is_some() {
                    return OriginHit::Absent;
                }
                OriginHit::One(chosen.0, chosen.1)
            }
        }
    }

    /// Lands the editor on the class the reader clicked.
    ///
    /// Returns whether a file was opened. A request that cannot be settled gives up on
    /// the spot and falls back to the default first file, because the clicked class may
    /// simply have produced no source, and an empty editor explains nothing while a
    /// wrong file at least shows what the run generated (§9.3).
    fn reveal_origin(&mut self, app: &mut App) -> bool {
        match self.origin_hit() {
            OriginHit::None | OriginHit::Waiting => false,
            OriginHit::One(id, name) => {
                self.pending_origin = None;
                self.open_source_tab(id.as_str(), &name, app);
                true
            }
            OriginHit::Absent => {
                self.pending_origin = None;
                self.open_first_source(app)
            }
        }
    }

    /// Opens the index's first file, which is how the single-screen flow has always
    /// reached a source without a second click (§5.6). Guarded on there being no tab
    /// yet, so a reader who is already reading something keeps it.
    fn open_first_source(&mut self, app: &mut App) -> bool {
        if !self.state.tabs.is_empty() {
            return false;
        }
        let first = match &self.artifact_index {
            ViewState::Ready(rows) => rows.first().cloned(),
            _ => None,
        };
        if let Some((id, name)) = first {
            self.open_source_tab(id.as_str(), &name, app);
            return true;
        }
        false
    }

    /// Opens (or focuses) a source tab and makes the viewer active; loading a
    /// tab the first time runs off the UI thread (M6-WF-01, TECH-013 §13.2).
    pub(crate) fn open_source_tab(&mut self, artifact_id: &str, label: &str, app: &mut App) {
        let switched = self.state.active_tab.as_deref() != Some(artifact_id);
        let created = self.state.open_tab(artifact_id, label);
        if switched {
            self.reset_viewport(app);
        }
        self.state.navigate(Page::SourceViewer);
        if created || !self.tab_content.contains_key(artifact_id) {
            self.ensure_tab_loaded(artifact_id);
        }
        // The file the editor shows is the file the tree reveals. Its source is
        // already paid for, so opening its node costs nothing and the reader does
        // not have to click twice to see what the outline section used to show.
        self.state.open_unit(artifact_id);
    }

    /// Opens a file the tree is listing types for and lands the editor on one of
    /// its lines.
    ///
    /// The rows under a file come out of its already-read source, so this only has
    /// to focus the tab and move the viewport — no second fetch, and a click on a
    /// member of a file that is not showing costs one frame (§7.1).
    pub(crate) fn reveal_line(
        &mut self,
        artifact_id: &str,
        label: &str,
        line: usize,
        app: &mut App,
    ) {
        self.open_source_tab(artifact_id, label, app);
        self.adopt_source(artifact_id);
        self.locate(line);
    }

    /// Asks for one file's source so the tree can list what it declares.
    ///
    /// Called on the transition into *open*, never from a repaint: reading a class's
    /// source is IO, and a geometry change may not trigger it (§7.1). A file whose
    /// outline is cached or still on a worker is left alone; a failed one is retried,
    /// because reopening it is the reader asking again.
    pub(crate) fn ensure_unit_outline(&mut self, artifact_id: &str) {
        if self.tab_outlines.contains_key(artifact_id) {
            // A tab that has since read the file answers the question outright, and
            // any older failure with it.
            self.outline_reads.remove(artifact_id);
            return;
        }
        if self.outline_reads.get(artifact_id) == Some(&OutlineRead::Reading) {
            return;
        }
        self.outline_reads
            .insert(artifact_id.to_string(), OutlineRead::Reading);
        let services = Arc::clone(&self.services);
        let id = ArtifactId::from(artifact_id);
        let key = artifact_id.to_string();
        self.spawn(move || Loaded::Outline(key, view::present_source(&services, &id)));
    }

    /// Removes one tab and everything the render surface cached for it.
    ///
    /// `⌘W` and a tab's own close box both land here, so closing a tab that is
    /// *not* focused cannot leave its source or markers behind. The viewport belongs
    /// to the focused file, so only losing the focus resets it: shutting a background
    /// tab must not wipe a search the user still sees, and closing the last tab has
    /// to drop the body — otherwise the breadcrumb would keep naming a file no tab
    /// has open (§9.3).
    pub(crate) fn drop_tab(&mut self, artifact_id: &str, cx: &mut App) {
        let was_active = self.state.active_tab.as_deref() == Some(artifact_id);
        self.forget_tab(artifact_id);
        let remains = self.state.close_tab(artifact_id).is_some();
        if was_active {
            self.reset_viewport(cx);
        }
        self.notice = Some(if remains {
            "tab closed".into()
        } else {
            "all tabs closed".into()
        });
    }

    /// Drops everything the render surface cached for one closed tab. The strip
    /// itself is not touched — closing the tab is [`Workbench::drop_tab`]'s and the
    /// batch menu's own decision, and a stale `SourceBody` reachable by re-opening
    /// the same artifact id would be a file the reader never asked for (§9.3).
    fn forget_tab(&mut self, artifact_id: &str) {
        self.tab_content.remove(artifact_id);
        self.tab_markers.remove(artifact_id);
        // A file the reader has open in the tree is showing types that came out of
        // this cache; dropping them would leave the row claiming the file declares
        // nothing. Only a closed node's copy goes with its tab.
        if !self.state.unit_open(artifact_id) {
            self.tab_outlines.remove(artifact_id);
            self.outline_reads.remove(artifact_id);
        }
    }

    /// Opens the editor-tab context menu on one tab, at the pointer.
    ///
    /// No `cx.notify()` anywhere in this group of methods: a repaint is what the
    /// press that called them already schedules (`widgets::press`, §6.3).
    pub(crate) fn open_tab_menu(&mut self, artifact_id: &str, at: Point<Pixels>) {
        self.context_menu = Some(TabMenu {
            artifact: artifact_id.to_string(),
            at,
        });
    }

    pub(crate) fn close_tab_menu(&mut self) {
        self.context_menu = None;
    }

    /// The rows the open tab menu draws.
    ///
    /// Read from the strip rather than from anything captured at press time: the
    /// menu's shape is a question about *now* (how many tabs, which one is focused),
    /// and a number remembered from the right-click could describe a strip that no
    /// longer exists. An id that has since been closed draws nothing (§12.2).
    #[must_use]
    pub fn context_menu_rows(&self) -> Vec<menu::Entry> {
        let Some(target) = self.context_menu.as_ref() else {
            return Vec::new();
        };
        let open = self.state.tabs.len();
        let index = self
            .state
            .tabs
            .iter()
            .position(|tab| tab.artifact_id == target.artifact);
        let focused = self.state.active_tab.as_deref() == Some(target.artifact.as_str());
        index.map_or_else(Vec::new, |index| menu::tab_entries(open, index, focused))
    }

    /// Runs one row of the tab menu against the tab the menu was opened on.
    ///
    /// 关闭 goes through [`Workbench::drop_tab`] rather than a second copy of it,
    /// so the menu row, the tab's own close box and ⌘W cannot drift into three
    /// different kinds of close (§10.6). The batch closes mutate the strip in
    /// `state` first and then drop the caches those tabs owned; the viewport only
    /// resets when the focus actually moved, because a reader who closes the tabs
    /// to the right of the one they are reading is still reading it.
    pub(crate) fn apply_tab_command(
        &mut self,
        artifact_id: &str,
        command: menu::TabCommand,
        cx: &mut App,
    ) {
        self.context_menu = None;
        let before = self.state.active_tab.clone();
        let closed = match command {
            menu::TabCommand::Close => {
                self.drop_tab(artifact_id, cx);
                return;
            }
            menu::TabCommand::CloseOthers => self.state.close_other_tabs(artifact_id),
            menu::TabCommand::CloseToRight => self.state.close_tabs_to_right(artifact_id),
            menu::TabCommand::CloseAll => self.state.close_all_tabs(),
        };
        if closed.is_empty() {
            return;
        }
        for id in &closed {
            self.forget_tab(id);
        }
        if self.state.active_tab != before {
            self.reset_viewport(cx);
        }
        self.notice = Some(format!("{} tabs closed", closed.len()));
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

    /// Resets the viewer viewport when the focused tab changes (M6-WF-02). The
    /// source cache belongs to the previous tab, so it goes with it.
    pub(crate) fn reset_viewport(&mut self, app: &mut App) {
        self.first_row = 0;
        // The located band belongs to the file that was focused, exactly like the
        // search below it: a tab switch that left it behind would mark a line of
        // the *new* file the reader never asked for (§9.3).
        self.located = None;
        self.search.clear();
        self.search_applied.clear();
        self.search_hits.clear();
        self.search_pos = 0;
        self.set_body(None);
        self.pending_scroll = Some(0);
        // The query text lives in the field entity, so it has to be cleared there
        // rather than in the shell's copy — otherwise the next tab would inherit
        // a search the user can still see but that no longer runs.
        self.find_input
            .update(app, |field, cx| field.set_value("", cx));
    }

    /// The focused source's text as a shared handle, so a search can read it
    /// without copying a 30k-line string (M6-WF-02 render budget).
    #[must_use]
    pub(crate) fn source_text(&self) -> Option<Rc<SourceText>> {
        self.body.as_ref().map(|body| Rc::clone(&body.text))
    }

    // --- source selection (JRX-TECH-013 §2.3) ---

    /// The `(line, column)` a window point selects, clamped into the document.
    ///
    /// `uniform_list` paints row `i` at `bounds.top() + offset.y + i * SOURCE_ROW`,
    /// and the offset runs *negative* as the reader scrolls down. That arithmetic is
    /// the only way to answer here: gpui 0.2.2 fills a scroll handle's
    /// `child_bounds` only for a div that tracks its own handle, and a uniform
    /// list's rows do not, so there is no per-row rect to test against.
    ///
    /// A point under the last row selects the last row's end rather than nothing —
    /// the editor floor below the text belongs to the file, and a reader who drags
    /// off the bottom means to take the tail with them. `None` means there is no
    /// text to place a caret in at all: no body, or an empty file.
    #[must_use]
    pub(crate) fn place_at(
        &self,
        at: Point<Pixels>,
        window: &mut Window,
    ) -> Option<(usize, usize)> {
        let (bounds, offset) = {
            let state = self.source_scroll.0.borrow();
            (state.base_handle.bounds(), state.base_handle.offset())
        };
        if bounds.is_empty() || at.y < bounds.top() {
            return None;
        }
        let total = self.body.as_ref()?.text.line_count();
        if total == 0 {
            return None;
        }
        let scrolled = at.y - bounds.top() - offset.y;
        let line = (scrolled / SOURCE_ROW)
            .floor()
            .max(0.0_f32)
            .min((total - 1) as f32) as usize;
        let column = self.column_at(line, at.x, window);
        Some((line, column))
    }

    /// The x at which line `line`'s text begins.
    ///
    /// The row is `pad · mark · gap · gutter · gap · text` ([`crate::pages`]), so
    /// the gutter is measured with the same shaping the row paints with rather than
    /// estimated from the font size — a guessed width would put the caret one
    /// character off at the left edge of every row (§9.3).
    #[must_use]
    pub(crate) fn text_left(&self, line: usize, window: &mut Window) -> Pixels {
        let (bounds, offset) = {
            let state = self.source_scroll.0.borrow();
            (state.base_handle.bounds(), state.base_handle.offset())
        };
        let gutter = format!("{:>4}", line + 1);
        let run = TextRun {
            len: gutter.len(),
            font: theme::font_for(&window.text_style(), true),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = window
            .text_system()
            .shape_line(gutter.into(), pt(text::MONO_MD), &[run], None)
            .width;
        let lead = bounds.left()
            + pt(space::XS)
            + widgets::MARK_SM
            + pt(space::XS)
            + width
            + pt(space::XS);
        lead + offset.x
    }

    /// The byte column of line `line` under window x. Past the end of the text
    /// returns the text's own length, which is what a click to the right of a short
    /// row has to mean: the row is padded, not full of spaces.
    #[must_use]
    pub(crate) fn column_at(&self, line: usize, x: Pixels, window: &mut Window) -> usize {
        let text: String = match self.body.as_ref() {
            Some(body) => body.text.line(line).to_owned(),
            None => return 0,
        };
        if text.is_empty() {
            return 0;
        }
        let left = self.text_left(line, window);
        let font = theme::font_for(&window.text_style(), true);
        let run = TextRun {
            len: text.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window.text_system().shape_line(
            text.clone().into(),
            pt(text::MONO_MD),
            std::slice::from_ref(&run),
            None,
        );
        shaped.closest_index_for_x(x - left).min(text.len())
    }

    /// Plants a selection at a press: a double click takes the word under the
    /// pointer, anything else a caret the next drag will run out from.
    pub(crate) fn select_at(&mut self, line: usize, column: usize, double: bool) {
        let text = self
            .body
            .as_ref()
            .map(|body| body.text.line(line).to_owned())
            .unwrap_or_default();
        self.selection = Some(if double {
            Selection::word(line, &text, column)
        } else {
            Selection::caret(line, column)
        });
        self.dragging = !double;
    }

    /// Runs the drag's focus to a new point. Ignored unless a drag is under way,
    /// so a plain hover cannot move a band the reader has already let go of.
    pub(crate) fn extend_selection(&mut self, line: usize, column: usize) {
        if !self.dragging {
            return;
        }
        // The anchor has to survive the move, so the focus is replaced rather than
        // the whole selection rebuilt — `Selection::caret` would drop the anchor.
        if let Some(current) = self.selection.as_mut() {
            current.focus = Anchor::new(line, column);
        }
    }

    pub(crate) fn end_drag(&mut self) {
        self.dragging = false;
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selection = None;
        self.dragging = false;
    }

    /// The selected text, read out of the live generation.
    ///
    /// Re-derived on every ⌘C rather than stored, so a copy cannot hand over the
    /// text that happened to be under the band when the drag ended (§9.3).
    #[must_use]
    pub(crate) fn selected_text(&self) -> String {
        let (Some(selection), Some(body)) = (self.selection, self.body.as_ref()) else {
            return String::new();
        };
        if selection.is_empty() {
            return String::new();
        }
        let (start, end) = (selection.start().line, selection.end().line);
        let lines: Vec<&str> = (start..=end).map(|line| body.text.line(line)).collect();
        selection.text(&lines)
    }

    /// Adopts a tab's loaded model as the render-side generation, so the body can
    /// paint it from a borrow instead of a clone.
    ///
    /// The *only* place a generation is built outside [`Loaded::Source`]: a tab
    /// that was already loaded when it gained focus has no fresh message to
    /// handle, and re-querying it would refetch bytes the crate already holds.
    /// The lexer checkpoints start empty, so the cache is genuinely new.
    pub(crate) fn adopt_source(&mut self, id: &str) {
        if self.body.as_ref().is_some_and(|body| body.id == id) {
            return;
        }
        let text = match self.tab_content.get(id) {
            Some(ViewState::Ready(view)) => SourceText::new(view),
            _ => return,
        };
        let markers = self.tab_markers.get(id).cloned().unwrap_or_default();
        self.set_body(Some(SourceBody::from_text(
            id,
            text,
            &markers,
            self.search_hits.clone(),
        )));
    }

    /// Installs the render-side source generation, and nothing else.
    ///
    /// Every assignment of [`Workbench::body`] runs through here, because a
    /// selection is a pair of places *inside one generation's text*: a band left
    /// standing over a reload would highlight characters the reader never pointed
    /// at, and ⌘C would hand over a slice of the wrong file (§9.3). A tab switch
    /// reaches this method the same way, through [`Workbench::adopt_source`].
    fn set_body(&mut self, body: Option<SourceBody>) {
        self.body = body;
        self.selection = None;
        self.dragging = false;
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
            // The hit marks shown in the row gutter are part of the generation.
            if let Some(body) = self.body.as_mut() {
                body.hits = self.search_hits.clone();
            }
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
                self.locate(line);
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

    /// Writes the whole task out under the export directory, one folder per package
    /// segment, which is the shape a decompiler's output has to have to be compiled
    /// again (§5.8).
    ///
    /// The directory is the one the reader picked, never a location invented here; an
    /// empty field is reported rather than guessed at.
    pub(crate) fn export_task(&mut self) {
        let Some(task_id) = self.task_id() else {
            self.notice = Some("还没有可导出的任务".into());
            return;
        };
        let dir = self.paths.export_dir.trim().to_string();
        if dir.is_empty() {
            self.notice = Some("先选择一个导出目录".into());
            return;
        }
        self.notice = Some("正在导出整个任务…".into());
        let services = Arc::clone(&self.services);
        self.spawn(move || {
            Loaded::TaskExport(view::export_task_sources(
                &services,
                &task_id,
                Path::new(&dir),
            ))
        });
    }

    pub(crate) fn submit_decompile(&mut self, source_path: String) {
        let spec = DecompileSpec {
            project_id: self.project_id().to_string(),
            source: detect_input_source(Path::new(&source_path)),
            options: self.options,
        };
        // A new intent supersedes whatever the previous submission was still waiting
        // to reveal: the worker answers with a fresh `InputPlaced`, and an archive or
        // directory answers with none, so the old request must not outlive this call
        // (§5.7).
        self.pending_origin = None;
        self.runner.submit_decompile(spec);
    }

    /// The single-screen entry point: pick a class / jar / war / zip / directory
    /// and decompile it immediately. The owning project and the input
    /// registration stay behind the submission (`TaskRunner::drive`), so the
    /// user never sees a project, task or input concept.
    ///
    /// The dialog answer arrives through [`Loaded::Picked`], which is where the
    /// submission happens — nothing is guessed at before the user has chosen.
    pub(crate) fn open_and_decompile(&mut self, target: PickTarget, cx: &mut App) {
        self.browse(target, cx);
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
            Page::SourceViewer => {
                // The tree lists one task's files. With no task yet, asking for the
                // index would only record "no task selected", so the task list is
                // fetched first and its arrival adopts the newest terminal task
                // above (§6.3: the ask runs off the UI thread).
                if self.state.selected_task.is_none() {
                    self.reload_tasks();
                } else {
                    self.load_artifact_index();
                    // The explorer groups its files by the package the engine
                    // reported, and that fact lives on the class rows rather than on
                    // the artifact list (§5.6, §5.8).
                    self.load_result();
                }
            }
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

    /// The shell's chrome as gpui colours: the six floors, their hairlines and the
    /// ink each one carries, resolved once per frame from [`Workbench::palette`].
    ///
    /// The four chrome surfaces this module draws read their background, border and
    /// ink from here rather than re-deriving `fill(p.…)` at each call site, so a
    /// floor can be renamed in the token table without one surface quietly keeping
    /// the old colour.
    #[must_use]
    pub(crate) fn chrome(&self) -> theme::ChromeColors {
        theme::ChromeColors::new(self.palette())
    }

    /// The field colours the current palette resolves to, handed to every
    /// [`TextInput`] so a theme switch cannot leave a box in the old colours.
    #[must_use]
    pub(crate) fn field_colors(&self) -> theme::FieldColors {
        theme::FieldColors::new(self.palette())
    }

    /// The lifecycle label the status rail reports. It is read from the shared
    /// context, never inferred (§6.3).
    #[must_use]
    pub(crate) fn lifecycle_label(&self) -> String {
        format!("{:?}", self.context.lifecycle.state())
    }

    /// The viewport the source pane is actually showing, read back from the list
    /// handle so the wheel, the paging buttons and a locate all agree (M6-WF-02).
    ///
    /// `UniformListScrollHandle::logical_scroll_top_index` is a `test-support`
    /// only API, so the same figure is taken from the handle's public base
    /// state; the deferred request wins because it is what the next layout obeys.
    #[must_use]
    pub(crate) fn top_row(&self) -> usize {
        let state = self.source_scroll.0.borrow();
        state
            .deferred_scroll_to_item
            .as_ref()
            .map(|deferred| deferred.item_index)
            .unwrap_or_else(|| state.base_handle.logical_scroll_top().0)
    }

    /// What the single screen would paint this frame, as data (§9.3). This is the
    /// headless stand-in for counting draw commands: the three states stay
    /// distinguishable and a loaded source really reaches the body. Public
    /// because the render contract is what an out-of-crate test may assert — the
    /// element tree itself has no observable surface in gpui 0.2.2.
    #[must_use]
    pub fn body_plan(&self) -> BodyPlan {
        if self.state.busy {
            return BodyPlan::Running {
                notice: self.notice.clone(),
            };
        }
        // Counted through a borrow: the index can hold one entry per generated
        // class, and a plan that cloned it would cost more than the frame it
        // describes.
        let classes = match &self.artifact_index {
            ViewState::Ready(rows) if !rows.is_empty() => rows.len(),
            ViewState::Error(_) => return BodyPlan::Idle { error: true },
            _ => return BodyPlan::Idle { error: false },
        };
        let total = self.body.as_ref().map_or(0, |body| body.text.line_count());
        let top = self.first_row.min(total);
        BodyPlan::Loaded {
            classes,
            selected: self.state.active_tab.clone(),
            rows: total.saturating_sub(top).min(SOURCE_PAGE_ROWS),
        }
    }

    /// Which columns the frame lays out, as data.
    ///
    /// The three independent decisions the VS Code skeleton is built from — the
    /// explorer column, the panel's tab, the strip's width — read back rather
    /// than inferred from the element tree, which gpui 0.2.2 exposes to nobody.
    /// Same contract shape as [`Workbench::body_plan`]: a headless test can state
    /// the layout the shell will produce.
    #[must_use]
    pub fn layout_plan(&self) -> (bool, Option<BottomTab>, usize) {
        (
            self.state.sidebar_open,
            self.state.bottom_tab,
            self.state.tabs.len(),
        )
    }

    /// The editor strip's contents, in open order, as
    /// `(artifact id, label, is active)`.
    ///
    /// The active flag is compared against [`DesktopState::active_tab`] instead of
    /// against the render-side cache, so the strip cannot highlight a tab the body
    /// has already moved on from (§9.3).
    #[must_use]
    pub fn tab_bar_model(&self) -> Vec<(String, String, bool)> {
        self.state
            .tabs
            .iter()
            .map(|tab| {
                (
                    tab.artifact_id.clone(),
                    tab.label.clone(),
                    self.state.active_tab.as_deref() == Some(tab.artifact_id.as_str()),
                )
            })
            .collect()
    }

    /// The breadcrumb's hops: `package › type › file`.
    ///
    /// Only what the data reports appears. A class in the default package has no
    /// package and a source with no declaration has no type, so those hops drop out
    /// instead of showing an empty slot the outline never claimed (§9.3). The type
    /// is the file's *first* declared type, because the pane has no caret to pick a
    /// deeper hop from — anything more precise would be invented.
    #[must_use]
    pub fn breadcrumb(&self) -> Vec<String> {
        let mut hops = Vec::new();
        if let Some(outline) = self
            .state
            .active_tab
            .as_deref()
            .and_then(|id| self.tab_outlines.get(id))
            .and_then(|types| types.first())
        {
            if !outline.package.trim().is_empty() {
                hops.push(outline.package.clone());
            }
            if !outline.name.trim().is_empty() {
                hops.push(outline.name.clone());
            }
        }
        if let Some(body) = self.body.as_ref() {
            hops.push(body.text.display_name.clone());
        }
        hops
    }

    /// The bottom panel's tab strip, in painted order.
    ///
    /// Spelled once because the strip and the 视图 menu's panel rows have to name the same
    /// views in the same order; `the_menu_and_the_panel_strip_offer_the_same_views` asserts
    /// that against [`crate::menu::entries`], so a tab added to one side cannot be forgot
    /// on the other (§6.2, §9.3).
    ///
    /// [`BottomTab::SourceMap`] stays out even though the state model carries it: the
    /// source-map positioning rules (DT-012) are about where a finding anchors, while a
    /// tab would advertise a list of mappings no query in this single-screen flow ever
    /// runs, and an empty panel about data nobody loaded is the one thing §12.2 forbids.
    #[must_use]
    pub(crate) fn panel_tabs() -> [BottomTab; 3] {
        [
            BottomTab::Diagnostics,
            BottomTab::Output,
            BottomTab::Recovery,
        ]
    }

    /// What the bottom panel's diagnostics tab would show, as data (§9.3).
    ///
    /// The `Recovery` tab is deliberately not modelled here: it lists the focused
    /// source's own inline markers, which the body already holds and the panel only
    /// projects, so there is no separate load state that could start lying. This
    /// plan is the one that reads a view state a background loader can fail to
    /// fill, and an `Error` there must never collapse into `Empty`.
    #[must_use]
    pub fn panel_plan(&self) -> PanelPlan {
        if self.state.bottom_tab.is_none() {
            return PanelPlan::Hidden;
        }
        match &self.diagnostics {
            ViewState::Loading => PanelPlan::Loading,
            ViewState::Error(message) => PanelPlan::Error {
                message: message.clone(),
            },
            ViewState::Idle | ViewState::Empty => PanelPlan::Empty,
            ViewState::Ready(rows) => {
                if rows.is_empty() {
                    return PanelPlan::Empty;
                }
                let (errors, warnings) = severity_counts(rows);
                PanelPlan::Ready {
                    rows: rows.len(),
                    errors,
                    warnings,
                }
            }
        }
    }

    /// The explorer's package tree, flattened to the rows it paints.
    ///
    /// Files come from the artifact index and each one's package from its own source
    /// header, read once per task by [`Workbench::scan_source_packages`] — the
    /// artifact list carries no path by design (§5.8), and the generated file states
    /// its package anyway, so no stored result is needed to group it. A task whose
    /// class rows were never published still opens as a tree.
    ///
    /// Types and members are read out of the outline cache, which only holds a file
    /// the reader has opened, so building the list costs no IO of its own — a closed
    /// file contributes a single row however much it declares.
    #[must_use]
    pub fn explorer_rows(&self) -> Vec<ExplorerRow> {
        let files: &[(ArtifactId, String)] = match &self.artifact_index {
            ViewState::Ready(rows) => rows.as_slice(),
            _ => &[],
        };
        if files.is_empty() {
            return Vec::new();
        }
        let entries = package_paths(files, &self.source_packages);
        let cx = TreeContext {
            outlines: &self.tab_outlines,
            reads: &self.outline_reads,
            state: &self.state,
            active: self.state.active_tab.as_deref(),
        };
        let mut rows = Vec::with_capacity(entries.len());
        flatten_tree(&entries, &cx, &mut rows);
        rows
    }

    /// The explorer's section heading: the file name of the input the tree came out
    /// of, which is the role VS Code gives the open folder's name (§6.2).
    ///
    /// The path is the one picked or typed for the last decompile (§5.1) and only its
    /// last component is shown, because a 260px column cannot carry a full path and the
    /// view title above already says which view this is. With no input named the header
    /// admits it instead of borrowing a name from somewhere else (§9.3).
    #[must_use]
    pub(crate) fn explorer_root(&self) -> String {
        let raw = self.paths.decompile.trim();
        if raw.is_empty() {
            return "无打开的文件夹".to_owned();
        }
        Path::new(raw).file_name().map_or_else(
            || raw.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// Whether the explorer's file section has nothing to list, as data (§9.3).
    ///
    /// The same test the row builder makes, stated once, so the empty column and the
    /// tree above it cannot disagree about whether a folder is showing.
    #[must_use]
    pub(crate) fn explorer_is_empty(&self) -> bool {
        !matches!(&self.artifact_index, ViewState::Ready(rows) if !rows.is_empty())
    }

    /// Folds every node of the tree, the explorer's `全部折叠` icon.
    ///
    /// The node set comes from the same two caches the tree is built from — the package
    /// claims of the index and the outlines already read — so it also covers nodes
    /// hidden *inside* a closed parent: reopening a package afterwards does not reveal a
    /// type that is still expanded. Nothing is queried, so the press stays a geometry
    /// change (§7.1).
    pub(crate) fn collapse_explorer_tree(&mut self) {
        let files: &[(ArtifactId, String)] = match &self.artifact_index {
            ViewState::Ready(rows) => rows.as_slice(),
            _ => &[],
        };
        let mut keys: Vec<String> = package_paths(files, &self.source_packages)
            .into_iter()
            .map(|(_, _, package)| package_key(&package))
            .collect();
        keys.sort();
        keys.dedup();
        for (artifact_id, types) in &self.tab_outlines {
            for class in types {
                keys.push(type_key(artifact_id, class.line));
            }
        }
        self.state.collapse_all(&keys);
    }

    /// Why the tree may be painting files with no package above them, as data
    /// (§9.3).
    ///
    /// Silence here would read as "this jar has no packages", which is a claim about
    /// the artifact rather than about this workbench's own load state.
    #[must_use]
    pub(crate) fn explorer_note(&self) -> Option<String> {
        if !matches!(&self.artifact_index, ViewState::Ready(rows) if !rows.is_empty()) {
            return None;
        }
        match &self.package_scan {
            // An index that arrived without a scan means the shell never asked; the
            // files are real, so they list, flat and labelled as such.
            PackageScan::Idle => Some("还没读过这些文件的内容，文件按根目录平铺".to_owned()),
            PackageScan::Reading => {
                Some("正在读取每个源文件自己声明的包名，文件暂未分组".to_owned())
            }
            PackageScan::Failed(message) => {
                Some(format!("包名读取失败，文件按根目录平铺：{message}"))
            }
            PackageScan::Ready => {
                // Every file has now been asked. A source that answered "no package"
                // is the default package and belongs at the root with no apology, so
                // only the files that could not be read at all are worth naming.
                let unreadable = self
                    .source_packages
                    .values()
                    .filter(|claim| **claim == PackageClaim::Unreadable)
                    .count();
                (unreadable > 0).then(|| format!("{unreadable} 个文件读不出包名，按根目录平铺"))
            }
        }
    }

    /// What the file section says when it holds no file rows, as data (§9.1, §9.3).
    ///
    /// The four load states get four sentences. Collapsing them into "没有已生成的源文
    /// 件" would make a workbench that never asked, or one whose ask failed, claim that
    /// the jar produced nothing — a statement about the artifact the shell has no
    /// evidence for.
    #[must_use]
    pub(crate) fn explorer_empty_line(&self) -> Option<String> {
        // The untouched start of a session never asked for an index at all, so the
        // task list is the honest thing to report on. Once anything has been asked —
        // or opened — the index state carries the explanation.
        let cold_start = self.state.selected_task.is_none()
            && self.state.tabs.is_empty()
            && matches!(&self.artifact_index, ViewState::Idle);
        if cold_start {
            return match &self.tasks {
                ViewState::Loading => Some("正在读取任务列表…".to_owned()),
                ViewState::Error(message) => Some(format!("任务列表读取失败：{message}")),
                ViewState::Empty => Some("还没有反编译过任何输入".to_owned()),
                _ => Some("尚未选择任务".to_owned()),
            };
        }
        match &self.artifact_index {
            ViewState::Loading => Some("正在读取源文件清单…".to_owned()),
            ViewState::Error(message) => Some(format!("源文件清单读取失败：{message}")),
            ViewState::Empty | ViewState::Ready(_) => Some("没有已生成的源文件".to_owned()),
            ViewState::Idle => None,
        }
    }

    /// Opens or closes one package node. The press repaints through
    /// [`widgets::press`], so only the row set changes — no data is re-read, which
    /// is the §7.1 rule that a control changing geometry must not trigger IO.
    pub(crate) fn toggle_explorer_package(&mut self, package: &str) {
        self.state.toggle_node(&package_key(package));
    }

    /// Opens or closes one source file, asking for its source on the way in.
    ///
    /// This is the only fold in the tree that can cost a read, and it asks once per
    /// opening rather than per repaint: closing a file again leaves the outline
    /// cached, so reopening it is free.
    pub(crate) fn toggle_explorer_unit(&mut self, artifact_id: &str) {
        if self.state.toggle_unit(artifact_id) {
            self.ensure_unit_outline(artifact_id);
        }
    }

    /// Opens or closes one type's member list. Free either way — the fields and
    /// methods came out of the same read that produced the type.
    pub(crate) fn toggle_explorer_type(&mut self, artifact_id: &str, line: usize) {
        self.state.toggle_node(&type_key(artifact_id, line));
    }

    /// The `行 N–M / 总行` readout of the source viewport, or nothing at all when
    /// no source is showing. The range is the page the list can scroll to, not the
    /// handful of rows currently on screen — the figure the wheel agrees with.
    #[must_use]
    pub(crate) fn line_readout(&self) -> Option<String> {
        let total = self.body.as_ref().map_or(0, |body| body.text.line_count());
        if total == 0 {
            return None;
        }
        let top = self.top_row().min(total.saturating_sub(1));
        let from = (top + 1).min(total);
        let to = (top + SOURCE_PAGE_ROWS).min(total);
        Some(format!("行 {from}–{to} / {total}"))
    }

    /// The `K / M 命中` readout, absent while the find holds no hits. A failed
    /// search reports nothing here rather than a `0 / 0` the reader could take for
    /// a search that ran (§9.3).
    #[must_use]
    pub(crate) fn hit_readout(&self) -> Option<String> {
        if self.search_hits.is_empty() {
            return None;
        }
        Some(format!(
            "{} / {} 命中",
            self.search_pos + 1,
            self.search_hits.len()
        ))
    }

    /// The format the Artifact Service reports for the focused tab's artifact.
    ///
    /// Read from the loaded artifact list and nothing else: with no list, no
    /// focused tab or a blank format field, the rail has no language to name and
    /// the segment is not drawn (§12.2).
    #[must_use]
    pub(crate) fn active_format(&self) -> Option<String> {
        let id = self.state.active_tab.as_deref()?;
        let ViewState::Ready(rows) = &self.artifacts else {
            return None;
        };
        rows.iter()
            .find(|item| item.id == id)
            .map(|item| item.format.clone())
            .filter(|format| !format.trim().is_empty())
    }

    /// The 30px title bar (`titleBar`): the menu bar, and nothing else.
    ///
    /// That is all VS Code draws here once `window.titleBarStyle` is `custom`:
    /// 文件 / 编辑 / 视图 / 转到 / 运行, with no product title and no command buttons.
    /// The two 打开… actions this strip used to carry were never title-bar controls in
    /// VS Code — they are `文件` rows, repeated only where VS Code repeats an entry
    /// action (the explorer's empty state, the editor's welcome page) — and the data
    /// root it printed is a line of the 输出 panel instead.
    ///
    /// gpui 0.2.2 ships no native menu, so the bar is painted inside the window and
    /// each title occupies a fixed [`layout::MENU_ITEM`] slot; that fixed slot is also
    /// what lets [`Workbench::render_menu_layer`] place the dropped column without a
    /// way to measure its siblings at paint time. 选择 / 终端 / 帮助 are absent because
    /// no row of theirs has a backend here (§12.2), and the bar is never padded out
    /// with a title that would open an empty menu.
    fn render_title_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let chrome = self.chrome();
        let entity = cx.entity();
        let dropped = self.state.menu_open;
        div()
            .flex_none()
            .h(pt(layout::TITLEBAR))
            .w_full()
            .flex()
            .items_center()
            .px(pt(space::SM))
            .bg(chrome.title_bar)
            .text_color(chrome.foreground)
            .border_b_1()
            .border_color(chrome.divider)
            .children(Menu::ALL.iter().copied().enumerate().map(|(slot, menu)| {
                let press = widgets::press(entity.clone(), move |this, _window, _app| {
                    // Pressing the open title again shuts it, which is what
                    // `toggle_menu` guarantees — a bar can never stack two layers.
                    this.state.toggle_menu(menu);
                });
                widgets::menu_title(
                    ("menu-bar", slot),
                    p,
                    menu.label(),
                    dropped == Some(menu),
                    Some(press),
                )
                .into_any_element()
            }))
            .into_any_element()
    }

    /// The open menu as elements: a dismiss backdrop, then the dropped column.
    ///
    /// Both are absolutely positioned siblings added last to the root, so gpui raises
    /// them over the body without a z-index to claim (§12.1). The backdrop deliberately
    /// starts *below* the 30px bar rather than covering it: a press on the next title
    /// must reach that title, so moving 文件 → 视图 is one press and not a close
    /// followed by an open. Everywhere else the shield swallows the click, which is
    /// also why no workbench shortcut answers while a menu is up (`key_context`, and
    /// §10.6).
    ///
    /// A row press runs its command and shuts the layer in the same breath, so the
    /// workbench is never left under a shield the reader cannot see.
    fn render_menu_layer(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(dropped) = self.state.menu_open else {
            return Vec::new();
        };
        let p = self.palette();
        let entity = cx.entity();
        let os = self.os();
        let slot = Menu::ALL
            .iter()
            .position(|menu| *menu == dropped)
            .unwrap_or(0);
        let dismiss = widgets::press(entity.clone(), |this, _window, _app| {
            this.state.close_menu();
        });
        let rows = menu::entries(dropped)
            .into_iter()
            .enumerate()
            .map(|(ix, row)| {
                let run = row.run;
                // The accelerator is rendered from the row's own `key`, so the column
                // can never print a stale ⌘/Ctrl spelling next to a command the
                // keymap has moved.
                let accel = row.key.map(|action| commands::shortcut_label(action, os));
                let press = widgets::press(entity.clone(), move |this, _window, app| {
                    this.run_menu(run, app);
                    this.state.close_menu();
                });
                widgets::menu_row(
                    ("menu-row", ix),
                    p,
                    row.label,
                    accel.as_deref(),
                    row.group,
                    Some(press),
                )
                .into_any_element()
            });
        vec![
            div()
                .id("menu-backdrop")
                .absolute()
                .left(px(0.))
                .top(pt(layout::TITLEBAR))
                .size_full()
                .flex()
                .on_click(move |event, window, app| dismiss(event, window, app))
                .into_any_element(),
            widgets::menu_layer(p, menu_left(slot), pt(layout::TITLEBAR))
                .children(rows)
                .into_any_element(),
        ]
    }

    /// The editor tab's context menu, as the workbench's other floating layer.
    ///
    /// The same anatomy as [`Workbench::render_menu_layer`] — a shield that owns the
    /// window and a [`widgets::menu_layer`] column of rows, both added last to the
    /// root so gpui raises them over the body — but placed at the pointer rather
    /// than under a title slot: there is no slot arithmetic to derive a tab's
    /// position from, and a menu that opened at a fixed corner would answer to a
    /// press the reader did not make.
    ///
    /// The column is clamped to the window's right and bottom edges, because a tab
    /// in a strip that has been scrolled sideways would otherwise open a menu half
    /// of which is off screen. Its rows come from [`menu::tab_entries`] for the
    /// strip *as it stands now*: a tab that closed while the menu was up leaves no
    /// row behind that names a file nothing has open (§12.2).
    fn render_context_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(target) = self.context_menu.as_ref() else {
            return Vec::new();
        };
        let at = target.at;
        let rows_data = self.context_menu_rows();
        // No rows means the tab is gone. A shield over the workbench with nothing
        // behind it would be a layer the reader cannot explain, so it goes away.
        if rows_data.is_empty() {
            self.context_menu = None;
            return Vec::new();
        }
        let p = self.palette();
        let entity = cx.entity();
        let os = self.os();
        let bounds = window.bounds();
        let left =
            at.x.min(bounds.size.width - pt(layout::MENU_WIDTH) - pt(space::XS))
                .max(pt(space::XS));
        let tall = pt(layout::MENU_ROW) * rows_data.len() as f32 + pt(space::XS) * 2.;
        let top =
            at.y.min(bounds.size.height - tall - px(2.))
                .max(pt(layout::TITLEBAR));
        let dismiss = widgets::press(entity.clone(), |this, _window, _app| {
            this.close_tab_menu();
        });
        let rows = rows_data.into_iter().enumerate().map(|(ix, row)| {
            let run = row.run;
            let accel = row.key.map(|action| commands::shortcut_label(action, os));
            let press = widgets::press(entity.clone(), move |this, _window, app| {
                this.run_menu(run, app);
            });
            widgets::menu_row(
                ("tab-menu-row", ix),
                p,
                row.label,
                accel.as_deref(),
                row.group,
                Some(press),
            )
            .into_any_element()
        });
        vec![
            div()
                .id("tab-menu-backdrop")
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .size_full()
                .flex()
                .on_click(move |event, window, app| dismiss(event, window, app))
                .into_any_element(),
            widgets::menu_layer(p, left, top)
                .children(rows)
                .into_any_element(),
        ]
    }

    /// Runs one menu row.
    ///
    /// No arm here does anything the shell could not already do: every keyed row is
    /// handed back to [`Workbench::apply_action`] — the same entry point the keymap
    /// uses — so a menu row and its shortcut can never drift apart (§10.6), and the
    /// rest call the existing open/export/region methods.
    pub(crate) fn run_menu(&mut self, run: menu::Run, cx: &mut App) {
        match run {
            menu::Run::Key(action) => self.apply_action(action, cx),
            menu::Run::Open(target) => self.open_and_decompile(target, cx),
            menu::Run::Export(export) => match export {
                menu::Export::ActiveFile => {
                    let dir = self.paths.export_dir.trim().to_string();
                    self.export_active_source(&dir);
                }
                menu::Export::WholeTask => self.export_task(),
                menu::Export::PickDirectory => self.browse(PickTarget::ExportDirectory, cx),
            },
            menu::Run::Region(region) => match region {
                menu::Region::Sidebar => {
                    self.state.toggle_sidebar();
                }
                menu::Region::Panel(tab) => {
                    let opening = self.state.toggle_bottom(tab).is_some();
                    // Same rule the panel's own tab strip follows: the read runs on
                    // the first open and never on a toggle back (§7.1).
                    if tab == BottomTab::Diagnostics
                        && opening
                        && matches!(self.diagnostics, ViewState::Idle)
                    {
                        self.load_diagnostics();
                    }
                }
                menu::Region::PanelMaximize => {
                    self.state.toggle_panel_maximize();
                }
            },
            // Only the tab menu has these rows, and the tab it was opened on is the
            // shell's, not the row's: one table describes the rows, one place knows
            // which file they act on.
            menu::Run::Tab(command) => {
                if let Some(target) = self.context_menu.as_ref() {
                    let artifact = target.artifact.clone();
                    self.apply_tab_command(&artifact, command, cx);
                }
            }
        }
    }

    /// The 48px activity rail: the view switcher, and nothing else.
    ///
    /// A VS Code rail only ever switches *views* — every icon opens a sidebar view and
    /// lights up while that view shows — which is why the 打开文件 / 打开目录 / 搜索 /
    /// 问题 icons this rail used to carry are gone: three of them ran commands, and
    /// commands live in the menu bar. One view exists here (资源管理器), so one icon
    /// does, and it is selected exactly while the explorer column is showing.
    ///
    /// 源代码管理 / 运行和调试 / 扩展 stay un-drawn, and so does the rail's bottom
    /// 管理 / 账户 gear: the workbench has no such view, no settings screen and no
    /// account to open (§12.2).
    fn render_activity_bar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let chrome = self.chrome();
        let entity = cx.entity();
        let sidebar = self.state.sidebar_open;
        let explorer = widgets::press(entity, move |this, _window, _app| {
            this.state.toggle_sidebar();
        });
        div()
            .flex_none()
            .w(pt(layout::ACTIVITY))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .bg(chrome.activity_bar)
            .border_r_1()
            .border_color(chrome.divider)
            .child(widgets::activity_icon(
                "activity-explorer",
                p,
                Mark::Panel,
                sidebar,
                Some(explorer),
            ))
            .into_any_element()
    }

    /// The 22px status rail: `statusBar.background` carrying the rail's own white
    /// ink, exactly as VS Code draws it.
    ///
    /// Left: VS Code's problem counters — the only rail segment here that opens
    /// something, and what it opens is the 问题 panel — followed by the transient
    /// state the engine reports, the in-flight marker and the notice that explains why
    /// a command did nothing. Right: the two readouts that belong to the focused
    /// editor, the line range the pane can scroll to and the artifact format.
    ///
    /// Everything else the rail used to print has moved to the 输出 panel. Lifecycle,
    /// measured DPI scale and the resolved font chain are facts about the *process*,
    /// and a VS Code rail carries editor state, not a self-test (§10.4, §10.5). A
    /// segment with no data behind it is still not drawn rather than drawn as a dash
    /// (§9.3), which is why the counters are absent before any diagnostic read has run.
    fn render_statusbar(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let chrome = self.chrome();
        let entity = cx.entity();
        let (left, right): (Vec<StatusSegment>, Vec<StatusSegment>) = self
            .status_model()
            .into_iter()
            .partition(|item| item.side == RailSide::Left);
        // One paint path for both groups, because a segment's decision is already in the
        // model — the rail adds nothing to it, which is what keeps a test and a frame
        // saying the same thing (§9.3).
        let painted = |items: Vec<StatusSegment>| {
            items
                .into_iter()
                .map(|item| {
                    // Both counters open the same panel, because in VS Code they are the
                    // same command: focus the Problems view.
                    let handler = item.opens_problems.then(|| {
                        widgets::press(entity.clone(), move |this, _window, app| {
                            this.run_menu(
                                menu::Run::Region(menu::Region::Panel(BottomTab::Diagnostics)),
                                app,
                            );
                        })
                    });
                    widgets::status_item(item.id, p, item.mark, item.tone, item.text, handler)
                        .into_any_element()
                })
                .collect::<Vec<AnyElement>>()
        };
        div()
            .flex_none()
            .h(pt(layout::STATUS))
            .w_full()
            .flex()
            .items_center()
            .gap(pt(space::XS))
            .px(pt(space::XS))
            .bg(chrome.status_bar)
            .text_color(chrome.status_ink)
            .border_t_1()
            .border_color(chrome.divider)
            .children(painted(left))
            .child(div().flex_1())
            .children(painted(right))
            .into_any_element()
    }

    /// The rail's segments in painted order, and only where the data speaks (§9.3).
    ///
    /// Left, as VS Code orders them: the two problem counters, which are the rail's one
    /// command; the in-flight marker while the engine works; the notice that explains a
    /// command that did nothing. Right: the line range the focused pane can scroll to,
    /// then the format the Artifact Service reports for it.
    ///
    /// No segment reports the *process*. Measured DPI scale, the resolved font chain and
    /// the lifecycle state are 输出 lines — [`Workbench::output_lines`] — because that is
    /// where VS Code keeps a self-test, and the rail is the editor's (§10.4, §10.5).
    #[must_use]
    pub(crate) fn status_model(&self) -> Vec<StatusSegment> {
        let mut segments = Vec::new();
        if let Some((errors, warnings)) = self.problem_counts() {
            for (id, mark, tone, count) in [
                ("status-errors", Mark::Cross, Tone::Error, errors),
                ("status-warnings", Mark::Bang, Tone::Warning, warnings),
            ] {
                segments.push(StatusSegment {
                    id,
                    mark,
                    tone: Some(tone),
                    text: count.to_string(),
                    side: RailSide::Left,
                    opens_problems: true,
                });
            }
        }
        if self.state.busy {
            segments.push(StatusSegment {
                id: "status-busy",
                mark: Mark::Ring,
                tone: Some(Tone::Info),
                text: "反编译中".to_owned(),
                side: RailSide::Left,
                opens_problems: false,
            });
        }
        if let Some(notice) = &self.notice {
            segments.push(StatusSegment {
                id: "status-notice",
                mark: Mark::None,
                tone: None,
                text: notice.clone(),
                side: RailSide::Left,
                opens_problems: false,
            });
        }
        if let Some(lines) = self.line_readout() {
            segments.push(StatusSegment {
                id: "status-lines",
                mark: Mark::None,
                tone: None,
                text: lines,
                side: RailSide::Right,
                opens_problems: false,
            });
        }
        if let Some(format) = self.active_format() {
            segments.push(StatusSegment {
                id: "status-language",
                mark: Mark::Code,
                tone: None,
                text: format,
                side: RailSide::Right,
                opens_problems: false,
            });
        }
        segments
    }

    /// The error and warning totals of the loaded diagnostics, or `None` while no
    /// read has come back.
    ///
    /// A zero is only printed once the query reported it: an unloaded task and a
    /// clean one both have no rows, and drawing `0 0` for the first would be the
    /// rail claiming a result the engine never gave (§9.3).
    #[must_use]
    pub(crate) fn problem_counts(&self) -> Option<(usize, usize)> {
        let ViewState::Ready(rows) = &self.diagnostics else {
            return None;
        };
        Some(severity_counts(rows))
    }

    /// What the 输出 panel prints: the facts the shell holds about the running
    /// process, one per line, in the order a reader troubleshooting it asks.
    ///
    /// These occupied the status rail until now, which is where VS Code puts the
    /// *editor's* state. A store kind, a data directory, a lifecycle state, a
    /// measured DPI factor and a resolved font chain belong to the Output channel —
    /// and the Output channel is then the only place they can be read, which is what
    /// keeps the cross-platform checklist visible without letting it crowd the rail
    /// (§10.4, §10.5).
    ///
    /// The store line leads because every other line depends on it: the session
    /// keeps its projects, tasks and artifacts in the process, so nothing the
    /// workbench shows was read back from a previous run. The data directory is
    /// reported because that is where a manual export lands, not because a launch
    /// created it.
    ///
    /// A fact that was never established gets no line: no font report means the
    /// fallback chain was never resolved, so the panel says nothing about it rather
    /// than reporting the attempt (§9.3).
    #[must_use]
    pub(crate) fn output_lines(&self) -> Vec<String> {
        let mut lines = vec![
            "存储：内存（本次会话，不写入磁盘）".to_owned(),
            format!("数据目录：{}", self.data_root()),
            format!("生命周期：{}", self.lifecycle_label()),
            format!("界面缩放：{:.2}x", self.scale),
        ];
        if let Some(report) = &self.font_report {
            lines.push(format!("字体链：{report}"));
        }
        // What the last submission was opened as outlives its rail notice, which the
        // first progress event overwrites. A widened class and a class that could not
        // be widened are different facts, and both belong where a reader
        // troubleshooting a run can still read them afterwards (§5.3, §16.3).
        if let Some(report) = &self.input_report {
            lines.push(format!("输入：{report}"));
        }
        // The notice is echoed because a notice *is* this workbench's log line: the
        // reason a press did nothing exists nowhere else once the rail gives it up.
        if let Some(notice) = &self.notice {
            lines.push(format!("最近提示：{notice}"));
        }
        lines
    }
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Workbench {
    /// Lays the workbench out the way VS Code does: a fixed 30px title bar, a
    /// fixed 22px status rail, and one middle band between them holding the 48px
    /// activity rail and the body. The body is the *only* thing that scrolls,
    /// which is how the prototype's exact geometry survives a retained-mode tree
    /// — gpui has no panel that enforces a height, so `flex_none` plus `h(px(…))`
    /// does (§12.1).
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }

        // DPI is gpui's business now; the rail only reports what it measures
        // (TECH-019 §10.4).
        self.scale = window.scale_factor();

        // The find field holds the query text, so the shell reads it back before
        // deciding anything that depends on it.
        let query = self.find_input.read(cx).value().to_owned();
        if query != self.search {
            self.search = query;
        }
        let colors = self.field_colors();
        self.find_input.update(cx, |field, _| {
            field.set_colors(colors);
        });
        if self.focus_find {
            self.focus_find = false;
            let handle = self.find_input.read(cx).focus_handle();
            window.focus(&handle);
        } else if window.focused(cx).is_none() {
            // A scoped keymap is resolved along the focus path: with nothing
            // focused, not one of the ten shortcuts can reach the shell. The root
            // takes the keyboard until a field or a layer claims it.
            window.focus(&self.focus_handle);
        }

        let chrome = self.chrome();
        let title_bar = self.render_title_bar(cx);
        let activity = self.render_activity_bar(cx);
        let body = self.render_body(cx);
        let footer = self.render_statusbar(cx);
        // Built after the body so nothing it reads can have moved under it, but added
        // to the root *last*, which is how gpui raises a layer above the workbench.
        let menu = self.render_menu_layer(cx);
        let context = self.render_context_layer(window, cx);

        // A scroll the shell asked for is carried out on the frame that follows
        // the one that requested it, because the handle is only obeyed while its
        // list is laying out.
        if let Some(row) = self.pending_scroll.take() {
            self.source_scroll
                .scroll_to_item(row, gpui::ScrollStrategy::Top);
        }

        // A shortcut reaches the shell as a typed gpui action, so each arm names
        // its own action type; `commands::key_bindings()` is what turns the
        // keystrokes into them and `key_context` decides which arm can hear one
        // (§TECH-019 §10.6).
        div()
            .id("workbench")
            .track_focus(&self.focus_handle)
            .key_context(
                if self.state.overlay_open
                    || self.state.menu_open.is_some()
                    || self.context_menu.is_some()
                {
                    // A dropped menu owns the keyboard for the same reason a native dialog
                    // does: the shortcut would act on a screen the reader is not looking at
                    // (§TECH-019 §10.6). Both are explicit state, never read back out of a
                    // widget tree.
                    commands::OVERLAY_CONTEXT
                } else {
                    commands::CONTEXT
                },
            )
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(chrome.editor)
            .text_size(pt(text::BODY_MD))
            .text_color(chrome.foreground)
            .overflow_hidden()
            .on_action(cx.listener(|this, _: &commands::FindFocus, _window, cx| {
                this.apply_action(Command::FindFocus, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::FindNext, _window, cx| {
                this.apply_action(Command::FindNext, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::FindPrev, _window, cx| {
                this.apply_action(Command::FindPrev, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::CloseTab, _window, cx| {
                this.apply_action(Command::CloseTab, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::NextTab, _window, cx| {
                this.apply_action(Command::NextTab, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::PrevTab, _window, cx| {
                this.apply_action(Command::PrevTab, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::Refresh, _window, cx| {
                this.apply_action(Command::Refresh, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::CancelTask, _window, cx| {
                this.apply_action(Command::CancelTask, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::CopyPath, _window, cx| {
                this.apply_action(Command::CopyPath, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &commands::PastePath, _window, cx| {
                this.apply_action(Command::PastePath, cx);
                cx.notify();
            }))
            .on_drop::<FileDropEvent>(cx.listener(|this, event: &FileDropEvent, _window, cx| {
                match event {
                    FileDropEvent::Entered { paths, .. } => {
                        this.pending_drop = paths.paths().to_vec();
                    }
                    FileDropEvent::Submit { .. } => {
                        let paths = std::mem::take(&mut this.pending_drop);
                        this.apply_drop(paths);
                        cx.notify();
                    }
                    FileDropEvent::Exited => this.pending_drop.clear(),
                    FileDropEvent::Pending { .. } => {}
                }
            }))
            .child(title_bar)
            // The rail and the body share the middle band and nothing pads them:
            // VS Code's panels butt against one another and the 1px dividers each
            // one draws are what separate them (§12.1).
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h_0()
                    .flex()
                    .overflow_hidden()
                    .child(activity)
                    .child(body),
            )
            .child(footer)
            .children(menu)
            .children(context)
    }
}

/// Whether a path chosen for one target should be decompiled straight away.
///
/// The two `打开…` buttons are the single-screen entry point — choosing a source
/// there *is* the request — while an export or input pick only fills its field
/// (§5.3, §5.4). The old synchronous dialog let the shell read the field back
/// immediately after `browse` returned; with the panel on a background thread the
/// intent has to be derived from the target itself, so it lives here as one
/// auditable predicate rather than being hidden in a call sequence.
fn submits_on_pick(target: PickTarget) -> bool {
    matches!(
        target,
        PickTarget::DecompileFile | PickTarget::DecompileDirectory
    )
}

/// Maps a loaded list onto the view state the pages render, keeping an empty
/// result distinguishable from a page that has never been asked (§9.3).
fn list_or_empty<T>(items: Vec<T>) -> ViewState<Vec<T>> {
    if items.is_empty() {
        ViewState::Empty
    } else {
        ViewState::Ready(items)
    }
}

/// What a finished whole-task export reports: the count, the bytes and — never left
/// out — the files it refused to write (§9.3).
#[must_use]
fn export_notice(summary: &TaskExport) -> String {
    let written = if summary.files == 0 {
        "没有导出任何文件".to_owned()
    } else {
        format!(
            "已导出 {} 个文件 · {}",
            summary.files,
            view::bytes_text(Some(summary.bytes))
        )
    };
    if summary.skipped.is_empty() {
        return written;
    }
    let first = summary
        .skipped
        .first()
        .map(String::as_str)
        .unwrap_or_default();
    let more = summary.skipped.len() - 1;
    let tail = if more == 0 {
        format!("（{first}）")
    } else {
        format!("（{first} 等 {more} 个）")
    };
    format!("{written}，跳过 {} 个{}", summary.skipped.len(), tail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use classveil_application::common::TaskStatus;
    use gpui::{TestAppContext, VisualTestContext};

    /// A loaded source model of `lines` synthetic lines.
    fn source_view(lines: usize) -> SourceView {
        let text = (1..=lines)
            .map(|n| format!("public static final int C{n} = {n};\n"))
            .collect::<String>();
        let line_count = text.lines().count();
        SourceView {
            display_name: "Generated.java".into(),
            text,
            line_count,
        }
    }

    /// One diagnostics row, with only the fields the panel's counts and its jump
    /// actually read filled in.
    fn diagnostic(severity: &str) -> DiagnosticItem {
        DiagnosticItem {
            id: format!("diag-{severity}"),
            severity: severity.into(),
            code: "CVL0001".into(),
            title: "unverifiable branch".into(),
            message: "the engine could not prove this branch".into(),
            position: Some("L7".into()),
            ..DiagnosticItem::default()
        }
    }

    /// One artifact row, carrying only the id and the format the Artifact Service
    /// reports — the two fields the status rail reads.
    fn artifact_with_format(id: &str, format: &str) -> ArtifactItem {
        ArtifactItem {
            id: id.into(),
            artifact_type: "SOURCE".into(),
            role: "DECOMPILED_SOURCE".into(),
            display_name: "Generated.java".into(),
            status: "AVAILABLE".into(),
            size_bytes: Some(1_024),
            readable: true,
            format: format.into(),
            content_hash: None,
            hash_text: "—".into(),
            size_text: "1.0 KB".into(),
            owner: "Generated".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            published_at: None,
        }
    }

    /// One class row, carrying only the two fields the class list reads: the binary
    /// class name and the package the engine recovered.
    fn class_row(class_id: &str, package: Option<&str>) -> view::ClassView {
        view::ClassView {
            id: format!("class-{class_id}"),
            class_id: class_id.into(),
            status: "COMPLETE".into(),
            method_total: 1,
            method_partial: 0,
            method_failed: 0,
            method_completed: 1,
            method_unsupported: 0,
            package: package.map(str::to_owned),
            diagnostics: view::DiagSummary::default(),
            fidelity: None,
            quality: None,
            artifacts: 1,
        }
    }

    /// A result view holding exactly these class rows; the counts around them are
    /// figures the explorer never looks at.
    fn result_of(classes: Vec<view::ClassView>) -> ResultView {
        let total = classes.len() as u64;
        ResultView {
            task_id: "task".into(),
            status: "COMPLETED".into(),
            total_classes: total,
            completed_classes: total,
            partial_classes: 0,
            unsupported_classes: 0,
            failed_classes: 0,
            skipped_classes: 0,
            methods: view::MethodCounts::default(),
            diagnostics: view::DiagSummary::default(),
            created_at: "2026-01-01T00:00:00Z".into(),
            completed_at: None,
            pipeline_version: "test".into(),
            engine_version: "test".into(),
            classes,
        }
    }

    /// The tree as text, so an assertion reads as the shape it is describing
    /// instead of as fifteen field comparisons. A count only appears where there is
    /// one to report: a file whose source was never read prints no figure rather than
    /// the zero that would claim it declares nothing.
    fn shape(rows: &[ExplorerRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                ExplorerRow::Package {
                    depth,
                    path,
                    open,
                    files,
                } => format!(
                    "pkg {path} d{depth} {} ({files})",
                    if *open { "open" } else { "shut" }
                ),
                ExplorerRow::File {
                    depth,
                    artifact_id,
                    name,
                    active,
                    open,
                    types,
                } => format!(
                    "file {name}={artifact_id} d{depth}{}{}{}",
                    if *open { " open" } else { " shut" },
                    if *active { " focused" } else { "" },
                    if *types == 0 {
                        String::new()
                    } else {
                        format!(" ({types})")
                    }
                ),
                ExplorerRow::Type {
                    depth,
                    artifact_id,
                    kind,
                    name,
                    line,
                    open,
                    members,
                } => format!(
                    "type {kind} {name}@{line} d{depth} {} [{artifact_id}] ({members})",
                    if *open { "open" } else { "shut" }
                ),
                ExplorerRow::Field {
                    depth,
                    name,
                    signature,
                    ..
                } => format!("field {name} d{depth} {signature}"),
                ExplorerRow::Method {
                    depth,
                    name,
                    signature,
                    ..
                } => format!("method {name} d{depth} {signature}"),
                ExplorerRow::Reading { depth } => format!("reading d{depth}"),
                ExplorerRow::Failed { depth, message } => format!("failed d{depth} {message}"),
            })
            .collect()
    }

    /// A file that declares one field and one method, as the outline would report it.
    fn alpha_outline() -> ClassOutline {
        ClassOutline {
            name: "Alpha".into(),
            kind: "class".into(),
            package: "com.demo".into(),
            line: 3,
            fields: vec![crate::outline::OutlineEntry {
                name: "bar".into(),
                signature: "private int bar".into(),
                line: 4,
            }],
            methods: vec![crate::outline::OutlineEntry {
                name: "run".into(),
                signature: "public void run()".into(),
                line: 6,
            }],
        }
    }

    /// The claim a source file makes when its header reads `package a.b.c;`.
    fn declared(package: &str) -> PackageClaim {
        PackageClaim::Declared(package.into())
    }

    /// Stands in for a package scan that has landed: these are the answers the files'
    /// own bytes would have given, so a tree test needs no artifact store behind it.
    fn claims(this: &mut Workbench, entries: &[(&str, PackageClaim)]) {
        this.source_packages = entries
            .iter()
            .map(|(id, claim)| ((*id).to_string(), claim.clone()))
            .collect();
        this.package_scan = PackageScan::Ready;
    }

    /// A workbench holding one packaged file, its package read and its source not
    /// yet opened.
    fn one_file(cx: &mut TestAppContext, view: &Entity<Workbench>) {
        view.update(cx, |this, _| {
            this.artifact_index =
                ViewState::Ready(vec![(ArtifactId::from("a"), "Alpha.java".into())]);
            claims(this, &[("a", declared("com.demo"))]);
        });
    }

    #[gpui::test]
    fn the_explorer_groups_files_by_the_package_their_own_source_declares(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Ready(vec![
                (ArtifactId::from("a"), "Alpha.java".into()),
                (ArtifactId::from("d"), "Deep.java".into()),
                (ArtifactId::from("m"), "Match.java".into()),
                (ArtifactId::from("o"), "Orphan.java".into()),
            ]);
            claims(
                this,
                &[
                    ("a", declared("com.demo")),
                    // A file whose bytes state no package *is* default-package, and
                    // one that could not be read at all is simply ungrouped; neither
                    // is filed under a folder nothing reported (§9.3). `d` is absent
                    // from the answers entirely, the way an artifact that is not
                    // Available is never read.
                    ("m", PackageClaim::Default),
                    ("o", PackageClaim::Unreadable),
                ],
            );
            this.state.active_tab = Some("m".into());
        });
        // Eclipse presents a package whole rather than as a folder chain, packages
        // sort by name (the default package first) and files sort by name inside a
        // group. No file is opened on the reader's behalf — each one costs a read.
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "file Deep.java=d d0 shut",
                "file Match.java=m d0 shut focused",
                "file Orphan.java=o d0 shut",
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 shut",
            ],
            "a declared package becomes one node holding its files, and a file that \
             answered nothing — or could not be asked — stays at the root"
        );
    }

    #[gpui::test]
    fn a_task_with_no_stored_result_still_groups_its_files(cx: &mut TestAppContext) {
        // A real database held 56 tasks whose structured result never landed while
        // their sources were published and readable. Grouping used to be a projection
        // of those missing rows, so every one of them opened as a flat pile; the
        // files state their own package, so they no longer need the store to say it.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Ready(vec![
                (ArtifactId::from("a"), "Alpha.java".into()),
                (ArtifactId::from("r"), "Root.java".into()),
            ]);
            this.result = ViewState::Empty;
            claims(
                this,
                &[("a", declared("io.github.x")), ("r", PackageClaim::Default)],
            );
        });
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "file Root.java=r d0 shut",
                "pkg io.github.x d0 open (1)",
                "file Alpha.java=a d1 shut",
            ],
            "the tree groups on what the bytes said, with no result to group by"
        );
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            None,
            "and nothing is left unexplained once the files themselves have answered"
        );
    }

    #[gpui::test]
    fn opening_a_file_in_the_tree_reveals_its_types_and_members(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        one_file(cx, &view);
        view.update(cx, |this, _| {
            // Standing in for a read that has landed: the outline the source text
            // would have produced, without needing a database behind it.
            this.tab_outlines.insert("a".into(), vec![alpha_outline()]);
        });
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec!["pkg com.demo d0 open (1)", "file Alpha.java=a d1 shut (1)",],
            "closed, the file still reports the one type it holds"
        );
        view.update(cx, |this, _| this.toggle_explorer_unit("a"));
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 open (1)",
                "type class Alpha@3 d2 open [a] (2)",
                "field bar d3 private int bar",
                "method run d3 public void run()",
            ],
            "one click gives the tree Eclipse's four levels"
        );
        // A type folds on its own, and the file's node is untouched by it.
        view.update(cx, |this, _| this.toggle_explorer_type("a", 3));
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 open (1)",
                "type class Alpha@3 d2 shut [a] (2)",
            ],
            "closing a type takes its members with it and keeps the file open"
        );
    }

    #[gpui::test]
    fn a_file_asked_for_says_so_instead_of_painting_as_empty(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        one_file(cx, &view);
        view.update(cx, |this, _| this.toggle_explorer_unit("a"));
        // Nothing has come back yet. The tree states that rather than showing a
        // file that looks like it declares no types (§9.3).
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 open",
                "reading d2",
            ],
            "an in-flight read is shown as one"
        );
        view.update(cx, |this, _| {
            this.outline_reads
                .insert("a".into(), OutlineRead::Failed("产物不可读".into()));
        });
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 open",
                "failed d2 产物不可读",
            ],
            "and a failure keeps its own message instead of collapsing into empty"
        );
    }

    #[gpui::test]
    fn one_open_file_asks_for_its_source_once(cx: &mut TestAppContext) {
        // §7.1: reading an artifact is IO, so it belongs to the press that opens a
        // file and to nothing else — not to a repaint, and not to a second press on
        // a row already waiting.
        let (view, _tmp) = workbench(cx);
        one_file(cx, &view);
        view.update(cx, |this, _| this.toggle_explorer_unit("a"));
        let asked = view.read_with(cx, |this, _| {
            matches!(this.outline_reads.get("a"), Some(OutlineRead::Reading))
        });
        assert!(asked, "opening the node queued the read");
        view.update(cx, |this, _| this.toggle_explorer_unit("a"));
        view.update(cx, |this, _| this.toggle_explorer_unit("a"));
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 open",
                "reading d2",
            ],
            "closing and reopening while a read is in flight neither doubles it nor loses the row"
        );
    }

    #[gpui::test]
    fn the_focused_file_opens_in_the_tree_on_its_own(cx: &mut TestAppContext) {
        // The outline section used to show the focused file's members unprompted.
        // Its source is already in hand, so the tree reveals that file for free
        // rather than making the reader click to get back what they were looking at.
        let (view, _tmp) = workbench(cx);
        one_file(cx, &view);
        view.update(cx, |this, app| {
            // Standing in for the source a focused tab would have read, so opening
            // it needs no database behind it.
            this.tab_outlines.insert("a".into(), vec![alpha_outline()]);
            this.tab_content
                .insert("a".into(), ViewState::Ready(source_view(10)));
            this.open_source_tab("a", "Alpha.java", app);
        });
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "pkg com.demo d0 open (1)",
                "file Alpha.java=a d1 open focused (1)",
                "type class Alpha@3 d2 open [a] (2)",
                "field bar d3 private int bar",
                "method run d3 public void run()",
            ],
            "focusing a tab shows its contents in the tree without a second click"
        );
    }

    #[gpui::test]
    fn a_closed_package_hides_its_files_and_still_counts_them(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Ready(vec![
                (ArtifactId::from("a"), "Alpha.java".into()),
                (ArtifactId::from("d"), "Deep.java".into()),
                (ArtifactId::from("r"), "Root.java".into()),
            ]);
            claims(
                this,
                &[
                    ("a", declared("com.demo")),
                    ("d", declared("com.demo.other")),
                    ("r", PackageClaim::Default),
                ],
            );
        });
        view.update(cx, |this, _| this.toggle_explorer_package("com.demo"));
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec![
                "file Root.java=r d0 shut",
                "pkg com.demo d0 shut (1)",
                "pkg com.demo.other d0 open (1)",
                "file Deep.java=d d1 shut",
            ],
            "one press closes one package, and its count says what it hides"
        );
        // Folding a package leaves what the reader opened inside it alone, so
        // unfolding cannot silently reset a file's node.
        view.update(cx, |this, _| this.toggle_explorer_unit("d"));
        view.update(cx, |this, _| this.toggle_explorer_package("com.demo.other"));
        view.update(cx, |this, _| this.toggle_explorer_package("com.demo.other"));
        assert!(
            view.read_with(cx, |this, _| this.state.unit_open("d")),
            "the file keeps the state its own press left it in"
        );
    }

    #[gpui::test]
    fn the_explorer_refuses_to_guess_where_a_file_belongs(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        // The stored class rows disagree about `Foo.java` — a jar holding one simple
        // name twice. Nothing the artifact list reports says which of them this row
        // is, so the file stays at the root; the class rows are not consulted for
        // grouping at all now that the file itself can answer (§9.3).
        view.update(cx, |this, _| {
            this.artifact_index =
                ViewState::Ready(vec![(ArtifactId::from("f"), "Foo.java".into())]);
            this.result = ViewState::Ready(Some(result_of(vec![
                class_row("com.a.Foo", Some("com.a")),
                class_row("com.b.Foo", Some("com.b")),
            ])));
            claims(this, &[("f", PackageClaim::Unreadable)]);
        });
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec!["file Foo.java=f d0 shut"],
            "a file whose own bytes never answered stays at the root, however the class rows are split"
        );
        // A file that reads no package declaration *is* default-package: it belongs at
        // the root and no `(default)` folder is invented for it.
        view.update(cx, |this, _| claims(this, &[("f", PackageClaim::Default)]));
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec!["file Foo.java=f d0 shut"],
            "no declared package means no package node drawn"
        );
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            None,
            "and that is a fact about the file, so there is nothing to explain away"
        );
    }

    #[gpui::test]
    fn the_explorer_says_when_files_have_no_package_above_them(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.artifact_index =
                ViewState::Ready(vec![(ArtifactId::from("a"), "Alpha.java".into())]);
        });
        // The index arrived and nothing has been read through it yet. The file lists
        // flat and the shell owns that as its own state, rather than letting the shape
        // read as "this jar has no packages" (§9.3).
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec!["file Alpha.java=a d0 shut"],
            "an unread file waits at the root"
        );
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            Some("还没读过这些文件的内容，文件按根目录平铺".to_owned()),
            "and says so"
        );
        view.update(cx, |this, _| this.package_scan = PackageScan::Reading);
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            Some("正在读取每个源文件自己声明的包名，文件暂未分组".to_owned()),
            "an in-flight scan is reported as one"
        );
        view.update(cx, |this, _| {
            this.package_scan = PackageScan::Failed("CV-APP-ART-001: 产物不可读".into())
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            Some("包名读取失败，文件按根目录平铺：CV-APP-ART-001: 产物不可读".to_owned()),
            "a failed read keeps its own message instead of collapsing into a flat list"
        );
        view.update(cx, |this, _| claims(this, &[("a", declared("com.demo"))]));
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            None,
            "once the files answer, the explanation leaves with the ungrouped shape"
        );
        assert_eq!(
            view.read_with(cx, |this, _| shape(&this.explorer_rows())),
            vec!["pkg com.demo d0 open (1)", "file Alpha.java=a d1 shut",],
            "the same file, now under the package it declared"
        );
        // A file that could not be read is counted out loud, because a silent row at
        // the root would claim it declares nothing.
        view.update(cx, |this, _| {
            claims(this, &[("a", PackageClaim::Unreadable)])
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            Some("1 个文件读不出包名，按根目录平铺".to_owned())
        );
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Empty;
            this.package_scan = PackageScan::Reading;
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_note()),
            None,
            "with no files at all nothing is being hidden"
        );
    }

    #[test]
    fn an_export_report_names_what_it_refused_to_write() {
        // "已导出 130 个文件" over a run that lost three is the same kind of claim the
        // flat tree was: a figure the shell had no evidence for (§9.3).
        let clean = TaskExport {
            files: 130,
            bytes: 4096,
            skipped: Vec::new(),
        };
        assert_eq!(export_notice(&clean), "已导出 130 个文件 · 4.0 KB");
        let partial = TaskExport {
            files: 1,
            bytes: 10,
            skipped: vec![
                "Foo.java: 产物内容读不出来".into(),
                "Bar.java: 写失败".into(),
            ],
        };
        assert_eq!(
            export_notice(&partial),
            "已导出 1 个文件 · 10 B，跳过 2 个（Foo.java: 产物内容读不出来 等 1 个）"
        );
        let none = TaskExport {
            files: 0,
            bytes: 0,
            skipped: Vec::new(),
        };
        assert_eq!(export_notice(&none), "没有导出任何文件");
    }

    /// One task row, carrying only the three fields the adoption reads: its id, its
    /// lifecycle status and the submission time they are ranked by.
    fn task_row(id: &str, status: TaskStatus, created_at: &str) -> view::TaskItem {
        view::TaskItem {
            id: id.into(),
            status,
            input_id: "input-1".into(),
            progress: classveil_application::dto::TaskProgress::default(),
            stage: None,
            completed_units: None,
            total_units: None,
            percentage: None,
            created_at: created_at.into(),
            started_at: None,
            completed_at: None,
            elapsed: None,
        }
    }

    #[gpui::test]
    fn a_finished_session_task_is_adopted_when_none_is_picked(cx: &mut TestAppContext) {
        // With no selected task the tree asks for nothing and stays blank. This is the
        // half of the gap the workbench can still have — a task this session finished
        // but never focused — and the task list arriving has to close it by itself.
        // What it can no longer bring in is an earlier process's work: the rows below
        // are handed over directly, and no store exists to fill them from.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::Tasks(Ok(vec![
                    task_row("task-old", TaskStatus::Partial, "2026-01-01 00:00:00"),
                    task_row("task-new", TaskStatus::Completed, "2026-01-03 00:00:00"),
                    // A running task can have no artifacts to list, so it is not a
                    // candidate however recent it is.
                    task_row("task-live", TaskStatus::Running, "2026-01-09 00:00:00"),
                ])),
                app,
            );
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.state.selected_task.clone())
                .as_deref(),
            Some("task-new"),
            "the newest terminal task is the one the reader last finished"
        );
        assert!(
            view.read_with(cx, |this, _| matches!(
                this.artifact_index,
                ViewState::Loading
            )),
            "adopting a task has to ask for its files, or the tree is still blank"
        );
    }

    /// The launch guarantee the previous build could not make: an empty session shows
    /// an empty explorer, and it gets there without touching the disk.
    #[gpui::test]
    fn a_launch_carries_no_task_and_opens_no_tab(cx: &mut TestAppContext) {
        let (view, tmp) = workbench(cx);
        // The launch reads its own project list and then its task list; wait for that
        // to land rather than for a wall-clock guess (`settled` is the suite's bound).
        settled(cx, &view, |this| {
            !matches!(this.tasks, ViewState::Idle | ViewState::Loading)
        });
        assert!(
            view.read_with(cx, |this, _| this.state.selected_task.clone())
                .is_none(),
            "a launch selected a task this process never ran"
        );
        assert!(
            view.read_with(cx, |this, _| this.state.tabs.is_empty()),
            "a launch opened a source tab it did not generate"
        );
        assert!(
            view.read_with(cx, |this, _| matches!(this.artifact_index, ViewState::Idle)),
            "with no task the tree must not ask for an artifact index"
        );
        // The claim rests on the run writing nothing at all, not on a store it chose
        // not to open.
        let residue = std::fs::read_dir(tmp.path())
            .expect("data root")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert!(
            residue.is_empty(),
            "a launch wrote {residue:?} into its data root"
        );
    }

    #[gpui::test]
    fn a_task_the_reader_picked_is_never_overridden(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, app| {
            this.state.selected_task = Some("mine".into());
            this.apply_loaded(
                Loaded::Tasks(Ok(vec![task_row(
                    "task-new",
                    TaskStatus::Completed,
                    "2026-01-03 00:00:00",
                )])),
                app,
            );
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.state.selected_task.clone())
                .as_deref(),
            Some("mine"),
            "a deliberate choice outranks a convenience"
        );
        assert!(
            view.read_with(cx, |this, _| matches!(this.artifact_index, ViewState::Idle)),
            "and nothing is re-read for a list that arrived"
        );
    }

    /// Folds the worker's placement report in the way `drive` sends it, before a task
    /// id exists at all (§5.3).
    fn place(cx: &mut TestAppContext, view: &Entity<Workbench>, origin: Option<&str>) {
        view.update(cx, |this, _| {
            this.apply_message(DesktopMessage::InputPlaced {
                origin: origin.map(str::to_owned),
                notice: "已按包根展开：pkg（com.example.util，2 个 class）".into(),
            });
        });
    }

    /// The file the editor is showing, which is what a reveal either lands or fails
    /// to land.
    fn active(cx: &mut TestAppContext, view: &Entity<Workbench>) -> Option<String> {
        view.read_with(cx, |this, _| this.state.active_tab.clone())
    }

    #[gpui::test]
    fn a_widened_class_lands_the_editor_on_the_class_that_was_clicked(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        place(cx, &view, Some("com.example.util.Counter"));
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::ArtifactIndex(Ok(vec![
                    (ArtifactId::from("g"), "Greeter.java".into()),
                    (ArtifactId::from("c"), "Counter.java".into()),
                ])),
                app,
            );
        });
        assert_eq!(
            active(cx, &view).as_deref(),
            Some("c"),
            "the clicked class outranks whichever file the store happened to list \
             first (§5.7)"
        );
        assert!(
            view.read_with(cx, |this, _| this.pending_origin.is_none()),
            "a settled request is not left behind to fire at a later task's index"
        );
        assert!(
            view.read_with(cx, |this, _| this.output_lines())
                .iter()
                .any(|line| line.starts_with("输入：已按包根展开")),
            "the scope stays readable in 输出 after progress messages take the rail (§5.3)"
        );
    }

    #[gpui::test]
    fn two_files_of_one_name_wait_for_the_package_that_separates_them(cx: &mut TestAppContext) {
        // Generated sources are named after the simple type, so a tree holding both
        // `com.other.Counter` and `com.example.util.Counter` lists two `Counter.java`.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.state.selected_task = Some("task-1".into());
            this.package_scan = PackageScan::Reading;
        });
        place(cx, &view, Some("com.example.util.Counter"));
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::ArtifactIndex(Ok(vec![
                    (ArtifactId::from("other"), "Counter.java".into()),
                    (ArtifactId::from("mine"), "Counter.java".into()),
                ])),
                app,
            );
        });
        assert_eq!(
            active(cx, &view),
            None,
            "opening one of two same-named files would be a coin flip, and holding \
             the frame costs one read (§9.3)"
        );
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::Packages(
                    "task-1".into(),
                    Ok(vec![
                        (ArtifactId::from("other"), declared("com.other")),
                        (ArtifactId::from("mine"), declared("com.example.util")),
                    ]),
                ),
                app,
            );
        });
        assert_eq!(
            active(cx, &view).as_deref(),
            Some("mine"),
            "the package the file's own bytes declared is what settles the wait"
        );
    }

    #[gpui::test]
    fn a_package_read_that_never_answers_ends_the_wait_on_the_first_file(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.state.selected_task = Some("task-1".into());
            this.package_scan = PackageScan::Reading;
        });
        place(cx, &view, Some("com.example.util.Counter"));
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::ArtifactIndex(Ok(vec![
                    (ArtifactId::from("other"), "Counter.java".into()),
                    (ArtifactId::from("mine"), "Counter.java".into()),
                ])),
                app,
            );
        });
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::Packages(
                    "task-1".into(),
                    Err(crate::view::ViewError::new(
                        "CV-APP-ART-001",
                        "the store is closed",
                    )),
                ),
                app,
            );
        });
        assert_eq!(
            active(cx, &view).as_deref(),
            Some("other"),
            "a failed disambiguation is reported as a failed read; the wait itself \
             cannot be allowed to leave the editor empty"
        );
        assert!(
            view.read_with(cx, |this, _| this.pending_origin.is_none()),
            "and the wait is over, not deferred to some later index"
        );
    }

    #[gpui::test]
    fn a_class_that_produced_no_source_falls_back_instead_of_hanging(cx: &mut TestAppContext) {
        // The clicked class may have failed to decompile while its package mates
        // succeeded. Revealing nothing is not an answer the reader can read.
        let (view, _tmp) = workbench(cx);
        place(cx, &view, Some("com.example.util.Counter"));
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::ArtifactIndex(Ok(vec![(ArtifactId::from("g"), "Greeter.java".into())])),
                app,
            );
        });
        assert_eq!(
            active(cx, &view).as_deref(),
            Some("g"),
            "the file that exists beats the file that was asked for"
        );
        assert!(view.read_with(cx, |this, _| this.pending_origin.is_none()));
    }

    #[gpui::test]
    fn a_submission_that_was_never_widened_keeps_opening_the_first_file(cx: &mut TestAppContext) {
        // The jar and directory flows are the common case, and their convenience —
        // one click from finishing a run to reading a source — is not negotiable.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, app| {
            this.apply_loaded(
                Loaded::ArtifactIndex(Ok(vec![
                    (ArtifactId::from("g"), "Greeter.java".into()),
                    (ArtifactId::from("c"), "Counter.java".into()),
                ])),
                app,
            );
        });
        assert_eq!(
            active(cx, &view).as_deref(),
            Some("g"),
            "with no clicked class, the first file the run produced is still the one \
             that opens"
        );
    }

    #[gpui::test]
    fn entering_the_viewer_without_a_task_asks_for_the_list_first(cx: &mut TestAppContext) {
        // Asking for an index without a task can only record "no task selected", which
        // the pane would then report as if it were a fact about the jar.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| this.on_enter(Page::SourceViewer));
        assert!(
            view.read_with(cx, |this, _| matches!(this.tasks, ViewState::Loading)),
            "the task list is what a blank workbench is missing"
        );
        assert!(
            view.read_with(cx, |this, _| matches!(this.artifact_index, ViewState::Idle)),
            "and no failing ask is recorded in its place"
        );
    }

    #[gpui::test]
    fn the_launch_that_read_a_project_asks_for_the_tasks_beneath_it(cx: &mut TestAppContext) {
        // A launch reads its project list on its own (§5.4), and the explorer's content
        // hangs off a selected task — so reading projects has to lead on to reading
        // tasks, or the tree stays blank until the reader opens a jar by hand.
        let (view, _tmp) = workbench(cx);
        settled(cx, &view, |this| !matches!(this.tasks, ViewState::Idle));
        assert!(
            !view.read_with(cx, |this, _| matches!(this.tasks, ViewState::Idle)),
            "the launched shell asked for its task list, not only for its projects"
        );
    }

    #[gpui::test]
    fn the_tree_names_the_reason_it_lists_nothing(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        // Wait for the launch chain to land rather than for a fixed pump: the sentence
        // below only exists once the task list has actually come back (§9.3).
        settled(cx, &view, |this| matches!(this.tasks, ViewState::Empty));
        let line =
            |cx: &mut TestAppContext| view.read_with(cx, |this, _| this.explorer_empty_line());
        // Four states, four sentences — never one line standing in for all of them.
        // The launch has already asked, so an empty database is named as one (§9.3).
        assert_eq!(
            line(cx).as_deref(),
            Some("还没有反编译过任何输入"),
            "a workbench with nothing to show says what it actually found"
        );
        view.update(cx, |this, _| this.tasks = ViewState::Loading);
        assert_eq!(line(cx).as_deref(), Some("正在读取任务列表…"));
        // A list that arrived but holds no finished task is its own case: the reader
        // is looking at a running job, not at an empty workspace.
        view.update(cx, |this, _| {
            this.tasks = ViewState::Ready(vec![task_row(
                "task-live",
                TaskStatus::Running,
                "2026-01-04 00:00:00",
            )]);
        });
        assert_eq!(line(cx).as_deref(), Some("尚未选择任务"));
        view.update(cx, |this, _| {
            this.tasks = ViewState::Error("db is locked".into())
        });
        assert_eq!(line(cx).as_deref(), Some("任务列表读取失败：db is locked"));
        // Once the index itself has been asked, its state carries the explanation.
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Error("artifact service is down".into())
        });
        assert_eq!(
            line(cx).as_deref(),
            Some("源文件清单读取失败：artifact service is down")
        );
        view.update(cx, |this, _| this.artifact_index = ViewState::Empty);
        assert_eq!(line(cx).as_deref(), Some("没有已生成的源文件"));
        // A task is selected and a tab is open, so the tree is neither cold nor
        // empty — an index nobody has re-asked yet earns no sentence at all.
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Idle;
            this.state.open_tab("a", "Alpha.java");
        });
        assert_eq!(
            line(cx),
            None,
            "the pane stays quiet rather than inventing a reason"
        );
    }

    #[gpui::test]
    fn a_press_on_a_tree_row_reaches_the_shell(cx: &mut TestAppContext) {
        // Every test above asserts the *plan*. This one asserts the wiring, because a
        // plan the pointer cannot reach is a picture of a tree rather than one (§12.2).
        let (shell, mut window, _tmp) = painted(cx);
        shell.update_in(&mut window, |this, _, cx| {
            this.state.navigate(Page::SourceViewer);
            this.artifact_index =
                ViewState::Ready(vec![(ArtifactId::from("a"), "Alpha.java".into())]);
            claims(this, &[("a", declared("com.demo"))]);
            cx.notify();
        });
        // Hit-testing reads the *painted* frame, so the rows have to be laid out
        // before a pointer can find one: `notify` marks the view dirty and `refresh`
        // runs the draw the shell would otherwise only do on the next event loop.
        window.refresh().expect("repaint the loaded workbench");
        // The column's own geometry: title strip, then the two section headers, then
        // one `layout::ROW` per tree row — the package node at index 0, its file at 1.
        let row_center = |index: usize| {
            gpui::point(
                px(crate::style::layout::ACTIVITY + crate::style::layout::SIDEBAR / 2.),
                px(crate::style::layout::TITLEBAR
                    + crate::style::layout::ROW * (2.5 + index as f32)),
            )
        };
        window.simulate_click(row_center(1), gpui::Modifiers::default());
        assert_eq!(
            shell
                .read_with(&window, |this, _| this.state.active_tab.clone())
                .as_deref(),
            Some("a"),
            "the file row under the cursor is the file that opens"
        );
        // Folding the package is the same gesture one row up, and it must not open
        // anything else on the way.
        window.simulate_click(row_center(0), gpui::Modifiers::default());
        shell.read_with(&window, |this, _| {
            assert!(
                !shape(&this.explorer_rows())
                    .iter()
                    .any(|row| row.starts_with("file ")),
                "a folded package holds its files back"
            );
        });
    }

    /// A workbench over a throwaway database, in a window that has already drawn
    /// its first frame (`open_window` paints once before returning), with the
    /// production keymaps bound the way `main` binds them.
    fn painted(
        cx: &mut TestAppContext,
    ) -> (Entity<Workbench>, VisualTestContext, tempfile::TempDir) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let startup = crate::bootstrap::DesktopBootstrap::start_at(Some(tmp.path().to_path_buf()))
            .expect("desktop bootstrap");
        let context = Arc::clone(&startup.context);
        cx.update(|app| {
            app.bind_keys(commands::key_bindings());
            app.bind_keys(crate::input::default_key_bindings());
        });
        let (view, window) = cx.add_window_view(move |_window, cx| {
            let mut shell = Workbench::new(context, cx);
            shell.report_fonts(Installed::Builtin {
                reason: "test harness installs no font",
            });
            shell
        });
        (view, window.clone(), tmp)
    }

    fn workbench(cx: &mut TestAppContext) -> (Entity<Workbench>, tempfile::TempDir) {
        let (view, _window, tmp) = painted(cx);
        (view, tmp)
    }

    /// Lets a launched shell finish the reads it starts on its own (§7.2).
    ///
    /// A query runs on the real loader thread, while `run_until_parked` only pumps the
    /// foreground executor — so with the suite running in parallel it can return while
    /// that thread is still opening SQLite, and the shell has answered nothing yet. The
    /// loop waits for the fact the caller names instead of for a wall-clock guess, and
    /// stops after a bounded number of turns, so a genuinely missing answer still fails
    /// the test rather than hanging it.
    fn settled(
        cx: &mut TestAppContext,
        shell: &Entity<Workbench>,
        done: impl Fn(&Workbench) -> bool,
    ) {
        for _ in 0..200 {
            cx.run_until_parked();
            if shell.read_with(cx, |this, _| done(this)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Drives the shell into the loaded state the source pane (and therefore the
    /// find field) is only painted in.
    fn load_sources(shell: &Entity<Workbench>, cx: &mut VisualTestContext, lines: usize) {
        shell.update(cx, |this, _cx| {
            this.artifact_index = ViewState::Ready(vec![(
                ArtifactId::from("artifact"),
                "Generated.java".into(),
            )]);
            this.state.active_tab = Some("artifact".into());
            this.tab_content
                .insert("artifact".into(), ViewState::Ready(source_view(lines)));
            this.tab_markers
                .insert("artifact".into(), Vec::<SourceMarker>::new());
            this.adopt_source("artifact");
        });
    }

    #[test]
    fn a_locate_lands_just_above_its_target() {
        // The viewport is a few dozen rows, not a page of [`SOURCE_PAGE_ROWS`] of
        // them, so the arithmetic has to be counted against the target line and
        // nothing else (M6-WF-02).
        assert_eq!(locate_top(1, 400), 0);
        assert_eq!(locate_top(4, 400), 0);
        assert_eq!(locate_top(5, 400), 1);
        assert_eq!(locate_top(200, 400), 196);
        // The last line of a file still gets its context: the top stops short of it
        // by the same margin, so the target is a row the list can show.
        assert_eq!(locate_top(400, 400), 396);
        // A target past the end — a stale outline line, a hand-written `L9999` — is
        // pulled back to the last line that exists rather than scrolled to anyway.
        assert_eq!(locate_top(9_999, 400), 399);
        // A file whose length is not known yet keeps the request instead of dropping
        // it at the top; the clamp runs again when its lines arrive.
        assert_eq!(locate_top(200, 0), 196);
        assert_eq!(locate_top(0, 400), 0);
        for (line, total) in [(1, 400), (5, 400), (200, 400), (400, 400), (3, 4)] {
            let top = locate_top(line, total);
            assert!(line > top, "line {line} sits above the top {top}");
            assert!(
                line - 1 - top <= LOCATE_CONTEXT,
                "line {line} lands below a viewport starting at {top}"
            );
        }
    }

    #[gpui::test]
    fn a_locate_lands_its_line_on_the_screen(cx: &mut TestAppContext) {
        // What a reader means when they click a method row is *that line is now in
        // front of them*. gpui 0.2.2 gives a headless window no draw commands to
        // count, so the claim is asserted on the viewport the shell asks the list
        // for: the target has to sit within the first screenful of rows.
        let (shell, mut window, _tmp) = painted(cx);
        load_sources(&shell, &mut window, 400);
        for line in [1, 5, 200, 400] {
            shell.update_in(&mut window, |this, _window, cx| {
                this.locate(line);
                cx.notify();
            });
            window.refresh().expect("repaint after a locate");
            let (top, landed) = shell.read_with(&window, |this, _| (this.first_row, this.located));
            assert_eq!(landed, Some(line), "the clicked line stays marked");
            assert!(line > top, "line {line} sits above a viewport at {top}");
            assert!(
                line - 1 - top <= LOCATE_CONTEXT,
                "line {line} landed out of sight below a viewport starting at {top}"
            );
        }
    }

    #[gpui::test]
    fn a_locate_asked_for_before_the_source_arrives_still_lands(cx: &mut TestAppContext) {
        // Clicking a member of a file the editor has not finished reading can scroll
        // nothing — the row list does not exist yet. The request has to survive the
        // read instead of being spent on an empty pane (M6-WF-03).
        let (shell, mut window, _tmp) = painted(cx);
        shell.update_in(&mut window, |this, _window, cx| {
            this.artifact_index =
                ViewState::Ready(vec![(ArtifactId::from("late"), "Late.java".into())]);
            this.state.active_tab = Some("late".into());
            this.tab_content.insert("late".into(), ViewState::Loading);
            this.locate(200);
            cx.notify();
        });
        let (empty, asked) =
            shell.read_with(&window, |this, _| (this.body.is_none(), this.first_row));
        assert!(empty, "a file still being read paints no source rows");
        assert!(
            asked > 0,
            "the viewport is already pointed where the reader asked, not at the top"
        );
        // The read answers, and the request is replayed against the lines it found.
        shell.update_in(&mut window, |this, _window, app| {
            this.apply_loaded(Loaded::Source("late".into(), Ok(source_view(400))), app);
        });
        window.refresh().expect("repaint with the loaded source");
        let (top, landed, total) = shell.read_with(&window, |this, _| {
            (
                this.first_row,
                this.located,
                this.body.as_ref().map_or(0, |body| body.text.line_count()),
            )
        });
        assert_eq!((landed, total), (Some(200), 400));
        assert_eq!(top, locate_top(200, 400), "the real line count clamps it");
        assert!(200 - 1 - top <= LOCATE_CONTEXT);
    }

    #[gpui::test]
    fn an_idle_shell_repaints_never(cx: &mut TestAppContext) {
        // The quantified half of the migration, asserted headlessly (R4: no pixel
        // assertion on a headless runner). egui's `request_repaint_after` polled four
        // times a second, which is ~240 frames an hour of doing nothing; gpui
        // redraws only what a notification marked dirty, so sixty seconds of
        // virtual idle time has to cost zero frames (§12.1 / TECH-019 §10.1).
        let (shell, _window, _tmp) = painted(cx);
        let drawn = shell.read_with(cx, |this, _| this.renders);
        assert!(drawn >= 1, "opening the window must paint the first frame");
        cx.update(|app| {
            app.background_executor()
                .advance_clock(std::time::Duration::from_secs(60));
        });
        cx.run_until_parked();
        assert_eq!(
            shell.read_with(cx, |this, _| this.renders),
            drawn,
            "sixty idle seconds must not repaint the workbench"
        );
    }

    #[gpui::test]
    fn a_shortcut_hands_the_keyboard_to_the_find_field(cx: &mut TestAppContext) {
        // ⌘F's whole job is to move the keyboard, and a retained field repaints only
        // itself. So one gesture has to prove four things: the root node holds
        // focus on a fresh window (a scoped binding is resolved along the focus
        // path and would otherwise be unheard), the chord reaches the shell, the
        // field takes the keyboard, and typed text comes back without waiting for
        // a shell repaint (§10.6).
        let (shell, mut window, _tmp) = painted(cx);
        assert!(
            window.update(|win, app| shell.read(app).focus_handle.is_focused(win)),
            "a fresh window must give the root the keyboard, or no shortcut is heard"
        );
        // Refused before there is anything to search, and it says so: the keyboard
        // stays where it was (DT-027's "a shortcut that cannot be honoured
        // reports" rule).
        window.simulate_keystrokes("cmd-f");
        assert!(
            window.update(|win, app| shell.read(app).focus_handle.is_focused(win)),
            "⌘F with no source tab open must not steal the keyboard"
        );
        load_sources(&shell, &mut window, 20);
        window.simulate_keystrokes("cmd-f");
        window.simulate_input("Foo");
        assert!(
            window.update(|win, app| shell
                .read(app)
                .find_input
                .read(app)
                .focus_handle()
                .is_focused(win)),
            "⌘F must move the keyboard into the find box"
        );
        assert_eq!(
            window.update(|_win, app| shell.read(app).find_query().to_owned()),
            "Foo",
            "and what the user types must reach the shell without a shell repaint"
        );
    }

    #[gpui::test]
    fn a_dropped_menu_quiets_the_workbench_shortcuts(cx: &mut TestAppContext) {
        // A layer the reader is looking at owns the keyboard (§10.6). The rows carry their
        // own accelerators, so a chord pressed under a dropped column would either run
        // twice or run while the menu is what the reader meant to read; the root's key
        // context switches to one that binds nothing, and that is the whole mechanism.
        let (shell, mut window, _tmp) = painted(cx);
        load_sources(&shell, &mut window, 20);
        shell.update_in(&mut window, |this, _, cx| {
            this.state.toggle_menu(Menu::File);
            // The key context is read off the *rendered* frame, so a state change has to
            // mark the view dirty before the next chord can be judged against it.
            cx.notify();
        });
        window.refresh().expect("repaint with the column dropped");
        window.simulate_keystrokes("cmd-f");
        assert!(
            !shell.read_with(&window, |this, _| this.state.find_open),
            "⌘F is unheard while 文件 is dropped"
        );
        // Putting the layer away hands the keyboard back, and the same chord then works.
        shell.update_in(&mut window, |this, _, cx| {
            this.state.close_menu();
            cx.notify();
        });
        window.refresh().expect("repaint with the layer put away");
        window.simulate_keystrokes("cmd-f");
        assert!(
            shell.read_with(&window, |this, _| this.state.find_open),
            "with no layer up the shortcut reaches the shell again"
        );
    }

    #[gpui::test]
    fn body_plan_reports_the_three_states(cx: &mut TestAppContext) {
        // The headless stand-in for the old `decompiler_paints_*` test: gpui
        // exposes no list of draw commands, so the assertion moves up to the
        // decision the body takes (§9.3).
        let (view, _tmp) = workbench(cx);
        assert_eq!(
            view.read_with(cx, |this, _| this.body_plan()),
            BodyPlan::Idle { error: false },
            "a fresh workbench prompts for an input"
        );

        view.update(cx, |this, _| {
            this.state.busy = true;
            this.notice = Some("decompiling 1 of 3".into());
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.body_plan()),
            BodyPlan::Running {
                notice: Some("decompiling 1 of 3".into())
            },
            "a running task shows progress, echoing the real notice"
        );

        view.update(cx, |this, _| {
            this.state.busy = false;
            this.artifact_index = ViewState::Ready(vec![(
                ArtifactId::from("artifact"),
                "Generated.java".into(),
            )]);
            this.state.active_tab = Some("artifact".into());
            this.tab_content
                .insert("artifact".into(), ViewState::Ready(source_view(40)));
            this.tab_markers
                .insert("artifact".into(), Vec::<SourceMarker>::new());
            this.adopt_source("artifact");
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.body_plan()),
            BodyPlan::Loaded {
                classes: 1,
                selected: Some("artifact".into()),
                rows: 40,
            },
            "a loaded index plus a focused tab is the browsable screen"
        );

        // An index that failed is reported above the prompt, not swallowed (§9.1).
        view.update(cx, |this, _| {
            this.artifact_index = ViewState::Error("artifact service is down".into());
            this.body = None;
            this.state.active_tab = None;
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.body_plan()),
            BodyPlan::Idle { error: true }
        );
    }

    #[gpui::test]
    fn the_layout_plan_reports_the_columns_the_shell_lays_out(cx: &mut TestAppContext) {
        // The skeleton's three visibility decisions have exactly one owner. The body
        // reads them from here instead of re-deriving them from the element tree it
        // is about to build, so the rail and the column can never disagree (§9.3).
        let (view, _tmp) = workbench(cx);
        assert_eq!(
            view.read_with(cx, |this, _| this.layout_plan()),
            (true, None, 0),
            "VS Code opens the explorer, keeps the panel collapsed and starts with no editor"
        );

        view.update(cx, |this, _| {
            this.state.toggle_sidebar();
            this.state.open_tab("artifact", "Generated.java");
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.layout_plan()),
            (false, None, 1),
            "hiding the explorer removes a column without touching the strip"
        );

        view.update(cx, |this, _| {
            this.state.toggle_bottom(BottomTab::Diagnostics);
            // Opening a class that is already up must not widen the strip.
            this.state.open_tab("artifact", "Generated.java");
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.layout_plan()),
            (false, Some(BottomTab::Diagnostics), 1),
            "the panel rides on top of the same single tab"
        );
    }

    #[gpui::test]
    fn the_tab_bar_model_keeps_one_focus_and_drops_only_its_own_tab(cx: &mut TestAppContext) {
        // The strip is a model, not a side effect of painting: it reports open order,
        // its labels and exactly one focused tab, and closing one background tab
        // leaves the focus alone.
        let (view, _tmp) = workbench(cx);
        assert!(
            view.read_with(cx, |this, _| this.tab_bar_model())
                .is_empty(),
            "no tab, no strip"
        );
        view.update(cx, |this, _| {
            this.tab_content
                .insert("a".into(), ViewState::Ready(source_view(8)));
            this.tab_content
                .insert("b".into(), ViewState::Ready(source_view(12)));
            this.state.open_tab("a", "A.java");
            this.state.open_tab("b", "B.java");
            this.adopt_source("b");
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.tab_bar_model()),
            vec![
                ("a".to_owned(), "A.java".to_owned(), false),
                ("b".to_owned(), "B.java".to_owned(), true),
            ],
            "the tab last opened holds the focus"
        );

        // Closing a background tab must not move the focus or empty the viewport.
        view.update(cx, |this, app| this.drop_tab("a", app));
        assert_eq!(
            view.read_with(cx, |this, _| this.tab_bar_model()),
            vec![("b".to_owned(), "B.java".to_owned(), true)],
            "only the pressed tab leaves the strip"
        );
        view.read_with(cx, |this, _| {
            assert_eq!(
                this.body.as_ref().map(|body| body.id.clone()),
                Some("b".to_owned()),
                "the focused editor keeps the generation it was showing"
            );
        });

        // Closing the focused one drops to a neighbour that is still drawn.
        view.update(cx, |this, app| {
            this.state.open_tab("c", "C.java");
            this.drop_tab("c", app);
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.tab_bar_model()),
            vec![("b".to_owned(), "B.java".to_owned(), true)],
            "the fallback is a tab the strip actually still shows"
        );

        view.update(cx, |this, app| this.drop_tab("b", app));
        assert_eq!(
            view.read_with(cx, |this, _| (this.tab_bar_model(), this.breadcrumb())),
            (Vec::new(), Vec::new()),
            "with the last tab gone the strip and the breadcrumb both go quiet"
        );
    }

    #[gpui::test]
    fn the_breadcrumb_only_hops_over_what_the_outline_reported(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        assert!(
            view.read_with(cx, |this, _| this.breadcrumb()).is_empty(),
            "nothing focused, nothing to name"
        );

        // A class in the default package has no package hop: the row is dropped
        // rather than drawn as an empty slot (§9.3).
        view.update(cx, |this, _| {
            this.tab_content
                .insert("artifact".into(), ViewState::Ready(source_view(6)));
            this.state.open_tab("artifact", "Generated.java");
            this.adopt_source("artifact");
            this.tab_outlines.insert(
                "artifact".into(),
                vec![ClassOutline {
                    name: "Generated".into(),
                    kind: "class".into(),
                    package: String::new(),
                    line: 1,
                    methods: Vec::new(),
                    fields: Vec::new(),
                }],
            );
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.breadcrumb()),
            vec!["Generated".to_owned(), "Generated.java".to_owned()],
            "type then file, with the package hop missing because none was declared"
        );

        // A declared package prepends the first hop.
        view.update(cx, |this, _| {
            if let Some(types) = this.tab_outlines.get_mut("artifact") {
                types[0].package = "com.demo".into();
            }
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.breadcrumb()),
            vec![
                "com.demo".to_owned(),
                "Generated".to_owned(),
                "Generated.java".to_owned(),
            ],
            "package › type › file, in the order VS Code reads the declaration"
        );
    }

    #[gpui::test]
    fn the_panel_plan_keeps_a_failed_load_apart_from_an_empty_list(cx: &mut TestAppContext) {
        // The one way a diagnostics panel can lie is to show "没有诊断" after a
        // failed query, so the five appearances stay pairwise distinguishable here.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.diagnostics = ViewState::Ready(vec![
                diagnostic("Error"),
                diagnostic("Warning"),
                diagnostic("Note"),
            ]);
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.panel_plan()),
            PanelPlan::Hidden,
            "with no panel tab pressed the rows are not on screen at all"
        );

        view.update(cx, |this, _| {
            this.state.toggle_bottom(BottomTab::Diagnostics);
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.panel_plan()),
            PanelPlan::Ready {
                rows: 3,
                errors: 1,
                warnings: 1
            },
            "the heading counts are derived from the rows the panel paints"
        );

        for (state, expected) in [
            (ViewState::Loading, PanelPlan::Loading),
            (
                ViewState::Error("诊断服务不可用".into()),
                PanelPlan::Error {
                    message: "诊断服务不可用".into(),
                },
            ),
            (ViewState::Idle, PanelPlan::Empty),
            (ViewState::Empty, PanelPlan::Empty),
            (ViewState::Ready(Vec::new()), PanelPlan::Empty),
        ] {
            view.update(cx, |this, _| this.diagnostics = state);
            assert_eq!(
                view.read_with(cx, |this, _| this.panel_plan()),
                expected,
                "each load state keeps its own appearance"
            );
        }
    }

    #[gpui::test]
    fn the_status_rail_reports_only_figures_the_data_supports(cx: &mut TestAppContext) {
        // The three right-hand segments replaced the paging row. Each of them is
        // absent rather than placeholder when the workbench cannot say more (§12.2).
        let (view, _tmp) = workbench(cx);
        assert_eq!(
            view.read_with(cx, |this, _| {
                (
                    this.line_readout(),
                    this.hit_readout(),
                    this.active_format(),
                )
            }),
            (None, None, None),
            "an empty workbench has no line range, no hits and no language"
        );

        view.update(cx, |this, app| {
            this.tab_content
                .insert("artifact".into(), ViewState::Ready(source_view(400)));
            this.artifacts = ViewState::Ready(vec![artifact_with_format("artifact", "Java")]);
            this.state.open_tab("artifact", "Generated.java");
            this.adopt_source("artifact");
            this.search_hits = vec![7, 21];
            this.search_pos = 1;
            // The list reports where it is scrolled to; the rail follows it.
            this.pending_scroll = Some(0);
            let _ = app;
        });
        assert_eq!(
            view.read_with(cx, |this, _| {
                (
                    this.line_readout(),
                    this.hit_readout(),
                    this.active_format(),
                )
            }),
            (
                Some(format!("行 1–{SOURCE_PAGE_ROWS} / 400")),
                Some("2 / 2 命中".to_owned()),
                Some("Java".to_owned()),
            ),
            "the page range, the hit position and the format the Artifact Service reports"
        );

        // A blank format is not a language, so the segment disappears.
        view.update(cx, |this, _| {
            this.artifacts = ViewState::Ready(vec![artifact_with_format("artifact", "  ")]);
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.active_format()),
            None,
            "an unnamed format is left off the rail rather than rendered blank"
        );
    }

    #[gpui::test]
    fn the_status_rail_keeps_the_vs_code_segment_order(cx: &mut TestAppContext) {
        // The rail is the region a shell can most easily lie with, so its inventory is
        // asserted as the decision the strip projects (§9.3).
        let (view, _tmp) = workbench(cx);
        // A launch reports a notice of its own — it creates the workspace's project — so
        // the blank-rail claim is tested with that one line of history taken out.
        view.update(cx, |this, _| this.notice = None);
        assert!(
            view.read_with(cx, |this, _| this.status_model()).is_empty(),
            "a workbench that has read nothing, loaded nothing and been told nothing draws no segment at all"
        );
        view.update(cx, |this, _| {
            this.diagnostics = ViewState::Ready(vec![
                diagnostic("Error"),
                diagnostic("Error"),
                diagnostic("Warning"),
            ]);
            this.state.busy = true;
            this.notice = Some("已读取 3 个诊断".into());
            this.tab_content
                .insert("artifact".into(), ViewState::Ready(source_view(400)));
            this.artifacts = ViewState::Ready(vec![artifact_with_format("artifact", "Java")]);
            this.state.open_tab("artifact", "Generated.java");
            this.adopt_source("artifact");
        });
        let segments = view.read_with(cx, |this, _| this.status_model());
        let ids: Vec<&str> = segments.iter().map(|segment| segment.id).collect();
        assert_eq!(
            ids,
            [
                "status-errors",
                "status-warnings",
                "status-busy",
                "status-notice",
                "status-lines",
                "status-language",
            ],
            "counters, then the transient state, on the left; the editor's own readouts on the right"
        );
        assert_eq!(
            (
                segments[0].text.as_str(),
                segments[1].text.as_str(),
                segments[0].side,
                segments[4].side,
            ),
            ("2", "1", RailSide::Left, RailSide::Right),
            "the counters count what the list reported, and the split is the rail's geometry"
        );
        assert_eq!(
            segments
                .iter()
                .filter(|segment| segment.opens_problems)
                .map(|segment| segment.id)
                .collect::<Vec<_>>(),
            ["status-errors", "status-warnings"],
            "VS Code gives the rail one command and it is focus the Problems view; every other segment is a readout"
        );
        // The self-test left the rail for the 输出 channel. These ids are what it used to
        // draw, named so a re-added segment fails rather than slips in (§10.4, §10.5).
        for gone in [
            "status-lifecycle",
            "status-scale",
            "status-fonts",
            "status-hits",
            "status-data-root",
        ] {
            assert!(
                !ids.contains(&gone),
                "{gone} belongs to the process, so it belongs to 输出"
            );
        }
    }

    #[gpui::test]
    fn the_output_channel_reports_the_process_facts(cx: &mut TestAppContext) {
        let (view, _tmp) = workbench(cx);
        // Same reason as the rail test: a launch has already left one notice behind, and
        // this test is about which facts the channel carries.
        view.update(cx, |this, _| this.notice = None);
        let lines = view.read_with(cx, |this, _| this.output_lines());
        assert_eq!(
            lines,
            vec![
                "存储：内存（本次会话，不写入磁盘）".to_owned(),
                format!(
                    "数据目录：{}",
                    view.read_with(cx, |this, _| this.data_root())
                ),
                format!(
                    "生命周期：{}",
                    view.read_with(cx, |this, _| this.lifecycle_label())
                ),
                format!("界面缩放：{:.2}x", view.read_with(cx, |this, _| this.scale)),
                "字体链：fonts: test harness installs no font".to_owned(),
            ],
            "the rail's old self-test, same facts, in the order a reader troubleshooting them asks"
        );
        // A fact that was never established gets no line, so the channel stays honest
        // about what the process actually observed (§9.3).
        assert!(
            lines.iter().all(|line| !line.starts_with("最近提示：")),
            "a notice that was never given is not printed as an empty one"
        );
        view.update(cx, |this, _| {
            this.notice = Some("已导出 3 个文件".into());
        });
        assert!(
            view.read_with(cx, |this, _| this.output_lines())
                .last()
                .is_some_and(|line| line == "最近提示：已导出 3 个文件"),
            "the notice outlives the rail that gave it up, because it is the reason a press did nothing"
        );
        // And the channel is reachable: 输出 is one of the panel's painted tabs.
        assert!(Workbench::panel_tabs().contains(&BottomTab::Output));
        assert_eq!(BottomTab::Output.label(), "输出");
    }

    #[test]
    fn the_menu_and_the_panel_strip_offer_the_same_views() {
        // Two controls name the same three panel views, so they are read off one list and
        // the test guards against the two spellings drifting (§6.2, §9.3).
        let from_menu: Vec<&str> = menu::entries(Menu::View)
            .into_iter()
            .filter_map(|row| match row.run {
                menu::Run::Region(menu::Region::Panel(tab)) => Some(tab.label()),
                _ => None,
            })
            .collect();
        let from_strip: Vec<&str> = Workbench::panel_tabs()
            .iter()
            .map(|tab| tab.label())
            .collect();
        assert_eq!(
            from_menu, from_strip,
            "视图 ▸ … and the panel's tab strip are the same three views in the same order"
        );
        // The two panel-toolbar icons have menu rows too, which is what makes them
        // commands a keyboard reader can reach and not pictures (§10.6).
        let regions: Vec<&str> = menu::entries(Menu::View)
            .iter()
            .filter(|row| matches!(row.run, menu::Run::Region(_)))
            .map(|row| row.label)
            .collect();
        assert_eq!(
            regions,
            ["切换侧边栏可见性", "问题", "输出", "恢复详情", "面板最大化"],
            "视图 names every region the shell can actually show or hide"
        );
    }

    #[gpui::test]
    fn the_title_bar_is_a_menu_bar_over_fixed_slots(cx: &mut TestAppContext) {
        // The bar draws exactly [`Menu::ALL`], one title per [`layout::MENU_ITEM`] slot, so
        // the dropped column can be placed without measuring its siblings. Clicking a slot
        // is the only thing this strip does (§6.2).
        let (shell, mut window, _tmp) = painted(cx);
        assert_eq!(
            shell.read_with(&window, |this, _| this.state.menu_open),
            None,
            "no menu is up on the first frame"
        );
        let title = |slot: usize| {
            gpui::point(
                px(space::SM + layout::MENU_ITEM * (slot as f32 + 0.5)),
                px(layout::TITLEBAR / 2.),
            )
        };
        window.simulate_click(title(2), gpui::Modifiers::default());
        assert_eq!(
            shell.read_with(&window, |this, _| this.state.menu_open),
            Some(Menu::View),
            "the third slot is the third title, 视图"
        );
        window.simulate_click(title(2), gpui::Modifiers::default());
        assert_eq!(
            shell.read_with(&window, |this, _| this.state.menu_open),
            None,
            "pressing the open title puts its column away"
        );
        // Moving along the bar is one press, never a close and then an open: the shield
        // starts *below* the 30px strip, which is the whole reason for that offset.
        window.simulate_click(title(0), gpui::Modifiers::default());
        window.simulate_click(title(4), gpui::Modifiers::default());
        assert_eq!(
            shell.read_with(&window, |this, _| this.state.menu_open),
            Some(Menu::Run),
            "文件 → 运行 without an intermediate frame"
        );
        // Anywhere else the press lands on the shield, and a shield only dismisses.
        window.refresh().expect("repaint with the column dropped");
        window.simulate_click(gpui::point(px(500.), px(300.)), gpui::Modifiers::default());
        assert_eq!(
            shell.read_with(&window, |this, _| this.state.menu_open),
            None,
            "a press outside the column closes it and runs nothing else"
        );
    }

    #[gpui::test]
    fn a_menu_row_runs_the_command_it_names(cx: &mut TestAppContext) {
        // Every test above asserts a plan. This one asserts the wiring of the layer gpui
        // has no native widget for, because a menu the pointer cannot reach is a picture
        // of a menu (§12.2).
        let (shell, mut window, _tmp) = painted(cx);
        let rows = menu::entries(Menu::View);
        let index = rows
            .iter()
            .position(|row| matches!(row.run, menu::Run::Region(menu::Region::Sidebar)))
            .expect("视图 offers the sidebar switch");
        // The row centre below is only right while nothing above it is grouped: a grouped
        // row carries a separator and its padding, so it is taller than MENU_ROW.
        assert_eq!(index, 0, "the switch is the column's first row");
        assert!(!rows[index].group, "and it opens no group");
        window.simulate_click(
            gpui::point(
                px(space::SM + layout::MENU_ITEM * 2.5),
                px(layout::TITLEBAR / 2.),
            ),
            gpui::Modifiers::default(),
        );
        window.refresh().expect("repaint with the column dropped");
        let before = shell.read_with(&window, |this, _| this.state.sidebar_open);
        window.simulate_click(
            gpui::point(
                menu_left(2) + px(layout::MENU_WIDTH / 2.),
                px(layout::TITLEBAR + space::XS + layout::MENU_ROW / 2.),
            ),
            gpui::Modifiers::default(),
        );
        shell.read_with(&window, |this, _| {
            assert_eq!(
                this.state.sidebar_open, !before,
                "the row runs the switch it names, through the same path the shortcut would"
            );
            assert_eq!(
                this.state.menu_open, None,
                "and the layer goes away with the press, so no shield is left over the workbench"
            );
        });
    }

    #[gpui::test]
    fn the_activity_rail_switches_the_explorer_view_and_nothing_else(cx: &mut TestAppContext) {
        // A VS Code rail only switches views. One view exists here, so one icon does, and
        // the press must not reach into any other region while it is answering (§6.2).
        let (shell, mut window, _tmp) = painted(cx);
        let before = shell.read_with(&window, |this, _| {
            (
                this.state.sidebar_open,
                this.state.active_page,
                this.state.bottom_tab,
                this.state.overlay_open,
            )
        });
        let icon = gpui::point(
            px(layout::ACTIVITY / 2.),
            px(layout::TITLEBAR + layout::ACTIVITY_ICON / 2.),
        );
        window.simulate_click(icon, gpui::Modifiers::default());
        let after = shell.read_with(&window, |this, _| {
            (
                this.state.sidebar_open,
                this.state.active_page,
                this.state.bottom_tab,
                this.state.overlay_open,
            )
        });
        assert_eq!(after.0, !before.0, "the explorer column shows and hides");
        assert_eq!(
            (after.1, after.2, after.3),
            (before.1, before.2, before.3),
            "and the press changed nothing but which column is painted — no page turned, no panel raised, no dialog opened"
        );
        window.simulate_click(icon, gpui::Modifiers::default());
        assert_eq!(
            shell.read_with(&window, |this, _| this.state.sidebar_open),
            before.0,
            "the same icon is the way back"
        );
    }

    #[gpui::test]
    fn the_explorer_column_holds_the_open_entries_and_the_section_tools(cx: &mut TestAppContext) {
        // The two 打开… actions left the title bar and the activity rail for the two places
        // VS Code repeats an entry action: this column while it is empty, and the 文件
        // menu (§6.2). The section header's own state is what its three controls act on.
        let (view, _tmp) = workbench(cx);
        assert!(
            view.read_with(cx, |this, _| this.explorer_is_empty()),
            "a shell that has read nothing has nothing to list"
        );
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_root()),
            "无打开的文件夹",
            "the section names what is missing instead of borrowing a title from elsewhere"
        );
        view.update(cx, |this, _| {
            this.paths.decompile = r"C:\jars\demo.jar".into();
            this.artifact_index = ViewState::Ready(vec![
                (ArtifactId::from("a"), "Alpha.java".into()),
                (ArtifactId::from("b"), "Beta.java".into()),
            ]);
            claims(
                this,
                &[("a", declared("com.demo")), ("b", declared("org.demo"))],
            );
            this.tab_outlines.insert("a".into(), vec![alpha_outline()]);
            this.state.toggle_unit("a");
            this.state.toggle_node(&type_key("a", 3));
        });
        assert_eq!(
            view.read_with(cx, |this, _| this.explorer_root()),
            "demo.jar",
            "only the input's last component, because the view title already names the column"
        );
        assert!(
            !view.read_with(cx, |this, _| this.explorer_is_empty()),
            "the index arrived, so the tree is what shows"
        );
        let expanded = view.read_with(cx, |this, _| shape(&this.explorer_rows()));
        assert!(
            expanded.iter().any(|row| row.starts_with("file "))
                && expanded.iter().any(|row| row.starts_with("type ")),
            "an opened file and an opened type are both on screen before the fold"
        );
        view.update(cx, |this, _| this.collapse_explorer_tree());
        shell_folded(&view, cx);
        view.update(cx, |this, _| this.collapse_explorer_tree());
        shell_folded(&view, cx);
    }

    /// What 全部折叠 leaves behind: nothing expanded anywhere in the tree, and the read
    /// states untouched, since a control that only moves geometry may not start a query
    /// (§7.1).
    fn shell_folded(view: &Entity<Workbench>, cx: &mut TestAppContext) {
        view.read_with(cx, |this, _| {
            assert!(
                !this.state.unit_open("a"),
                "the file node is shut, so its types are folded away with it"
            );
            assert!(
                !this.state.node_open(&package_key("com.demo"))
                    && !this.state.node_open(&package_key("org.demo")),
                "every package the index places is in the collapsed set"
            );
            assert!(
                !this.state.node_open(&type_key("a", 3)),
                "and so is a type that was expanded under a file nobody closed"
            );
            assert!(
                !shape(&this.explorer_rows())
                    .iter()
                    .any(|row| row.starts_with("file ") || row.starts_with("type ")),
                "the flattened tree now paints its package rows only"
            );
            assert!(
                matches!(this.package_scan, PackageScan::Ready),
                "folding read nothing, so the scan it never ran stays where it was"
            );
        });
    }

    #[gpui::test]
    fn adopting_a_tab_copies_a_pointer_not_the_text(cx: &mut TestAppContext) {
        // M6-WF-02 render budget: the frame used to clone the whole `SourceView`
        // every repaint. The generation must therefore be shared, and re-adopting
        // the same tab must not rebuild it.
        let (view, _tmp) = workbench(cx);
        view.update(cx, |this, _| {
            this.tab_content
                .insert("a".into(), ViewState::Ready(source_view(10)));
            this.adopt_source("a");
        });
        let first = view.read_with(cx, |this, _| {
            Rc::as_ptr(&this.body.as_ref().expect("a generation").text)
        });
        view.update(cx, |this, _| this.adopt_source("a"));
        view.read_with(cx, |this, _| {
            assert_eq!(
                Rc::as_ptr(&this.body.as_ref().expect("a generation").text),
                first,
                "re-adopting the focused tab rebuilds nothing"
            );
        });
    }

    #[test]
    fn a_page_turn_lexes_only_the_rows_it_paints() {
        // The checkpoint cache is what makes 翻页 `O(visible rows)` instead of
        // `O(first_row)`: a row is coloured from the state before it, and that
        // state is computed once per generation.
        let body = SourceBody::new("a", &source_view(2_000), &[], Vec::new());
        assert_eq!(body.scanned(), 0, "a fresh generation has read nothing");
        for ix in 0..SOURCE_PAGE_ROWS {
            assert!(!body.spans(ix).is_empty(), "row {ix} gets a colour run");
        }
        let after_page_one = body.scanned();
        assert!(
            after_page_one <= SOURCE_PAGE_ROWS + 1,
            "page one lexed {after_page_one} checkpoints, not {SOURCE_PAGE_ROWS}+1"
        );
        for ix in SOURCE_PAGE_ROWS..SOURCE_PAGE_ROWS * 2 {
            let _ = body.spans(ix);
        }
        assert!(
            body.scanned() - after_page_one <= SOURCE_PAGE_ROWS,
            "page two must not re-scan page one: {} vs {after_page_one}",
            body.scanned()
        );
        // The same line twice costs nothing the second time.
        let before = body.scanned();
        let _ = body.spans(SOURCE_PAGE_ROWS * 2 - 1);
        assert_eq!(body.scanned(), before, "a cached row is never re-lexed");
    }

    #[test]
    fn the_last_page_of_a_thirty_thousand_line_file_lexes_only_its_own_window() {
        // Acceptance criterion 4 of the migration, in its strongest form: the
        // frame budget must not grow with how far into the file the reader has
        // scrolled. Jumping straight to the end of a 30k-line generation may
        // therefore pay for the rows it paints and the checkpoint that seeds
        // them — never for the 29,850 lines sitting above.
        const LINES: usize = 30_000;
        let body = SourceBody::new("a", &source_view(LINES), &[], Vec::new());
        for ix in (LINES - SOURCE_PAGE_ROWS)..LINES {
            assert!(
                !body.spans(ix).is_empty(),
                "row {ix} of the last page gets a run"
            );
        }
        assert!(
            body.scanned() <= SOURCE_PAGE_ROWS + 8,
            "painting the last page of {LINES} rows lexed {} rows, not <= {}",
            body.scanned(),
            SOURCE_PAGE_ROWS + 8
        );
    }
}
