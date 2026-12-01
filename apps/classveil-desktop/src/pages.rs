//! The single decompiler screen (JRX-TECH-013 §12; product directive: 纯反编译器).
//!
//! Classveil Desktop is a decompiler, not a project workbench: this module
//! composes [`crate::widgets`] and the shell state in [`crate::app`] into one
//! body — open a jar / war / zip / class file (or a directory), watch the engine
//! run in the background, then read the generated Java source. The project and
//! task the pipeline needs are background machinery behind [`crate::runtime`];
//! none of those concepts surface here.
//!
//! The body is laid out the way VS Code lays an editor group out: an explorer
//! column holding an Eclipse-style package tree — package, source file, declared
//! type, member — then the editor column itself — tab strip, breadcrumb, source
//! rows, bottom panel — with the find overlay floating over its top-right corner.
//! Which of those columns
//! show is decided by the shell ([`Workbench::layout_plan`],
//! [`Workbench::panel_plan`]) and projected here, so a headless test and a painted
//! frame can never disagree about what is on screen.
//!
//! Nothing in this module queries a service, spawns a job or decides a business
//! rule — every value already sits in a [`crate::view`] model or an app field,
//! and every press turns back into one call on the shell that owns the services.
//! A column, row or line appears only when the data really reports it (§9.3).
//!
//! Each primitive here is a *pure function of the frame*: it returns an element
//! tree rather than drawing into a retained UI. The source rows come from
//! [`gpui::uniform_list`], so only the visible ones are built, and their colours
//! come from [`crate::highlight::span_runs`] — the one place where a byte range
//! has to line up with the text it decorates.
//!
//! [`crate::app::Workbench`]'s fields are `pub(crate)`, so this body is written
//! as an `impl` of the same type; the state it touches never leaves the crate.

use classveil_application::common::ArtifactId;
use gpui::{
    AnyElement, Context, ElementId, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Styled, StyledText, TextRun, UniformList, Window, div, prelude::*, uniform_list,
};

use crate::app::{BodyPlan, ExplorerRow, PanelPlan, SOURCE_ROW, Workbench};
use crate::highlight::{self, TokenKind};
use crate::state::{BottomTab, PickTarget, ViewState};
use crate::style::{self, Palette, Tone, layout, space, text};
use crate::widgets::theme::{self, pt};
use crate::widgets::{self, ButtonKind, Depth, Floor, Mark, RowState};

// ---------------------------------------------------------------------------
// Colour decisions (pure, so they are testable without a display)
// ---------------------------------------------------------------------------

/// The Java token colour, taken from the active palette's syntax table.
///
/// Ordinary code text is the UI foreground, because that is what `editor.foreground`
/// is in the theme the tables were transcribed from; every other token keeps its
/// own syntax colour so state colours stay reserved for state (§14.1).
///
/// Reported as the token rather than as a painted colour: the same value answers
/// for the row run, the gutter mark and the truth test below.
#[must_use]
fn span_color(kind: TokenKind, p: &Palette) -> style::Rgb {
    match kind {
        TokenKind::Keyword => p.syntax.keyword,
        TokenKind::Type => p.syntax.r#type,
        TokenKind::Annotation => p.syntax.annotation,
        TokenKind::String | TokenKind::Char => p.syntax.literal,
        TokenKind::Number => p.syntax.number,
        TokenKind::Comment => p.syntax.comment,
        TokenKind::Normal => p.foreground,
    }
}

/// The ink of a severity label (`Error`, `uncertain`, …) as a design token, so
/// the caller can paint it as text or as a mark (§14.1). An unknown severity
/// stays the inactive ink: it never borrows a status colour.
#[must_use]
fn severity_ink(severity: &str, p: &Palette) -> style::Rgb {
    let tone = style::tone_for_severity(severity);
    if tone == Tone::Neutral {
        p.disabled
    } else {
        p.status(tone)
    }
}

/// The 1-based source line a finding resolves to, read off the position text the
/// Artifact layer published (`L123`, `L123:4`, `@0x1f`).
///
/// A bytecode offset anchors nowhere in the generated file, so it returns `None`
/// and the row is drawn without a jump — the panel never scrolls to a line it
/// guessed (§9.3, §12.2).
#[must_use]
fn reported_line(position: Option<&str>) -> Option<usize> {
    let rest = position?.strip_prefix('L')?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return None;
    }
    // `L123` and `L123:4` both name a line; a bare `L` or `Lx` names nothing.
    let tail = &rest[digits.len()..];
    if tail.is_empty() || (tail.starts_with(':') && tail.len() > 1) {
        digits.parse().ok()
    } else {
        None
    }
}

/// The runs of one source line, in the order the lexer produced them.
///
/// `TextRun.len` counts **utf-8 bytes**, which is exactly what
/// [`highlight::span_runs`] reports, so no index conversion happens here — and
/// `StyledText::with_runs` asserts that the runs tile the line, which is what
/// makes a short run visible instead of silently eating the rest of the row.
///
/// `selected` is the byte range the reader dragged over, in the same unit, and it
/// lands on `TextRun::background_color` rather than on a painted rectangle: the band
/// has to be split across whatever token it starts and ends inside, and a run is the
/// only thing here that knows where a character begins (§2.3).
fn line_runs(
    line: &str,
    spans: &[highlight::Span],
    p: &Palette,
    font: gpui::Font,
    selected: Option<std::ops::Range<usize>>,
) -> Vec<TextRun> {
    let band_ink = theme::ink(p.selection);
    let mut runs: Vec<TextRun> = Vec::new();
    for (range, kind) in highlight::span_runs(line, spans) {
        let color = theme::ink(span_color(kind, p));
        let hit = match selected.as_ref() {
            None => {
                push_run(&mut runs, range, &font, color, None);
                continue;
            }
            Some(band) => range.start.max(band.start)..range.end.min(band.end),
        };
        if hit.is_empty() {
            push_run(&mut runs, range, &font, color, None);
            continue;
        }
        push_run(&mut runs, range.start..hit.start, &font, color, None);
        push_run(&mut runs, hit.clone(), &font, color, Some(band_ink));
        push_run(&mut runs, hit.end..range.end, &font, color, None);
    }
    runs
}

/// Appends one run, dropping the empty ones a split leaves at its edges.
///
/// A zero-length run would break the tiling `StyledText::with_runs` asserts over,
/// which is the difference between a band that shows and a frame that panics.
fn push_run(
    runs: &mut Vec<TextRun>,
    range: std::ops::Range<usize>,
    font: &gpui::Font,
    color: gpui::Hsla,
    background: Option<gpui::Hsla>,
) {
    if range.is_empty() {
        return;
    }
    runs.push(TextRun {
        len: range.len(),
        font: font.clone(),
        color,
        background_color: background,
        underline: None,
        strikethrough: None,
    });
}

// ---------------------------------------------------------------------------
// Explorer row helpers
// ---------------------------------------------------------------------------

