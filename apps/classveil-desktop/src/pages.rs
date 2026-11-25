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
//! [`crate::app::ClassveilApp`]'s fields are `pub(crate)`, so this body is
//! written as an `impl` of the same type; the state it touches never leaves the
//! crate.

use classveil_application::common::ArtifactId;

use crate::app::{ClassveilApp, SOURCE_PAGE_ROWS};
use crate::highlight::{self, TokenKind};
use crate::state::{PickTarget, ViewState};
use crate::style::{self, Palette, Tone};
use crate::view::SourceMarker;
use crate::widgets::{self, ButtonKind, Mark};

/// Rows one source viewport reserves before it pages (`Table::row_height` is
/// `body-md` plus 8px of padding on each side, ≈ 33px).
const ROW: f32 = 33.0;

/// The four non-ready states of the source pane's data, kept visibly apart
/// (§9.3): `Idle`/`Empty` get the empty card plus the action that fills it,
/// `Loading` says so in words, and `Error` repeats the message verbatim.
/// Returns `true` when the user asked for a (re)load.
fn page_state<T>(
    ui: &mut egui::Ui,
    p: &Palette,
    state: &ViewState<T>,
    hint: &str,
    action: &str,
) -> bool {
    match state {
        ViewState::Ready(_) => false,
        ViewState::Loading => {
            widgets::loading_state(ui, p, "查询中…");
            false
        }
        ViewState::Idle => widgets::empty_state(ui, p, "尚未加载", hint, Some(action)),
        ViewState::Empty => widgets::empty_state(ui, p, "没有记录", hint, Some(action)),
        ViewState::Error(message) => widgets::error_state(ui, p, message, true),
    }
}

/// The Java token colour, taken from the active palette's syntax roles. The
/// design system keeps the semantic status colours for state only (§14.1).
fn span_color(kind: TokenKind, p: &Palette) -> egui::Color32 {
    let syntax = p.syntax();
    style::color(match kind {
        TokenKind::Keyword => syntax.keyword,
        TokenKind::Type => syntax.r#type,
        TokenKind::Annotation => syntax.annotation,
        TokenKind::String | TokenKind::Char => syntax.literal,
        TokenKind::Number => syntax.number,
        TokenKind::Comment => syntax.comment,
        TokenKind::Normal => p.on_surface,
    })
}

/// The ink of a severity label (`Error`, `uncertain`, …) as a design token, so
/// the caller can paint it as text or as a mark (§14.1). An unknown severity
/// stays `on-surface-variant`: it never borrows a status colour.
fn severity_ink(severity: &str, p: &Palette) -> style::Rgb {
    let tone = style::tone_for_severity(severity);
    if tone == Tone::Neutral {
        p.on_surface_variant
    } else {
        p.accent(tone)
    }
}

/// One source row resolved *before* painting: the lexer, the marker lookup and
/// the search-hit test all run while `self` is still free, so the draw closure
/// never borrows the app and the rendered window stays inside the budget of
/// [`SOURCE_PAGE_ROWS`] rows.
struct RenderedRow {
    /// The 1-based source line.
    number: usize,
    /// The syntax runs of the line, verbatim text.
    spans: Vec<highlight::Span>,
    /// Whether the current find query hits this line.
    hit: bool,
    /// The diagnostic / uncertainty marker anchored on this line.
    marker: Option<SourceMarker>,
}

impl ClassveilApp {
    // ---------------------------------------------------------------------
    // The single decompiler screen (no project / task / input concepts).
    // ---------------------------------------------------------------------

    /// The one and only body: open an input, watch the engine run, then read
    /// the generated Java source. Project and task are background machinery
    /// behind [`crate::runtime::TaskRunner`]; none of that surfaces here.
    pub(crate) fn render_decompiler(&mut self, ui: &mut egui::Ui) {
        let p = self.palette();
        if self.state.busy {
            self.render_progress(ui, p);
            return;
        }
        let has_sources =
            matches!(&self.artifact_index, ViewState::Ready(rows) if !rows.is_empty());
        if has_sources {
            self.render_browser(ui, p);
        } else {
            self.render_open_prompt(ui, p);
        }
    }

