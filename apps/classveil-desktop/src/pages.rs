//! The single decompiler screen (JRX-TECH-013 §12; product directive: 纯反编译器).
//!
//! Classveil Desktop is a decompiler, not a project workbench: this module
//! composes [`crate::widgets`] and the shell state in [`crate::app`] into one
//! body — open a jar / war / zip / class file (or a directory), watch the engine
//! run in the background, then read the generated Java source. The project and
//! task the pipeline needs are background machinery behind [`crate::runtime`];
//! none of those concepts surface here.
//!
//! Nothing in this module queries a service, spawns a job or decides a business
//! rule — every value already sits in a [`crate::view`] model or an app field,
//! and every press turns back into one call on the shell that owns the services.
//! A column, chip or line appears only when the data really reports it (§9.3).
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
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, StyledText,
    TextRun, UniformList, Window, div, prelude::*, uniform_list,
};

use crate::app::{BodyPlan, SOURCE_PAGE_ROWS, SOURCE_ROW, Workbench};
use crate::highlight::{self, TokenKind};
use crate::state::{PickTarget, ViewState};
use crate::style::{self, Palette, Tone, space, text};
use crate::widgets::theme::{self, pt};
use crate::widgets::{self, ButtonKind, Mark};

// ---------------------------------------------------------------------------
// Colour decisions (pure, so they are testable without a display)
// ---------------------------------------------------------------------------

/// The Java token colour, taken from the active palette's syntax roles. The
/// design system keeps the semantic status colours for state only (§14.1).
///
/// Reported as the token rather than as a painted colour: the same value answers
/// for the row run, the gutter mark and the truth test below.
#[must_use]
fn span_color(kind: TokenKind, p: &Palette) -> style::Rgb {
    let syntax = p.syntax();
    match kind {
        TokenKind::Keyword => syntax.keyword,
        TokenKind::Type => syntax.r#type,
        TokenKind::Annotation => syntax.annotation,
        TokenKind::String | TokenKind::Char => syntax.literal,
        TokenKind::Number => syntax.number,
        TokenKind::Comment => syntax.comment,
        TokenKind::Normal => p.on_surface,
    }
}

/// The ink of a severity label (`Error`, `uncertain`, …) as a design token, so
/// the caller can paint it as text or as a mark (§14.1). An unknown severity
/// stays `on-surface-variant`: it never borrows a status colour.
#[must_use]
fn severity_ink(severity: &str, p: &Palette) -> style::Rgb {
    let tone = style::tone_for_severity(severity);
    if tone == Tone::Neutral {
        p.on_surface_variant
    } else {
        p.accent(tone)
    }
}