/// The two children that put a closed node's hidden count at its right end: a
/// spacer, then the figure in `description` ink.
///
/// Only a *closed* node gets one. An open node's children are on screen and
/// counting them again is noise, and the figure is what makes "this folder is not
/// empty, it is folded" readable without expanding it.
fn hiding(chrome: &theme::ChromeColors, count: usize) -> [gpui::Div; 2] {
    [
        div().flex_1(),
        div()
            .flex_none()
            .pr(pt(space::SM))
            .text_color(chrome.description)
            .child(count.to_string()),
    ]
}

/// What the two member kinds carry, gathered so one builder can render both — they
/// differ only in which glyph sits in front of the declaration and which ink the
/// name takes inside it.
struct Member<'a> {
    /// `Dot` for a field, `Play` for a method.
    mark: Mark,
    /// Levels from the tree's root.
    depth: usize,
    /// The file the member was read out of.
    artifact_id: &'a str,
    /// Member name, used when the outline has no signature for it.
    name: &'a str,
    /// The declaration as the outline collapsed it.
    signature: &'a str,
    /// 1-based line the member sits at.
    line: usize,
    /// The symbol ink the name is painted in, so a field and a method read as the
    /// two kinds of thing they are.
    ink: style::Rgb,
}

/// The whole-word byte range `name` occupies in a declaration, if it occupies one.
///
/// Matched as a word rather than as a substring: colouring the `count` inside
/// `getCount()` would highlight something the outline never named, and a signature
/// the lexer could not match earns no run at all instead of a guessed one (§9.3).
#[must_use]
fn declaration_span(declaration: &str, name: &str) -> Option<std::ops::Range<usize>> {
    if name.is_empty() {
        return None;
    }
    let bytes = declaration.as_bytes();
    let needle = name.as_bytes();
    let ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$';
    (0..=bytes.len().saturating_sub(needle.len())).find_map(|offset| {
        let end = offset + needle.len();
        if bytes.get(offset..end) != Some(needle) {
            return None;
        }
        // Each edge has to fall outside a longer identifier *and* on a character
        // boundary: the first is what a reader sees as a wrong colour, the second is
        // what `StyledText::with_highlights` asserts on a multibyte name.
        let left =
            offset == 0 || (!ident(bytes[offset - 1]) && declaration.is_char_boundary(offset));
        let right = end == bytes.len() || (!ident(bytes[end]) && declaration.is_char_boundary(end));
        (left && right).then_some(offset..end)
    })
}

/// One field or method row: the declaration the outline read, pressing which
/// focuses its file and lands the editor on the line it sits at.
///
/// The signature is the label rather than the bare name because that is what tells
/// two `getName()` overloads apart, and a member with no signature falls back to its
/// name rather than rendering an empty row.
///
/// The declaration is painted as an entry in an outline and not as a line of code:
/// it sits in the quiet `description` ink with only its symbol name in the symbol
/// colour, so the tree never reads as the source it points into. The editor colours
/// those same characters through [`crate::style::Syntax`], on purpose differently.
fn member_row(entity: &Entity<Workbench>, p: &Palette, member: Member<'_>) -> AnyElement {
    let Member {
        mark,
        depth,
        artifact_id,
        name,
        signature,
        line,
        ink,
    } = member;
    let shown = if signature.is_empty() {
        name
    } else {
        signature
    };
    let label = widgets::Label::spanned(
        shown.to_owned(),
        p.description,
        declaration_span(shown, name),
        ink,
    )
    .fitted(34);
    let landing = artifact_id.to_owned();
    let named = name.to_owned();
    let row_entity = entity.clone();
    widgets::tree_row(
        (
            ElementId::from("explorer-member"),
            format!("{landing}:{line}:{named}"),
        ),
        p,
        mark,
        label,
        Depth::Leaf { depth },
        RowState::Rest,
        Some(widgets::press(row_entity, move |this, _window, app| {
            this.reveal_line(&landing, &named, line, app);
        })),
    )
    .flex_none()
    .into_any_element()
}

// ---------------------------------------------------------------------------
// The screen
// ---------------------------------------------------------------------------