    /// The idle screen: a prompt to open an input. An artifact-index error (a
    /// finished task with no readable source) is reported above the prompt,
    /// never hidden (§9.1).
    fn render_open_prompt(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut open_file = false;
        let mut open_dir = false;
        if let ViewState::Error(message) = &self.artifact_index {
            widgets::error_state(ui, p, message, false);
            ui.add_space(style::space::LG);
        }
        widgets::card(ui, p, |ui| {
            ui.add_space(style::space::XL);
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.label(widgets::title(p, "Classveil · Java 反编译器"));
                ui.add_space(style::space::SM);
                ui.label(widgets::muted(
                    p,
                    "打开一个 jar / war / zip / class 文件或目录，反编译后在此浏览生成的 Java 源码。",
                ));
                ui.add_space(style::space::MD);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = style::space::SM;
                    if widgets::button_mark(ui, p, ButtonKind::Primary, Mark::Folder, "打开文件…")
                        .clicked()
                    {
                        open_file = true;
                    }
                    if widgets::button_mark(ui, p, ButtonKind::Outlined, Mark::Inbox, "打开目录…")
                        .clicked()
                    {
                        open_dir = true;
                    }
                });
                ui.add_space(style::space::SM);
                ui.label(widgets::caption(p, "也可以把文件直接拖到窗口上。"));
                ui.add_space(style::space::XL);
            });
        });
        if open_file {
            self.open_and_decompile(PickTarget::DecompileFile);
        }
        if open_dir {
            self.open_and_decompile(PickTarget::DecompileDirectory);
        }
    }

    /// The running screen: the shell states only that the engine is working and
    /// echoes the last real progress notice — no fabricated percentage (§9.3).
    fn render_progress(&self, ui: &mut egui::Ui, p: &Palette) {
        let notice = self.notice.clone();
        widgets::card(ui, p, |ui| {
            ui.add_space(style::space::XL);
            ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                ui.spinner();
                ui.add_space(style::space::MD);
                ui.label(widgets::title(p, "正在反编译…"));
                ui.add_space(style::space::SM);
                ui.label(widgets::muted(
                    p,
                    notice.unwrap_or_else(|| "引擎正在处理输入，请稍候".to_owned()),
                ));
                ui.add_space(style::space::XL);
            });
        });
    }

    /// The loaded screen: a class list on the left, the selected class's source
    /// on the right, plus open-another and export-to-file actions.
    fn render_browser(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let ViewState::Ready(index) = self.artifact_index.clone() else {
            return;
        };
        let active = self.state.active_tab.clone();
        let export_dir = self.paths.export_dir.trim().to_string();

        // --- action row ---
        let mut open_file = false;
        let mut open_dir = false;
        let mut pick_export = false;
        let mut export = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = style::space::SM;
            if widgets::button_mark(ui, p, ButtonKind::Outlined, Mark::Folder, "打开文件…")
                .clicked()
            {
                open_file = true;
            }
            if widgets::button_mark(ui, p, ButtonKind::Outlined, Mark::Inbox, "打开目录…").clicked()
            {
                open_dir = true;
            }
            ui.separator();
            ui.label(widgets::caption(p, format!("{} 个类", index.len())));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::button_mark(
                    ui,
                    p,
                    ButtonKind::Primary,
                    Mark::Clipboard,
                    "导出当前 .java",
                )
                .clicked()
                {
                    export = true;
                }
                if widgets::button(ui, p, ButtonKind::Text(Tone::Primary), "选择导出目录…")
                    .clicked()
                {
                    pick_export = true;
                }
                let shown = if export_dir.is_empty() {
                    "导出目录：未设置".to_owned()
                } else {
                    format!("导出目录：{}", widgets::fit_text(&export_dir, 28))
                };
                ui.label(widgets::mono_muted(p, shown));
            });
        });
        ui.add_space(style::space::MD);
        if open_file {
            self.open_and_decompile(PickTarget::DecompileFile);
        }
        if open_dir {
            self.open_and_decompile(PickTarget::DecompileDirectory);
        }
        if pick_export {
            self.browse(PickTarget::ExportDirectory);
        }
        if export {
            self.export_active_source(&index, &export_dir);
        }

        // --- two panes: class list + source ---
        let gap = style::space::MD;
        let list_width = 264.0;
        let height = ui.available_height().max(ROW * 6.0);
        let mut selected: Option<(String, String)> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.allocate_ui_with_layout(
                egui::Vec2::new(list_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    widgets::card_padded(ui, p, style::space::SM, |ui| {
                        ui.label(widgets::title(p, "类 Classes"));
                        ui.add_space(style::space::XS);
                        egui::ScrollArea::vertical()
                            .id_salt("class-list")
                            .auto_shrink([false, false])
                            .max_height((height - 44.0).max(ROW * 4.0))
                            .show(ui, |ui| {
                                for (artifact, name) in &index {
                                    let id = artifact.to_string();
                                    let is_active = active.as_deref() == Some(id.as_str());
                                    if widgets::pill(ui, p, &widgets::fit_text(name, 30), is_active)
                                        .clicked()
                                        && !is_active
                                    {
                                        selected = Some((id, name.clone()));
                                    }
                                }
                            });
                    });
                },
            );
            let body_width = (ui.available_width() - gap).max(240.0);
            ui.allocate_ui_with_layout(
                egui::Vec2::new(body_width, height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    self.render_source_pane(ui, p, height);
                },
            );
        });
        if let Some((id, name)) = selected {
            self.open_source_tab(&id, &name);
        }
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
    fn render_source_pane(&mut self, ui: &mut egui::Ui, p: &Palette, height: f32) {
        let Some(id) = self.state.active_tab.clone() else {
            widgets::empty_state(
                ui,
                p,
                "未选择类",
                "从左侧列表选择一个类查看反编译源码。",
                None,
            );
            return;
        };
        let content = self
            .tab_content
            .get(&id)
            .cloned()
            .unwrap_or(ViewState::Idle);
        let Some(src) = content.data().cloned() else {
            if page_state(
                ui,
                p,
                &content,
                "源码通过 Artifact Service 读取，不在 UI 线程解码。",
                "重新加载",
            ) {
                self.ensure_tab_loaded(&id);
            }
            return;
        };

        // --- search row ---
        let mut jump: Option<usize> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = style::space::SM;
            ui.label(widgets::title(p, widgets::fit_text(&src.display_name, 40)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let next =
                    widgets::button(ui, p, ButtonKind::Text(Tone::Primary), "下一个").clicked();
                let prev =
                    widgets::button(ui, p, ButtonKind::Text(Tone::Primary), "上一个").clicked();
                let resp =
                    widgets::text_field(ui, p, "", &mut self.search, "查找 substring", 180.0, true);
                if self.focus_find {
                    resp.request_focus();
                    self.focus_find = false;
                }
                let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                if (resp.lost_focus() && enter) || next || prev {
                    jump = self.advance_search(&src.text, !prev).or(jump);
                }
                if !self.search_hits.is_empty() {
                    ui.label(widgets::caption(
                        p,
                        format!("{} / {} 命中", self.search_pos + 1, self.search_hits.len()),
                    ));
                } else if !self.search.is_empty() && self.search_applied == self.search {
                    ui.label(widgets::caption(p, "没有匹配"));
                }
            });
        });
        if let Some(line) = jump {
            self.first_row = line.saturating_sub(1 + SOURCE_PAGE_ROWS / 2);
        }
        ui.add_space(style::space::SM);

        // --- paging row ---
        let total = src.text.lines().count();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = style::space::SM;
            if widgets::button(ui, p, ButtonKind::Text(Tone::Primary), "上一页").clicked() {
                self.first_row = self.first_row.saturating_sub(SOURCE_PAGE_ROWS);
            }
            if widgets::button(ui, p, ButtonKind::Text(Tone::Primary), "下一页").clicked() {
                self.first_row = (self.first_row + SOURCE_PAGE_ROWS).min(total.saturating_sub(1));
            }
            if widgets::button(ui, p, ButtonKind::Text(Tone::Primary), "回到顶部").clicked() {
                self.first_row = 0;
            }
            let from = (self.first_row + 1).min(total);
            let to = (self.first_row + SOURCE_PAGE_ROWS).min(total);
            ui.label(widgets::mono_muted(p, format!("行 {from}–{to} / {total}")));
        });
        ui.add_space(style::space::SM);

        // --- the paged, coloured rows ---
        let hits = self.search_hits.clone();
        let markers = self.tab_markers.get(&id).cloned().unwrap_or_default();
        let window_start = self.first_row.min(total);
        let window_end = (window_start + SOURCE_PAGE_ROWS).min(total);
        let mut lexer = highlight::LineState::default();
        let mut rows: Vec<RenderedRow> = Vec::new();
        for (idx, line) in src.text.lines().enumerate() {
            if idx >= window_end {
                break;
            }
            let spans = highlight::highlight_line(line, &mut lexer);
            let number = idx + 1;
            if idx >= window_start {
                rows.push(RenderedRow {
                    number,
                    spans,
                    hit: hits.contains(&number),
                    marker: markers.iter().find(|marker| marker.line == number).cloned(),
                });
            }
        }
        widgets::card_padded(ui, p, style::space::MD, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("source-body")
                .auto_shrink([false, false])
                .max_height((height - 150.0).max(ROW * 4.0))
                .show(ui, |ui| {
                    for row in &rows {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = style::space::XS;
                            // A hit is marked before the number instead of under a
                            // band: the row stays readable in both palettes.
                            if row.hit {
                                widgets::mark(
                                    ui,
                                    Mark::Right,
                                    widgets::MARK_SM,
                                    style::color(p.primary),
                                );
                            } else {
                                ui.add_space(widgets::MARK_SM + style::space::XS);
                            }
                            let ink = if row.hit { p.primary } else { p.outline };
                            ui.label(widgets::ink(
                                ink,
                                style::text::MONO_MD,
                                format!("{:>4}", row.number),
                            ));
                            let mut job = egui::text::LayoutJob::default();
                            for span in &row.spans {
                                job.append(
                                    &span.text,
                                    0.0,
                                    egui::TextFormat {
                                        font_id: widgets::font_id(style::text::MONO_MD, true),
                                        color: span_color(span.kind, p),
                                        ..Default::default()
                                    },
                                );
                            }
                            ui.label(job);
                            if let Some(marker) = &row.marker {
                                let color = style::color(severity_ink(&marker.severity, p));
                                ui.label(
                                    egui::RichText::new(format!("[{}]", marker.code))
                                        .monospace()
                                        .size(style::text::MONO_SM)
                                        .color(color),
                                )
                                .on_hover_text(format!(
                                    "[{}] {} — {}",
                                    marker.severity, marker.code, marker.text
                                ));
                            }
                        });
                    }
                });
        });
    }
}