/// The runs of one source line, in the order the lexer produced them.
///
/// `TextRun.len` counts **utf-8 bytes**, which is exactly what
/// [`highlight::span_runs`] reports, so no index conversion happens here — and
/// `StyledText::with_runs` asserts that the runs tile the line, which is what
/// makes a short run visible instead of silently eating the rest of the row.
fn line_runs(line: &str, spans: &[highlight::Span], p: &Palette, font: gpui::Font) -> Vec<TextRun> {
    highlight::span_runs(line, spans)
        .into_iter()
        .map(|(range, kind)| TextRun {
            len: range.len(),
            font: font.clone(),
            color: theme::ink(span_color(kind, p)),
            background_color: None,
            underline: None,
            strikethrough: None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// The screen
// ---------------------------------------------------------------------------

impl Workbench {
    /// The one and only body: open an input, watch the engine run, then read
    /// the generated Java source. Project and task are background machinery
    /// behind [`crate::runtime::TaskRunner`]; none of that surfaces here.
    ///
    /// Branching goes through [`Workbench::body_plan`] rather than re-reading the
    /// state, so the headless test and the painted frame can never disagree
    /// about which of the three screens is showing (§9.3).
    pub(crate) fn render_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette();
        match self.body_plan() {
            BodyPlan::Running { .. } => self.render_progress(p),
            BodyPlan::Idle { .. } => self.render_open_prompt(cx, p),
            BodyPlan::Loaded { .. } => self.render_browser(cx, p),
        }
    }

    /// The idle screen: a prompt to open an input. An artifact-index error (a
    /// finished task with no readable source) is reported above the prompt,
    /// never hidden (§9.1).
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
        let card = widgets::card(p).child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(pt(space::SM))
                .pt(pt(space::XL))
                .pb(pt(space::XL))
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
                            ButtonKind::Outlined,
                            Mark::Inbox,
                            "打开目录…",
                            Some(open(PickTarget::DecompileDirectory)),
                        )),
                )
                .child(widgets::caption(p, "也可以把文件直接拖到窗口上。")),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(error)
            .child(card)
            .into_any_element()
    }

    /// The running screen: the shell states only that the engine is working and
    /// echoes the last real progress notice — no fabricated percentage (§9.3).
    fn render_progress(&self, p: &Palette) -> AnyElement {
        widgets::card(p)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(pt(space::MD))
                    .pt(pt(space::XL))
                    .pb(pt(space::XL))
                    .child(widgets::title(p, "正在反编译…"))
                    .child(widgets::muted(
                        p,
                        self.notice
                            .clone()
                            .unwrap_or_else(|| "引擎正在处理输入，请稍候".to_owned()),
                    )),
            )
            .into_any_element()
    }

    /// The loaded screen: a class list on the left, the selected class's source
    /// on the right, plus open-another and export-to-file actions.
    fn render_browser(&mut self, cx: &mut Context<Self>, p: &Palette) -> AnyElement {
        let entity = cx.entity();
        let index: Vec<(ArtifactId, String)> = match &self.artifact_index {
            ViewState::Ready(rows) => rows.clone(),
            _ => return gpui::Empty.into_any_element(),
        };
        let active = self.state.active_tab.clone();
        let export_dir = self.paths.export_dir.trim().to_string();
        let count = index.len();
        let shown = if export_dir.is_empty() {
            "导出目录：未设置".to_owned()
        } else {
            format!("导出目录：{}", widgets::fit_text(&export_dir, 28))
        };
        let export_index = index.clone();
        let export_entity = entity.clone();
        let export_dir_for_press = export_dir.clone();
        let open = |target: PickTarget| {
            widgets::press(entity.clone(), move |this, _window, app| {
                this.open_and_decompile(target, app);
            })
        };

        // --- action row ---
        let actions = div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(pt(space::SM))
            .child(widgets::button_mark(
                "browser-open-file",
                p,
                ButtonKind::Outlined,
                Mark::Folder,
                "打开文件…",
                Some(open(PickTarget::DecompileFile)),
            ))
            .child(widgets::button_mark(
                "browser-open-dir",
                p,
                ButtonKind::Outlined,
                Mark::Inbox,
                "打开目录…",
                Some(open(PickTarget::DecompileDirectory)),
            ))
            .child(widgets::vsep(p))
            .child(widgets::caption(p, format!("{count} 个类")))
            .child(div().flex_1())
            .child(widgets::mono_muted(p, shown))
            .child(widgets::button(
                "browser-pick-export",
                p,
                ButtonKind::Text(Tone::Primary),
                "选择导出目录…",
                Some(widgets::press(entity.clone(), move |this, _window, app| {
                    this.browse(PickTarget::ExportDirectory, app);
                })),
            ))
            .child(widgets::button_mark(
                "browser-export",
                p,
                ButtonKind::Primary,
                Mark::Clipboard,
                "导出当前 .java",
                Some(widgets::press(export_entity, move |this, _window, _app| {
                    this.export_active_source(&export_index, &export_dir_for_press);
                })),
            ))
            .mb(pt(space::MD));

        // --- class list ---
        let list = widgets::card_padded(p, pt(space::SM))
            .w(pt(264.))
            .flex_none()
            .h_full()
            .overflow_hidden()
            .child(widgets::title(p, "类 Classes"))
            .child(
                div()
                    .id("class-list")
                    .flex_1()
                    .w_full()
                    .mt(pt(space::XS))
                    .flex()
                    .flex_col()
                    .gap(pt(space::XS))
                    .overflow_y_scroll()
                    .track_scroll(&self.class_scroll)
                    .children(index.iter().enumerate().map(|(ix, (artifact, name))| {
                        let id = artifact.to_string();
                        let is_active = active.as_deref() == Some(id.as_str());
                        let label = widgets::fit_text(name, 30);
                        let picked = id.clone();
                        let named = name.clone();
                        let row_entity = entity.clone();
                        widgets::pill(
                            ("class-row", ix),
                            p,
                            label,
                            is_active,
                            Some(widgets::press(row_entity, move |this, _window, app| {
                                if this.state.active_tab.as_deref() != Some(picked.as_str()) {
                                    let (id, name) = (picked.clone(), named.clone());
                                    this.open_source_tab(&id, &name, app);
                                }
                            })),
                        )
                        .flex_none()
                        .into_any_element()
                    })),
            );

        // --- source pane ---
        let source = div()
            .child(self.render_source_pane(cx, p))
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden();

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(actions)
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .gap(pt(space::MD))
                    .overflow_hidden()
                    .child(list)
                    .child(source),
            )
            .into_any_element()
    }

    /// Writes the focused class's published source bytes to the export dir. A
    /// missing dir or focus is reported, never guessed at (§9.3).
    fn export_active_source(&mut self, index: &[(ArtifactId, String)], export_dir: &str) {
        let Some(id) = self.state.active_tab.clone() else {
            self.notice = Some("没有可导出的源码".into());
            return;
        };
        if export_dir.trim().is_empty() {
            self.notice = Some("先选择一个导出目录".into());
            return;
        }
        let name = index
            .iter()
            .find(|(artifact, _)| artifact.to_string() == id)
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| "Source.java".to_owned());
        self.export_one(id, name);
    }

    /// The right pane: the focused class's source, paged, searchable and
    /// syntax-coloured. Line numbers, colours and inline markers all read from
    /// the published content; nothing is fabricated (§9.3).
    fn render_source_pane(&mut self, cx: &mut Context<Self>, p: &Palette) -> AnyElement {
        let Some(id) = self.state.active_tab.clone() else {
            return widgets::empty_state(
                "no-source-tab",
                p,
                "未选择类",
                "从左侧列表选择一个类查看反编译源码。",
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

        let entity = cx.entity();
        let total = self.body.as_ref().map_or(0, |body| body.text.line_count());
        // The list owns the scroll position; the shell only asks it to move.
        let top = self.top_row().min(total.saturating_sub(1));
        let from = (top + 1).min(total);
        let to = (top + SOURCE_PAGE_ROWS).min(total);
        let hits = if self.search_hits.is_empty() {
            None
        } else {
            Some(format!(
                "{} / {} 命中",
                self.search_pos + 1,
                self.search_hits.len()
            ))
        };
        let misses =
            hits.is_none() && !self.search.is_empty() && self.search_applied == self.search;
        let file_name = self
            .body
            .as_ref()
            .map_or_else(String::new, |body| body.text.display_name.clone());
        let source_entity = entity.clone();

        // --- search row ---
        let search = div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(pt(space::SM))
            .child(widgets::title(p, widgets::fit_text(&file_name, 40)))
            .child(div().flex_1())
            .child(
                hits.map(|label| widgets::caption(p, label).into_any_element())
                    .unwrap_or_else(|| {
                        if misses {
                            widgets::caption(p, "没有匹配").into_any_element()
                        } else {
                            gpui::Empty.into_any_element()
                        }
                    }),
            )
            .child(div().w(pt(180.)).flex_none().child(self.find_input.clone()))
            .child(widgets::button(
                "find-prev",
                p,
                ButtonKind::Text(Tone::Primary),
                "上一个",
                Some(widgets::press(
                    source_entity.clone(),
                    |this, _window, _app| {
                        this.step_search(false);
                    },
                )),
            ))
            .child(widgets::button(
                "find-next",
                p,
                ButtonKind::Text(Tone::Primary),
                "下一个",
                Some(widgets::press(source_entity, |this, _window, _app| {
                    this.step_search(true);
                })),
            ))
            .mb(pt(space::SM));

        // --- paging row ---
        let paging = div()
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .gap(pt(space::SM))
            .child(widgets::button(
                "page-prev",
                p,
                ButtonKind::Text(Tone::Primary),
                "上一页",
                Some(widgets::press(entity.clone(), |this, _window, _app| {
                    this.turn_page(this.first_row.saturating_sub(SOURCE_PAGE_ROWS));
                })),
            ))
            .child(widgets::button(
                "page-next",
                p,
                ButtonKind::Text(Tone::Primary),
                "下一页",
                Some(widgets::press(entity.clone(), |this, _window, _app| {
                    let total = this.body.as_ref().map_or(0, |body| body.text.line_count());
                    this.turn_page(
                        (this.first_row + SOURCE_PAGE_ROWS).min(total.saturating_sub(1)),
                    );
                })),
            ))
            .child(widgets::button(
                "page-top",
                p,
                ButtonKind::Text(Tone::Primary),
                "回到顶部",
                Some(widgets::press(entity, |this, _window, _app| {
                    this.turn_page(0);
                })),
            ))
            .child(widgets::mono_muted(p, format!("行 {from}–{to} / {total}")))
            .mb(pt(space::SM));

        // --- the virtualised rows ---
        let palette = *p;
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
                    let mono = theme::font_for(&window.text_style(), true);
                    let primary = theme::ink(palette.primary);
                    let gutter = theme::ink(palette.outline);
                    range
                        .map(|ix| {
                            let line = body.text.line(ix);
                            let number = ix + 1;
                            let hit = body.hits.contains(&number);
                            let runs = line_runs(line, &body.spans(ix), &palette, mono.clone());
                            let marker = body.markers.get(&number);
                            div()
                                .flex()
                                .items_start()
                                .gap(pt(space::XS))
                                .h(SOURCE_ROW)
                                .w_full()
                                .overflow_hidden()
                                .child(
                                    // A hit is marked before the number instead of under a
                                    // band: the row stays readable in both palettes.
                                    if hit {
                                        widgets::mark_element(
                                            Mark::Right,
                                            widgets::MARK_SM,
                                            primary,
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
                                        .text_color(if hit { primary } else { gutter })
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
        .w_full()
        .track_scroll(self.source_scroll.clone());

        widgets::card_padded(p, pt(space::MD))
            .flex_1()
            .w_full()
            .h_full()
            .overflow_hidden()
            .child(search)
            .child(paging)
            .child(rows)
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

    /// Scrolls the source list to `row` and keeps the paging readout in step.
    pub(crate) fn turn_page(&mut self, row: usize) {
        self.first_row = row;
        self.pending_scroll = Some(row);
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
        // An unrecognised severity stays neutral instead of guessing a colour.
        assert_eq!(severity_ink("nonsense", p), p.on_surface_variant);
    }

    #[test]
    fn span_color_follows_the_palette_syntax_roles() {
        let p = style::palette(Theme::Light);
        assert_eq!(span_color(TokenKind::Normal, p), p.on_surface);
        assert_eq!(span_color(TokenKind::Keyword, p), p.syntax().keyword);
        assert_eq!(span_color(TokenKind::Comment, p), p.syntax().comment);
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
            let runs = line_runs(line, &spans, p, font.clone());
            let covered: usize = runs.iter().map(|run| run.len).sum();
            assert_eq!(covered, line.len(), "runs do not tile {line:?}");
            assert!(
                runs.iter().all(|run| line.is_char_boundary(run.len)),
                "a run split a character in {line:?}"
            );
        }
    }
}