impl Workbench {
    /// The one and only body: the explorer column beside the editor column, which is
    /// the split VS Code makes, with only the editor's *stage* swapped for whatever the
    /// shell is doing.
    ///
    /// Both columns are laid out in every state — that constancy is the skeleton, and
    /// the activity rail's only job is to switch the left one. What changes as the
    /// engine runs is what the editor shows: the welcome page with no input, the
    /// running notice while the engine works, the source once it has produced any. The
    /// tab strip, the bottom panel and the find overlay belong to the *column* rather
    /// than to the stage, so 输出 stays readable and a tab stays clickable while a
    /// decompile runs (§6.2).
    ///
    /// Branching goes through [`Workbench::body_plan`] rather than re-reading the
    /// state, so the headless test and the painted frame can never disagree
    /// about which of the three screens is showing (§9.3).
    pub(crate) fn render_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        let (sidebar, _, open) = self.layout_plan();
        // Built before the editor column because the explorer only borrows the shell
        // state, while the column has to adopt the focused tab's source cache and
        // therefore needs `&mut self`.
        let explorer = sidebar.then(|| self.render_sidebar(cx, p));
        // Tabs exist independently of the index being ready, so the strip follows the
        // tab count rather than the plan: activating or closing a file while a task runs
        // is still something a reader can do.
        let tabs = (open > 0).then(|| self.render_tab_bar(cx, p));
        let stage = match self.body_plan() {
            BodyPlan::Running { .. } => self.render_progress(p),
            BodyPlan::Idle { .. } => self.render_open_prompt(cx, p),
            BodyPlan::Loaded { .. } => self.render_stage(cx, p),
        };
        let panel = self.render_panel(cx, p);
        let find = self.state.find_open.then(|| self.render_find(cx, p));
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .overflow_hidden()
            .children(explorer)
            .child(
                widgets::panel_surface(p, Floor::Editor)
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .relative()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .children(tabs)
                    // A maximised panel takes the column's whole remaining height, which
                    // is the one split gpui 0.2.2 can state without measuring: the panel
                    // has no fixed height any more, so the stage simply yields. The tabs
                    // above stay live, so 转到下一个编辑器 still lands somewhere visible
                    // (§12.1).
                    .when(!self.state.panel_maximized, |column| column.child(stage))
                    .children(panel)
                    .children(find),
            )
            .into_any_element()
    }

    /// The idle screen: a prompt to open an input, set as VS Code's welcome empty
    /// state is — the editor floor, no card border, `description` copy. An
    /// artifact-index error (a finished task with no readable source) is reported
    /// above the prompt, never hidden (§9.1).
    ///
    /// The open entries appear here, in the explorer's empty state and in the 文件 menu — three
    /// places, one meaning, all of them calling the same `Workbench::open_and_decompile`. The
    /// welcome page is deliberately the *editor's* page rather than the whole window: VS Code
    /// keeps the rail, the explorer and the status rail up while a window has nothing open.
    fn render_open_prompt(&self, cx: &Context<Self>, p: &Palette) -> AnyElement {
        let entity = cx.entity();
        let open = |target: PickTarget| {
            widgets::press(entity.clone(), move |this, _window, app| {
                this.open_and_decompile(target, app);
            })
        };
        let error = match &self.artifact_index {
            ViewState::Error(message) => Some(
                widgets::error_state("idle-index-error", p, message, false, None)
                    .mb(pt(space::LG))
                    .into_any_element(),
            ),
            _ => None,
        };
        let welcome = widgets::panel_padded(p, Floor::Editor, pt(space::XL))
            .flex_1()
            .w_full()
            .items_center()
            .gap(pt(space::SM))
            .child(widgets::title(p, "Classveil · Java 反编译器"))
            .child(widgets::muted(
                p,
                "打开一个 jar / war / zip / class 文件或目录，反编译后在此浏览生成的 Java 源码。",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(pt(space::SM))
                    .pt(pt(space::SM))
                    .child(widgets::button_mark(
                        "idle-open-file",
                        p,
                        ButtonKind::Primary,
                        Mark::Folder,
                        "打开文件…",
                        Some(open(PickTarget::DecompileFile)),
                    ))
                    .child(widgets::button_mark(
                        "idle-open-dir",
                        p,
                        ButtonKind::Secondary,
                        Mark::Inbox,
                        "打开文件夹…",
                        Some(open(PickTarget::DecompileDirectory)),
                    )),
            )
            .child(widgets::caption(p, "也可以把文件直接拖到窗口上。"));
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(error)
            .child(welcome)
            .into_any_element()
    }

    /// The running screen: the shell states only that the engine is working and
    /// echoes the last real progress notice — no fabricated percentage (§9.3).
    fn render_progress(&self, p: &Palette) -> AnyElement {
        widgets::panel_padded(p, Floor::Editor, pt(space::XL))
            .flex_1()
            .w_full()
            .items_center()
            .gap(pt(space::MD))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(pt(space::SM))
                    .child(widgets::mark_element(
                        Mark::Ring,
                        widgets::MARK_LG,
                        theme::ink(p.info),
                    )),
            )
            .child(widgets::title(p, "正在反编译…"))
            .child(widgets::muted(
                p,
                self.notice
                    .clone()
                    .unwrap_or_else(|| "引擎正在处理输入，请稍候".to_owned()),
            ))
            .into_any_element()
    }

    /// The editor stage: the breadcrumb trail over the source rows.
    ///
    /// The tab strip sits above it in the column rather than inside it, so a maximised
    /// panel costs the source and never the tabs (§6.2).
    fn render_stage(&mut self, cx: &mut Context<Self>, p: &Palette) -> AnyElement {
        let hops = self.breadcrumb();
        let crumbs = widgets::breadcrumb(p, &hops);
        let pane = self.render_source_pane(cx, p);
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(crumbs)
            .child(pane)
            .into_any_element()
    }

    /// The 268px explorer column: VS Code's 资源管理器 view — a view title, then one
    /// collapsible section holding an Eclipse-style package tree (package, source file,
    /// declared type, member) — on `sideBar.background` behind a 1px divider.
    ///
    /// Two things live here that used to live in the strips above the body. The view is
    /// named at the top, because VS Code names a column after its view and the section
    /// under it after the folder that is open ([`Workbench::explorer_root`]). And, while
    /// nothing is open, the two 打开… buttons: an empty VS Code explorer is exactly where
    /// 打开文件夹 lives, so the entry action sits in the column that would show its result
    /// instead of in the window's title bar (§6.2).
    ///
    /// The section header carries the fold and the two icons VS Code gives a file tree,
    /// 刷新 and 全部折叠, and both do what they say: the first runs the very action F5
    /// runs, the second folds every node the tree is showing. No third icon appears,
    /// because a new view or a collapse-explorer variant has no backend here (§12.2).
    ///
    /// The frame's cost, stated rather than claimed (`M6-WF-02` render budget):
    /// [`Workbench::explorer_rows`] copies the index into `(id, name, package)`
    /// triples and groups them, because a `BTreeMap` must own its keys. That is one
    /// pass over *one task's* class list per repaint, and a repaint follows a press
    /// or a load — never a scroll — so it is not the per-row copy this body
    /// originally replaced. Types and members only become rows once their file is
    /// open, so a jar of a thousand classes costs one row per file until the reader
    /// asks.
    fn render_sidebar(&self, cx: &Context<Self>, p: &Palette) -> AnyElement {
        let entity = cx.entity();
        let chrome = self.chrome();
        let files: &[(ArtifactId, String)] = match &self.artifact_index {
            ViewState::Ready(rows) => rows,
            _ => &[],
        };
        let (badge, badge_ink) = theme::count_badge(p);
        let collapsed = !self.state.explorer_section_open;
        let empty = self.explorer_is_empty();

        let column = widgets::panel_surface(p, Floor::SideBar)
            .w(pt(layout::SIDEBAR))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(chrome.divider)
            .overflow_hidden()
            // The view title holds no icons on purpose: 刷新 and 全部折叠 act on the file
            // section, so they sit in that section's header the way VS Code puts them
            // (§6.2). An empty action list is a decision, not an omission (§12.2).
            .child(widgets::view_title(
                p,
                "资源管理器",
                Vec::<AnyElement>::new(),
            ));

        // --- 源文件 ---
        let rows = if collapsed {
            Vec::new()
        } else {
            self.explorer_rows()
        };
        let refresh = widgets::press(entity.clone(), move |this, _window, app| {
            // The toolbar icon and the shortcut are one path, so the tree can never
            // reload differently from what F5 advertises (§10.6).
            this.run_menu(crate::menu::Run::Key(crate::commands::Action::Refresh), app);
        });
        let fold = widgets::press(entity.clone(), |this, _window, _app| {
            this.collapse_explorer_tree();
        });
        let header = widgets::section_header_row(
            "explorer-section",
            p,
            &self.explorer_root(),
            collapsed,
            widgets::press(entity.clone(), move |this, _window, _app| {
                this.state.toggle_explorer_section();
            }),
            [
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(pt(space::XS))
                    .h(pt(16.))
                    .mr(pt(space::XS))
                    .flex_none()
                    .bg(badge)
                    .text_color(badge_ink)
                    .text_size(pt(text::LABEL_SM))
                    .child(files.len().to_string())
                    .into_any_element(),
                widgets::icon_action("explorer-refresh", p, Mark::Refresh, Some(refresh))
                    .into_any_element(),
                widgets::icon_action("explorer-collapse", p, Mark::Collapse, Some(fold))
                    .into_any_element(),
            ],
        );
        let column = column
            .child(header)
            .when(!empty, |column| {
                column.child(
                    div()
                        .id("explorer-files")
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .overflow_y_scroll()
                        .track_scroll(&self.class_scroll)
                        // The grouping is missing because the files' own headers have not
                        // been read, not because the jar has no packages — said rather than
                        // left to be inferred. It goes *above* the rows on purpose: a flat
                        // list of a hundred files would otherwise push the sentence below the
                        // fold, where it explains nothing to the reader who needs it (§9.3).
                        .children(
                            (!collapsed)
                                .then(|| self.explorer_note())
                                .flatten()
                                .map(|note| widgets::caption(p, note).px(pt(space::SM))),
                        )
                        .children(rows.into_iter().map(|row| {
                            match row {
                                // A package folds on its arrow, and pressing anywhere else on the
                                // row folds it too — there is nothing else for the row to do.
                                ExplorerRow::Package {
                                    depth,
                                    path,
                                    open,
                                    files: hidden,
                                } => {
                                    let named = path.clone();
                                    let row_entity = entity.clone();
                                    let fold_entity = entity.clone();
                                    let folded = named.clone();
                                    let twisty = widgets::press(fold_entity, move |this, _, _| {
                                        this.toggle_explorer_package(&folded);
                                    });
                                    let row = widgets::tree_row(
                                        (ElementId::from("explorer-package"), path),
                                        p,
                                        Mark::Folder,
                                        // A package is a folder, not a symbol: it sits
                                        // behind the types it holds, so the tree's eye
                                        // starts at the declaration rows.
                                        widgets::Label::in_ink(
                                            widgets::fit_text(&named, 30),
                                            p.description,
                                        ),
                                        Depth::Node {
                                            depth,
                                            open,
                                            twisty,
                                        },
                                        RowState::Rest,
                                        Some(widgets::press(row_entity, move |this, _, _| {
                                            this.toggle_explorer_package(&named);
                                        })),
                                    )
                                    .flex_none();
                                    if open || hidden == 0 {
                                        row.into_any_element()
                                    } else {
                                        row.children(hiding(&chrome, hidden)).into_any_element()
                                    }
                                }
                                // The arrow opens the file's types, which costs a source read;
                                // the rest of the row opens the file, which costs the same read a
                                // tab would. Neither press does the other's job.
                                ExplorerRow::File {
                                    depth,
                                    artifact_id,
                                    name,
                                    active: is_active,
                                    open,
                                    types,
                                } => {
                                    let picked = artifact_id.clone();
                                    let named = name.clone();
                                    let row_entity = entity.clone();
                                    let fold_entity = entity.clone();
                                    let folded = picked.clone();
                                    let twisty = widgets::press(fold_entity, move |this, _, _| {
                                        this.toggle_explorer_unit(&folded);
                                    });
                                    let row = widgets::tree_row(
                                        (ElementId::from("explorer-file"), artifact_id),
                                        p,
                                        Mark::Code,
                                        // A document name is not a symbol, and this row is the
                                        // one that can be *selected* — an override here would
                                        // paint over `list.activeSelectionForeground`.
                                        widgets::Label::plain(widgets::fit_text(&name, 30)),
                                        Depth::Node {
                                            depth,
                                            open,
                                            twisty,
                                        },
                                        if is_active {
                                            RowState::Active
                                        } else {
                                            RowState::Rest
                                        },
                                        Some(widgets::press(
                                            row_entity,
                                            move |this, _window, app| {
                                                if this.state.active_tab.as_deref()
                                                    != Some(picked.as_str())
                                                {
                                                    this.open_source_tab(&picked, &named, app);
                                                }
                                            },
                                        )),
                                    )
                                    .flex_none();
                                    // A file that has never been read shows no figure rather than
                                    // the zero it would imply (§9.3).
                                    if open || types == 0 {
                                        row.into_any_element()
                                    } else {
                                        row.children(hiding(&chrome, types)).into_any_element()
                                    }
                                }
                                ExplorerRow::Type {
                                    depth,
                                    artifact_id,
                                    kind,
                                    name,
                                    line,
                                    open,
                                    members,
                                } => {
                                    let landing = artifact_id.clone();
                                    let named = name.clone();
                                    let row_entity = entity.clone();
                                    let fold_entity = entity.clone();
                                    let folded = landing.clone();
                                    let twisty = widgets::press(fold_entity, move |this, _, _| {
                                        this.toggle_explorer_type(&folded, line);
                                    });
                                    // Only a type that declares something grows an arrow; a twisty
                                    // that folds nothing is a false affordance (§12.2).
                                    let at = if members > 0 {
                                        Depth::Node {
                                            depth,
                                            open,
                                            twisty,
                                        }
                                    } else {
                                        Depth::Leaf { depth }
                                    };
                                    let head = format!("{kind} ");
                                    // Clicking the class name runs out the outline in the same
                                    // gesture that lands the editor on it, so the reader does not
                                    // have to hit the twisty arrow to expand a type. The fold only
                                    // rides along when there are members to show: a type that
                                    // declares nothing has no outline to collapse (§12.2).
                                    let folds = members > 0;
                                    let toggle = landing.clone();
                                    let row = widgets::tree_row(
                                        (
                                            ElementId::from("explorer-type"),
                                            format!("{artifact_id}:{line}"),
                                        ),
                                        p,
                                        Mark::Cube,
                                        // The keyword recedes and the name takes the type ink:
                                        // what the reader is looking for is the type, not the
                                        // word that declared it.
                                        widgets::Label::split(
                                            &head,
                                            p.description,
                                            &name,
                                            p.symbols.r#type,
                                        )
                                        .fitted(30),
                                        at,
                                        RowState::Rest,
                                        Some(widgets::press(
                                            row_entity,
                                            move |this, _window, app| {
                                                this.reveal_line(&landing, &named, line, app);
                                                if folds {
                                                    this.toggle_explorer_type(&toggle, line);
                                                }
                                            },
                                        )),
                                    )
                                    .flex_none();
                                    if open || members == 0 {
                                        row.into_any_element()
                                    } else {
                                        row.children(hiding(&chrome, members)).into_any_element()
                                    }
                                }
                                ExplorerRow::Field {
                                    depth,
                                    artifact_id,
                                    name,
                                    signature,
                                    line,
                                } => member_row(
                                    &entity,
                                    p,
                                    Member {
                                        mark: Mark::Dot,
                                        depth,
                                        artifact_id: &artifact_id,
                                        name: &name,
                                        signature: &signature,
                                        line,
                                        ink: p.symbols.field,
                                    },
                                ),
                                ExplorerRow::Method {
                                    depth,
                                    artifact_id,
                                    name,
                                    signature,
                                    line,
                                } => member_row(
                                    &entity,
                                    p,
                                    Member {
                                        mark: Mark::Play,
                                        depth,
                                        artifact_id: &artifact_id,
                                        name: &name,
                                        signature: &signature,
                                        line,
                                        ink: p.symbols.method,
                                    },
                                ),
                                // A file the reader opened but whose source is still on a worker.
                                // Shown as a row of its own so the count above cannot read as a
                                // file with no types (§9.3).
                                ExplorerRow::Reading { depth } => div()
                                    .flex_none()
                                    .pl(pt(space::SM + layout::INDENT * depth as f32))
                                    .text_color(chrome.description)
                                    .child("正在读取源文件…")
                                    .into_any_element(),
                                ExplorerRow::Failed { depth, message } => div()
                                    .flex_none()
                                    .pl(pt(space::SM + layout::INDENT * depth as f32))
                                    .pr(pt(space::SM))
                                    .text_color(chrome.description)
                                    .child(message)
                                    .into_any_element(),
                            }
                        }))
                        .children(
                            files
                                .is_empty()
                                .then(|| self.explorer_empty_line())
                                .flatten()
                                .map(|line| widgets::caption(p, &line).px(pt(space::SM))),
                        ),
                )
            })
            // VS Code's empty explorer is a view rather than a sentence: while no input
            // has been opened, the column itself carries the action that would fill it.
            // The editor's welcome page repeats the offer because VS Code repeats it
            // there too, and 文件 › 打开文件夹… is where a keyboard user looks (§6.2).
            .when(empty, |column| {
                column.child(self.render_sidebar_empty(cx, p))
            });

        column.into_any_element()
    }

    /// The explorer's own empty view: why nothing is listed, plus the picker that would
    /// change that.
    ///
    /// The sentence is [`Workbench::explorer_empty_line`], the same decision the column
    /// made before — four states, four sentences, never one standing in for all of them
    /// (§9.3). Only the *buttons* are new here, and only while the read is not already
    /// running: offering 打开文件夹… under "正在读取源文件清单…" would be a control that
    /// contradicts the state printed above it.
    fn render_sidebar_empty(&self, cx: &Context<Self>, p: &Palette) -> AnyElement {
        let entity = cx.entity();
        let open = |target: PickTarget| {
            widgets::press(entity.clone(), move |this, _window, app| {
                this.open_and_decompile(target, app);
            })
        };
        let reading = matches!(&self.artifact_index, ViewState::Loading);
        widgets::panel_padded(p, Floor::SideBar, pt(space::MD))
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .gap(pt(space::SM))
            .child(widgets::muted(
                p,
                self.explorer_empty_line()
                    .unwrap_or_else(|| "还没有打开任何输入".to_owned()),
            ))
            .when(!reading, |view| {
                view.child(widgets::button_mark(
                    "explorer-open-dir",
                    p,
                    ButtonKind::Primary,
                    Mark::Inbox,
                    "打开文件夹…",
                    Some(open(PickTarget::DecompileDirectory)),
                ))
                .child(widgets::button_mark(
                    "explorer-open-file",
                    p,
                    ButtonKind::Text(Tone::Primary),
                    Mark::Folder,
                    "打开文件…",
                    Some(open(PickTarget::DecompileFile)),
                ))
            })
            .into_any_element()
    }

    /// The 35px tab strip: one [`widgets::editor_tab`] per open tab, and nothing else.
    ///
    /// VS Code's strip holds tabs and the editor-group controls (split, lock). This one
    /// carries only tabs, because the two actions it used to sit at the right end —
    /// 导出当前 .java / 按包导出整任务 — are `文件` menu rows here, exactly as they are
    /// VS Code's command palette entries rather than strip buttons, and a button bolted
    /// to the tab bar is chrome rather than a control (§6.2).
    fn render_tab_bar(&self, cx: &Context<Self>, p: &Palette) -> AnyElement {
        let entity = cx.entity();
        let chrome = self.chrome();
        let tabs = self.tab_bar_model();
        div()
            .flex_none()
            .w_full()
            .h(pt(layout::TABS))
            .flex()
            .items_center()
            .bg(chrome.tab_bar)
            .border_b_1()
            .border_color(chrome.divider)
            .child(
                div()
                    .id("editor-tabs")
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .children(
                        tabs.into_iter()
                            .enumerate()
                            .map(|(ix, (id, label, active))| {
                                let activate = {
                                    let entity = entity.clone();
                                    let (picked, named) = (id.clone(), label.clone());
                                    Some(widgets::press(entity, move |this, _window, app| {
                                        if this.state.active_tab.as_deref() != Some(picked.as_str())
                                        {
                                            this.open_source_tab(&picked, &named, app);
                                        }
                                    }))
                                };
                                // The cross closes the tab it is painted on, not
                                // whichever tab happens to be focused — VS Code's own
                                // behaviour, and the only reading a reader expects
                                // (§12.2).
                                //
                                // The right-press names the tab the same way: it opens
                                // the menu *on* the tab under the pointer, and the shell
                                // keeps that id rather than the slot, so a strip that
                                // reorders before the next frame cannot aim the menu at
                                // another file.
                                let menu = {
                                    let entity = entity.clone();
                                    let target = id.clone();
                                    Some(widgets::press_secondary(entity, move |this, at, _app| {
                                        this.open_tab_menu(&target, at)
                                    }))
                                };
                                let close = {
                                    let entity = entity.clone();
                                    Some(widgets::press(entity, move |this, _window, app| {
                                        this.drop_tab(&id, app);
                                    }))
                                };
                                widgets::editor_tab(
                                    ("editor-tab", ix),
                                    p,
                                    widgets::fit_text(&label, 26),
                                    active,
                                    activate,
                                    close,
                                    menu,
                                )
                                .into_any_element()
                            }),
                    ),
            )
            .into_any_element()
    }

    /// The find overlay, floating at the top-right of the editor column.
    ///
    /// ⌘F (or 编辑 › 在源码中查找) raises it and the cross puts it away. The
    /// query survives a hide on purpose: clearing it silently would make the next
    /// ⌘F a different search from the one the user left, which is exactly the kind
    /// of state a reader cannot see (§9.3).
    fn render_find(&self, cx: &Context<Self>, p: &Palette) -> AnyElement {
        let entity = cx.entity();
        let step = |forward: bool| {
            let entity = entity.clone();
            Some(widgets::press(entity, move |this, _window, _app| {
                this.step_search(forward);
            }))
        };
        let close = {
            let entity = entity.clone();
            Some(widgets::press(entity, |this, _window, _app| {
                this.state.toggle_find();
            }))
        };
        // The readout is the same figure the status rail carries, so the two can
        // never disagree about how many hits there are.
        let report = self.hit_readout().or_else(|| {
            (!self.search.is_empty() && self.search_applied == self.search)
                .then(|| "没有匹配".to_owned())
        });
        widgets::find_widget(p)
            .child(div().w(pt(180.)).flex_none().child(self.find_input.clone()))
            .children(report.map(|label| widgets::caption(p, label).flex_none()))
            .child(widgets::button(
                "find-prev",
                p,
                ButtonKind::Text(Tone::Primary),
                "上一个",
                step(false),
            ))
            .child(widgets::button(
                "find-next",
                p,
                ButtonKind::Text(Tone::Primary),
                "下一个",
                step(true),
            ))
            .child(widgets::button_mark(
                "find-close",
                p,
                ButtonKind::Text(Tone::Neutral),
                Mark::Cross,
                "关闭",
                close,
            ))
            .into_any_element()
    }

    /// The bottom panel: a 24px tab strip over a 160px list, on the panel floor behind
    /// a 1px top border.
    ///
    /// The strip is [`Workbench::panel_tabs`] — three tabs, because three have a source
    /// of truth on this screen: 问题 reads the diagnostic list, 输出 reads what the shell
    /// knows about its own process, 恢复详情 reads the focused file's markers.
    /// `Source Map` stays off the strip even though the tab enum has it: its rows come
    /// from a per-class source-map query the single-screen flow never runs, so a tab for
    /// it would open an empty panel about data nobody loaded (§12.2).
    ///
    /// The strip's right end carries the two panel-toolbar icons VS Code draws there, and
    /// both are real: 最大化 flips [`crate::state::DesktopState::panel_maximized`], which
    /// is the whole mechanism because no sash can be dragged in this shell yet, and the
    /// cross puts the panel away however it got open (§6.2, §12.2).
    fn render_panel(&self, cx: &Context<Self>, p: &Palette) -> Option<AnyElement> {
        let open = self.state.bottom_tab?;
        let entity = cx.entity();
        let chrome = self.chrome();
        let strip = div()
            .flex_none()
            .w_full()
            .h(pt(layout::PANEL_BAR))
            .flex()
            .items_center()
            .gap(pt(space::SM))
            .px(pt(space::SM))
            .bg(chrome.panel)
            .border_t_1()
            .border_color(chrome.border);
        let strip = Workbench::panel_tabs()
            .into_iter()
            .fold(strip, |strip, tab| {
                let selected = open == tab;
                let press = {
                    let entity = entity.clone();
                    Some(widgets::press(entity, move |this, _window, _app| {
                        let opening = this.state.toggle_bottom(tab).is_some();
                        // The load runs the first time the tab opens: a panel that
                        // re-queried on every collapse would do IO behind a click
                        // that only changes geometry (§7.1).
                        if tab == BottomTab::Diagnostics
                            && opening
                            && matches!(this.diagnostics, ViewState::Idle)
                        {
                            this.load_diagnostics();
                        }
                    }))
                };
                strip.child(widgets::list_row(
                    ("panel-tab", tab as usize),
                    p,
                    Mark::None,
                    tab.label(),
                    if selected {
                        RowState::Active
                    } else {
                        RowState::Rest
                    },
                    press,
                ))
            });
        let strip = strip
            .child(div().flex_1())
            .child(widgets::icon_action(
                "panel-maximize",
                p,
                Mark::Panel,
                Some(widgets::press(entity.clone(), |this, _window, _app| {
                    this.state.toggle_panel_maximize();
                })),
            ))
            .child(widgets::icon_action(
                "panel-close",
                p,
                Mark::Cross,
                Some(widgets::press(entity.clone(), |this, _window, _app| {
                    this.state.close_bottom();
                })),
            ));
        let body = match open {
            BottomTab::Recovery => self.render_recovery_rows(p, &entity),
            BottomTab::Output => self.render_output_rows(),
            // The only tab left is `Diagnostics`; `SourceMap` shares the arm because no
            // control selects it, and were it ever selected the honest content is the
            // same list rather than an invented mapping view.
            _ => self.render_diagnostic_rows(p, &entity),
        };
        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .bg(chrome.panel)
                // Restored, the panel is the height the layout token states; maximised,
                // it grows into whatever the editor column has left, which is the only
                // split this shell can assert without measuring (§12.1).
                .when(self.state.panel_maximized, |panel| panel.flex_1().min_h_0())
                .when(!self.state.panel_maximized, |panel| {
                    panel.flex_none().h(pt(layout::PANEL + layout::PANEL_BAR))
                })
                .child(strip)
                .child(body)
                .into_any_element(),
        )
    }

    /// The panel's output list: [`Workbench::output_lines`], one mono row per fact, on
    /// VS Code's Output channel.
    ///
    /// Nothing here is pressable. The channel reports what the process observed — a data
    /// root, a lifecycle state, a measured scale, the resolved font chain, the last
    /// notice — and a line that looked like a link would promise a target that no service
    /// backs (§12.2). It is the rail's old self-test moved to where VS Code puts such
    /// facts, so the rail can stay about the editor (§10.4, §10.5).
    fn render_output_rows(&self) -> AnyElement {
        let chrome = self.chrome();
        div()
            .id("panel-output")
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .px(pt(space::SM))
            .py(pt(space::XS))
            .text_color(chrome.description)
            .text_size(pt(text::MONO_SM))
            .children(self.output_lines().into_iter().map(|line| {
                div()
                    .w_full()
                    .flex_none()
                    .truncate()
                    .child(line)
                    .into_any_element()
            }))
            .into_any_element()
    }

    /// The panel's diagnostics list, driven by [`Workbench::panel_plan`] so the
    /// headless assertion and the painted rows are the same decision (§9.3).
    fn render_diagnostic_rows(&self, p: &Palette, entity: &Entity<Self>) -> AnyElement {
        let plan = self.panel_plan();
        let rows: &[crate::view::DiagnosticItem] = match &self.diagnostics {
            ViewState::Ready(rows) => rows,
            _ => &[],
        };
        let list = div()
            .id("panel-diagnostics")
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .overflow_y_scroll();
        match plan {
            PanelPlan::Loading => widgets::loading_state(p, "读取诊断…")
                .px(pt(space::SM))
                .into_any_element(),
            PanelPlan::Error { message } => {
                let retry = {
                    let entity = entity.clone();
                    Some(widgets::press(entity, |this, _window, _app| {
                        this.load_diagnostics();
                    }))
                };
                widgets::error_state("panel-error", p, &message, true, retry).into_any_element()
            }
            _ => list
                .children(rows.iter().enumerate().map(|(ix, row)| {
                    let jump = reported_line(row.position.as_deref());
                    let handler = jump.map(|line| {
                        let entity = entity.clone();
                        widgets::press(entity, move |this, _window, _app| {
                            this.locate(line);
                        })
                    });
                    // A finding that resolves no source line is still listed, but it
                    // earns no pointer and no jump — the panel cannot scroll to a line
                    // the data did not report (§9.3).
                    let label = match &row.position {
                        Some(position) => format!("{position} · {} · {}", row.code, row.title),
                        None => format!("{} · {}", row.code, row.title),
                    };
                    widgets::list_row(
                        ("diag-row", ix),
                        p,
                        Mark::for_severity(&row.severity),
                        label,
                        if self.state.selected_diagnostic.as_deref() == Some(row.id.as_str()) {
                            RowState::Active
                        } else {
                            RowState::Rest
                        },
                        handler,
                    )
                    .flex_none()
                    .into_any_element()
                }))
                .children(
                    (plan == PanelPlan::Empty)
                        .then(|| widgets::caption(p, "没有诊断记录").px(pt(space::SM))),
                )
                .into_any_element(),
        }
    }

    /// The panel's recovery list: the inline markers the focused source actually
    /// carries, each one jumpable to its own line.
    fn render_recovery_rows(&self, p: &Palette, entity: &Entity<Self>) -> AnyElement {
        let markers: Vec<&crate::view::SourceMarker> = match self.body.as_ref() {
            Some(body) => {
                let mut rows: Vec<&crate::view::SourceMarker> = body.markers.values().collect();
                rows.sort_by_key(|marker| marker.line);
                rows
            }
            None => Vec::new(),
        };
        let none = markers.is_empty();
        div()
            .id("panel-recovery")
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .children(markers.into_iter().enumerate().map(|(ix, marker)| {
                let line = marker.line;
                let handler = {
                    let entity = entity.clone();
                    widgets::press(entity, move |this, _window, _app| {
                        this.locate(line);
                    })
                };
                widgets::list_row(
                    ("recovery-row", ix),
                    p,
                    Mark::for_severity(&marker.severity),
                    format!("L{line} · {} · {}", marker.code, marker.text),
                    RowState::Rest,
                    Some(handler),
                )
                .flex_none()
                .into_any_element()
            }))
            .children(
                none.then(|| widgets::caption(p, "该文件没有需要恢复的位置").px(pt(space::SM))),
            )
            .into_any_element()
    }

    /// Writes the focused class's published source bytes to the export dir. A
    /// missing dir or focus is reported, never guessed at (§9.3).
    ///
    /// Reachable from the shell as well as from this module: 文件 ▸ 导出当前文件 is the
    /// entry point now that the tab strip carries no export buttons (§6.2).
    pub(crate) fn export_active_source(&mut self, export_dir: &str) {
        let Some(id) = self.state.active_tab.clone() else {
            self.notice = Some("没有可导出的源码".into());
            return;
        };
        if export_dir.trim().is_empty() {
            self.notice = Some("先选择一个导出目录".into());
            return;
        }
        // Read through a borrow of the loaded index: the name belongs to the data,
        // and copying the whole list to find one row is what the old frame did.
        let name = match &self.artifact_index {
            ViewState::Ready(rows) => rows
                .iter()
                .find(|(artifact, _)| artifact.to_string() == id)
                .map(|(_, name)| name.clone()),
            _ => None,
        };
        let Some(name) = name else {
            self.notice = Some("该类不在当前索引里，无法导出".into());
            return;
        };
        self.export_one(id, name);
    }

    /// The editor's source pane: the focused class's lines, virtualised, syntax
    /// coloured and gutter-numbered. The search row and the paging buttons that
    /// used to sit above it are gone — ⌘F floats an overlay over the column, the
    /// wheel moves the viewport and the status rail reports `行 N–M / 总行`, which
    /// is how VS Code spends the same 22px of chrome (§12.1).
    fn render_source_pane(&mut self, cx: &mut Context<Self>, p: &Palette) -> AnyElement {
        let Some(id) = self.state.active_tab.clone() else {
            return widgets::empty_state(
                "no-source-tab",
                p,
                "未选择类",
                "从资源管理器的源文件列表选择一个类查看反编译源码。",
                None,
                None,
            )
            .into_any_element();
        };
        // The cache is per generation: adopt this tab's model when the body still
        // describes another one. Read through a borrow and stored behind an `Rc`,
        // so switching tabs costs a pointer copy rather than the whole text
        // (M6-WF-02 render budget — the frame used to clone a `SourceView`).
        if self.body.as_ref().is_none_or(|body| body.id != id) {
            self.adopt_source(&id);
        }
        if self.body.as_ref().is_none_or(|body| body.id != id) {
            return self.render_source_state(&id, p, cx);
        }

        // --- the virtualised rows ---
        let palette = *p;
        let shell = cx.entity();
        let body_count = self.body.as_ref().map_or(0, |body| body.text.line_count());
        // `uniform_list` only calls back for the rows the viewport can see, which
        // is what replaces egui's manual `first_row..end` slicing: the lexer runs
        // for those rows alone, and the checkpoint cache in `SourceBody` keeps a
        // page turn from re-reading lines it has already coloured (M6-WF-02).
        let rows: UniformList = uniform_list(
            "source-body",
            body_count,
            cx.processor(
                move |this, range: std::ops::Range<usize>, window: &mut Window, _cx| {
                    let Some(body) = this.body.as_ref() else {
                        return Vec::new();
                    };
                    // The line a locate landed on, which is not the viewport: the
                    // reader can scroll away and the band stays where they landed.
                    let landed = this.located;
                    let sel = this.selection;
                    let mono = theme::font_for(&window.text_style(), true);
                    // Four tokens and no invented ink: `editorLineNumber.foreground`
                    // for a resting row, `.activeForeground` for a hit's or the landed
                    // line's number, `editor.findMatchBackground` — which VS Code paints
                    // *behind* the match rather than in place of its text, so it becomes a
                    // band — and `editor.lineHighlightBackground` for the landed line.
                    let gutter = theme::ink(palette.gutter);
                    let current = theme::ink(palette.gutter_active);
                    let matched = theme::ink(palette.find_match);
                    let band = theme::alpha(palette.find_match, 0.9);
                    let landed_band = theme::ink(palette.line_highlight);
                    range
                        .map(|ix| {
                            let line = body.text.line(ix);
                            let number = ix + 1;
                            let hit = body.hits.contains(&number);
                            let located = landed == Some(number);
                            let picked = sel.and_then(|s| s.range_on_line(ix, line.len()));
                            let runs =
                                line_runs(line, &body.spans(ix), &palette, mono.clone(), picked);
                            let marker = body.markers.get(&number);
                            div()
                                .flex()
                                .items_start()
                                .gap(pt(space::XS))
                                .h(SOURCE_ROW)
                                .w_full()
                                .overflow_hidden()
                                .px(pt(space::XS))
                                // A row only leaves the editor floor because something
                                // put it there — a search hit or a locate. A search hit
                                // wins the band, since it is the narrower claim: the
                                // locate marks where the reader arrived, the hit marks
                                // what they asked to find.
                                .when(located, |row| row.bg(landed_band))
                                .when(hit, |row| row.bg(band))
                                .child(
                                    // The leading mark names the hit; the band makes
                                    // it findable at a glance in both palettes.
                                    if hit {
                                        widgets::mark_element(
                                            Mark::Right,
                                            widgets::MARK_SM,
                                            matched,
                                        )
                                        .into_any_element()
                                    } else {
                                        div().w(widgets::MARK_SM).flex_none().into_any_element()
                                    },
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(pt(text::MONO_MD))
                                        .font_family(theme::mono_family())
                                        .text_color(if hit || located { current } else { gutter })
                                        .child(format!("{number:>4}")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(pt(text::MONO_MD))
                                        .child(StyledText::new(line.to_owned()).with_runs(runs)),
                                )
                                .child(
                                    marker
                                        .map(|marker| {
                                            // The marker's severity colour is resolved from
                                            // the *active* palette, never from a hardcoded one.
                                            let ink = theme::ink(severity_ink(
                                                &marker.severity,
                                                &palette,
                                            ));
                                            div()
                                                .flex_none()
                                                .text_size(pt(text::MONO_SM))
                                                .font_family(theme::mono_family())
                                                .text_color(ink)
                                                .child(format!("[{}]", marker.code))
                                                .into_any_element()
                                        })
                                        .unwrap_or_else(|| gpui::Empty.into_any_element()),
                                )
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .flex_1()
        .min_h_0()
        .w_full()
        .track_scroll(self.source_scroll.clone());

        // --- mouse-driven selection handlers ---
        let press = {
            let shell = shell.clone();
            widgets::press_at(shell, |this, at, clicks, window, _app| {
                if let Some((line, col)) = this.place_at(at, window) {
                    this.select_at(line, col, clicks >= 2);
                } else {
                    this.clear_selection();
                }
            })
        };
        let drag = {
            let shell = shell.clone();
            widgets::drag_to(shell, |this, at, window, _app| {
                if let Some((line, col)) = this.place_at(at, window) {
                    this.extend_selection(line, col);
                }
            })
        };
        let lift = widgets::release(shell, |this, _window, _app| this.end_drag());

        rows.on_mouse_down(MouseButton::Left, press)
            .on_mouse_move(drag)
            .on_mouse_up(MouseButton::Left, lift)
            .into_any_element()
    }

    /// The four non-ready states of the source pane's data, kept visibly apart
    /// (§9.3): `Idle`/`Empty` get the empty card plus the action that fills it,
    /// `Loading` says so in words, and `Error` repeats the message verbatim.
    fn render_source_state(&self, id: &str, p: &Palette, cx: &Context<Self>) -> AnyElement {
        let state = self.tab_content.get(id);
        let entity = cx.entity();
        let reload = {
            let id = id.to_owned();
            Some(widgets::press(entity, move |this, _window, _app| {
                this.ensure_tab_loaded(&id);
            }))
        };
        match state {
            Some(ViewState::Loading) | None => {
                widgets::loading_state(p, "查询中…").into_any_element()
            }
            Some(ViewState::Error(message)) => {
                widgets::error_state("source-error", p, message, true, reload).into_any_element()
            }
            Some(ViewState::Empty) => widgets::empty_state(
                "source-empty",
                p,
                "没有记录",
                "源码通过 Artifact Service 读取，不在 UI 线程解码。",
                Some("重新加载"),
                reload,
            )
            .into_any_element(),
            Some(ViewState::Idle) => widgets::empty_state(
                "source-idle",
                p,
                "尚未加载",
                "源码通过 Artifact Service 读取，不在 UI 线程解码。",
                Some("重新加载"),
                reload,
            )
            .into_any_element(),
            // A `Ready` model without a body means the cache was dropped for this
            // very frame; the next one adopts it. Saying "查询中…" would lie.
            Some(ViewState::Ready(_)) => gpui::Empty.into_any_element(),
        }
    }

    /// Runs the find cycle from a button press, reporting the same way the
    /// shortcut does (§9.3: a press that cannot be honoured says so).
    pub(crate) fn step_search(&mut self, forward: bool) {
        if self.search.is_empty() {
            self.notice = Some("type a search term first".into());
            return;
        }
        let Some(text) = self.source_text() else {
            self.notice = Some("no source tab is open to search".into());
            return;
        };
        if let Some(line) = self.advance_search(&text.text, forward) {
            self.locate(line);
        }
    }
}

// The screen needs a display, but every decision it makes on the way to a widget
// is a free function, and those are what could silently start lying about the
// data (§9.3). Tested headless, like the rest of the crate (DT-027).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Theme;

    #[test]
    fn severity_ink_never_borrows_an_unearned_colour() {
        let p = style::palette(Theme::Light);
        assert_eq!(severity_ink("Error", p), p.error);
        assert_eq!(severity_ink("Fatal", p), p.error);
        // An unrecognised severity stays the inactive ink instead of guessing.
        assert_eq!(severity_ink("nonsense", p), p.disabled);
    }

    #[test]
    fn span_color_follows_the_palette_syntax_roles() {
        let p = style::palette(Theme::Light);
        assert_eq!(span_color(TokenKind::Normal, p), p.foreground);
        assert_eq!(span_color(TokenKind::Keyword, p), p.syntax.keyword);
        assert_eq!(span_color(TokenKind::Comment, p), p.syntax.comment);
    }

    #[test]
    fn an_outline_row_colours_the_symbol_and_not_its_letters() {
        // The name is matched as a whole word, so a declaration that merely contains
        // the same letters earns no run — the row must not claim a symbol the outline
        // never named (§9.3).
        assert_eq!(declaration_span("private int count", "count"), Some(12..17));
        assert_eq!(
            declaration_span("public String greet(String who)", "greet"),
            Some(14..19)
        );
        assert_eq!(declaration_span("getCount()", "count"), None);
        assert_eq!(declaration_span("int counting", "count"), None);
        // No signature, and no name to place inside one.
        assert_eq!(declaration_span("private int count", ""), None);
        assert_eq!(declaration_span("", "count"), None);
        // A non-ASCII name still has to start and end on a character boundary, which
        // is what `StyledText::with_highlights` asserts on.
        let declared = "private int 计数";
        let range = declaration_span(declared, "计数").expect("the name is declared");
        assert_eq!(&declared[range.clone()], "计数");
        assert!(declared.is_char_boundary(range.start) && declared.is_char_boundary(range.end));
        // The outline's ink is deliberately not the ink the editor paints the same
        // declaration with, or the tree reads as a column of source.
        let p = style::palette(Theme::Dark);
        assert_ne!(p.symbols.method, p.foreground);
        assert_ne!(p.symbols.field, p.syntax.r#type);
    }

    #[test]
    fn a_panel_row_only_jumps_to_a_line_the_data_reported() {
        // `L123` and `L123:4` name a source line; a bytecode offset and a missing
        // position do not, so those rows must earn no jump (§9.3).
        assert_eq!(reported_line(Some("L1")), Some(1));
        assert_eq!(reported_line(Some("L123:40")), Some(123));
        assert_eq!(reported_line(Some("@0x1f")), None);
        assert_eq!(reported_line(Some("L")), None);
        assert_eq!(reported_line(Some("L12x")), None);
        assert_eq!(reported_line(None), None);
    }

    /// Every span sequence tiles its line, which is what keeps
    /// `StyledText::with_runs` from tripping its debug assertion on a row.
    #[test]
    fn line_runs_cover_the_whole_line() {
        let p = style::palette(Theme::Light);
        let font = gpui::font(theme::mono_family());
        for line in [
            "public class Foo {",
            "// 注释 with CJK",
            "    int i = 1; /* block */",
            "",
            "\tString s = \"\\u4e2d\";",
        ] {
            let mut state = highlight::LineState::default();
            let spans = highlight::highlight_line(line, &mut state);
            let runs = line_runs(line, &spans, p, font.clone(), None);
            let covered: usize = runs.iter().map(|run| run.len).sum();
            assert_eq!(covered, line.len(), "runs do not tile {line:?}");
            assert!(
                runs.iter().all(|run| line.is_char_boundary(run.len)),
                "a run split a character in {line:?}"
            );
        }
    }
}