// The screen needs a display, but every decision it makes on the way to a widget
// is a free function, and those are what could silently start lying about the
// data (§9.3). Tested headless, like the rest of the crate (DT-027).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Theme;
    use crate::view::SourceView;
    use std::sync::Arc;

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
        assert_eq!(span_color(TokenKind::Normal, p), style::color(p.on_surface));
        assert_eq!(
            span_color(TokenKind::Keyword, p),
            style::color(p.syntax().keyword)
        );
    }

    /// The one screen paints in all three of its states, and a loaded source
    /// really reaches the frame (a fuller frame than the idle prompt).
    #[test]
    fn decompiler_paints_idle_running_and_loaded() {
        let tmp = tempfile::tempdir().expect("temp");
        let startup = crate::bootstrap::DesktopBootstrap::start_at(Some(tmp.path().to_path_buf()))
            .expect("bootstrap");
        let mut app = ClassveilApp::new(Arc::clone(&startup.context));
        let ctx = egui::Context::default();
        let paint = |app: &mut ClassveilApp| -> usize {
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.render_decompiler(ui));
            });
            out.shapes.len()
        };

        // 1. idle: the open prompt.
        let idle = paint(&mut app);
        assert!(idle > 8, "idle screen painted only {idle} shapes");

        // 2. running: the progress card, echoing the real notice only.
        app.state.busy = true;
        app.notice = Some("running · CFG · 3/9".into());
        let running = paint(&mut app);
        assert!(running > 2, "progress screen painted only {running} shapes");
        app.state.busy = false;
        app.notice = None;

        // 3. loaded: one class with real source text.
        let id = ArtifactId::from("ART-1");
        app.artifact_index = ViewState::Ready(vec![(id.clone(), "Foo.java".to_owned())]);
        app.state.active_tab = Some(id.to_string());
        app.tab_content.insert(
            id.to_string(),
            ViewState::Ready(SourceView {
                display_name: "Foo.java".to_owned(),
                text: "class Foo {\n    void bar() {}\n}\n".to_owned(),
                line_count: 3,
            }),
        );
        let loaded = paint(&mut app);
        assert!(
            loaded > idle,
            "source never reached the frame ({loaded} vs {idle})"
        );
    }
}
