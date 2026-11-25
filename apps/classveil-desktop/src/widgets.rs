//! Ivory Precision 组件原语 / component primitives (M6 desktop UI, prototype
//! `docs/stitch_ 2`).
//!
//! Every prototype component (`card-elevated`, `badge-numeric`, `button-primary`,
//! `table-standard`, `tabs-horizontal`, the navigation rows and the status-bar
//! chips) is implemented here once, strictly from [`crate::style`] tokens — no
//! literal colour is introduced in this module, so a theme switch re-skins the
//! whole workbench. The module is *stateless*: it reads the palette it is given,
//! paints inside the rectangle it was allocated and reports user intent back as
//! an ordinary [`egui::Response`] / [`bool`]. Decisions (which tone a status
//! takes, which row is selected, whether a count is real) stay in `style` and
//! `state`; this module only renders what it is handed.
//!
//! ## The paint order convention
//!
//! egui draws shapes in the order they are added, so a component must paint its
//! background *before* adding the widgets on top of it. Two strategies are used:
//! [`egui::Frame`] (which paints then shows) for containers, and
//! `allocate` → `paint` → `paint text` for the leaf controls, whose hover fill
//! depends on the response the allocation produces. Neither ever paints over a
//! child.
//!
//! This module belongs to the crate's registered egui render surface (see the
//! crate docs in `lib.rs`); the tested decision layers remain `style`, `state`,
//! `view`, `runtime`, `commands`, `fonts` and `filedialog`.

use egui::{
    Align, Align2, Color32, FontId, Frame, Id, InnerResponse, Layout, Margin, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, TextStyle, Ui, UiBuilder, Vec2,
};

use crate::style::{self, Palette, Rgb, Tone, color, hairline, radius, space, text};

// ---------------------------------------------------------------------------
// Type scale → RichText
// ---------------------------------------------------------------------------

/// Builds a `RichText` run at an exact prototype size and colour.
#[must_use]
pub fn ink(rgb: Rgb, size: f32, s: impl Into<String>) -> RichText {
    RichText::new(s).size(size).color(color(rgb))
}

/// `headline-lg` — the page title.
#[must_use]
pub fn heading(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::HEADLINE_LG, s)
}

/// `headline-md` — a grouped section title.
#[must_use]
pub fn subheading(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::HEADLINE_MD, s)
}

/// `title-md` bold — a card or panel title.
#[must_use]
pub fn title(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::TITLE_MD, s).strong()
}

/// `title-sm` bold — a row or tab heading.
#[must_use]
pub fn title_sm(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::TITLE_SM, s).strong()
}

/// `body-md` — default reading text.
#[must_use]
pub fn body_md(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::BODY_MD, s)
}

/// `body-sm` — list rows and card copy.
#[must_use]
pub fn body(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::BODY_SM, s)
}

/// `body-sm` in `outline` — secondary explanations.
#[must_use]
pub fn muted(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.outline, text::BODY_SM, s)
}

/// `label-md` in `on-surface-variant` — table headers, card eyebrows.
#[must_use]
pub fn faint(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface_variant, text::LABEL_MD, s)
}

/// `label-sm` in `outline` — metadata footers.
#[must_use]
pub fn caption(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.outline, text::LABEL_SM, s)
}

/// `label-lg` — a control or navigation label.
#[must_use]
pub fn label(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::LABEL_LG, s)
}

/// `headline-lg` numeral. Metrics stay tabular in the prototype; egui's bundled
/// mono family is used so digits do not jitter between frames.
#[must_use]
pub fn metric(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::HEADLINE_LG, s).monospace()
}

/// `mono-sm` — ids, hashes, offsets, `N / M` counts.
#[must_use]
pub fn mono(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::MONO_SM, s).monospace()
}

/// `mono-sm` in `outline` — secondary ids.
#[must_use]
pub fn mono_muted(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.outline, text::MONO_SM, s).monospace()
}

/// `mono-md` — source lines and inspector values.
#[must_use]
pub fn mono_body(p: &Palette, s: impl Into<String>) -> RichText {
    ink(p.on_surface, text::MONO_MD, s).monospace()
}

/// A run carrying a semantic role colour (never a container).
#[must_use]
pub fn accent(p: &Palette, tone: Tone, s: impl Into<String>) -> RichText {
    ink(p.accent(tone), text::BODY_SM, s)
}

/// The `FontId` for hand-painted text at a prototype size.
#[must_use]
pub fn font_id(size: f32, monospace: bool) -> FontId {
    if monospace {
        FontId::monospace(size)
    } else {
        FontId::proportional(size)
    }
}

// ---------------------------------------------------------------------------
// Marks — the icon vocabulary, drawn from primitives
// ---------------------------------------------------------------------------

/// The prototype's `Material Symbols` glyph set cannot be assumed present on a
/// user's machine (and `fonts.rs` only ever installs a *CJK* fallback it has
/// verified), so every icon is drawn from lines and filled primitives instead.
/// The shapes follow the same semantics as the source glyphs: `Sync` for a
/// running task, `Check` for a completed one, `Warning` for partial output,
/// `Error` for a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A filled dot — a neutral state or a live indicator.
    Dot,
    /// An open ring — `sync`, a task in flight.
    Ring,
    /// A tick — `check_circle` / `verified`.
    Check,
    /// An X — `error` / `close`.
    Cross,
    /// A plus — `add` / create.
    Plus,
    /// A stem over a dot — `warning`.
    Bang,
    /// A lowercase i in a ring — `info`.
    Info,
    /// A triangle — `play_arrow`.
    Play,
    /// A square — `stop` / `cancel`.
    Stop,
    /// A down chevron — a disclosure.
    Down,
    /// A right chevron — a collapsed disclosure or a link.
    Right,
    /// A magnifier — search.
    Search,
    /// A gear — settings.
    Gear,
    /// An outlined square — `dashboard` / a panel.
    Panel,
    /// Two stacked plates — `workspaces` / `layers`.
    Layers,
    /// A cube — `inventory_2` / an artifact.
    Cube,
    /// A bug — diagnostics.
    Bug,
    /// `< >` — `code`.
    Code,
    /// Three sliders — `tune` / configuration.
    Sliders,
    /// An inbox tray — `input`.
    Inbox,
    /// A clipboard — `checklist` / a manifest.
    Clipboard,
    /// A folder — import.
    Folder,
    /// A bar chart — overview metrics.
    Chart,
    /// No mark — a text-only control.
    None,
}

impl Mark {
    /// The glyph a lifecycle status deserves: an in-flight task shows a ring, a
    /// clean terminal state a tick, partial output a warning, a failure a cross.
    /// `Partial` is never drawn as a tick and unknown statuses stay a plain dot,
    /// so the mark never claims a state the DTO did not report (§9.3).
    #[must_use]
    pub fn for_status(status: &str) -> Self {
        match style::normalize_status(status).as_str() {
            "running" | "queued" | "dispatching" | "created" | "inspecting" | "scanning"
            | "ingesting" | "cancelling" | "validating" | "publishing" | "staging" => Mark::Ring,
            "complete" | "completed" | "valid" | "verified" | "available" | "published"
            | "ready" | "registered" | "resolved" | "connected" | "ok" => Mark::Check,
            "completedwithwarnings"
            | "completewithwarnings"
            | "readywithwarnings"
            | "warning"
            | "warnings"
            | "partial"
            | "pending"
            | "changed"
            | "suppressed"
            | "rolledback"
            | "deleting" => Mark::Bang,
            "failed" | "fatal" | "error" | "cancelled" | "broken" | "brokenreference"
            | "corrupted" | "interrupted" | "resourcelimited" | "rejected" | "invalid"
            | "unavailable" | "deleted" | "missing" | "sizemismatch" | "hashmismatch"
            | "formatmismatch" | "unreadable" => Mark::Cross,
            "unsupported" => Mark::Info,
            _ => Mark::Dot,
        }
    }

    /// The glyph a diagnostic severity deserves.
    #[must_use]
    pub fn for_severity(severity: &str) -> Self {
        match style::tone_for_severity(severity) {
            Tone::Error => Mark::Cross,
            Tone::Warning => Mark::Bang,
            Tone::Info => Mark::Info,
            Tone::Tertiary => Mark::Ring,
            _ => Mark::Dot,
        }
    }
}

/// Paints one mark inside `rect`, using `ink` for every stroke and fill.
pub fn draw_mark(ui: &Ui, rect: Rect, mark: Mark, ink: Color32) {
    if mark == Mark::None || rect.area() <= 0.0 {
        return;
    }
    let painter = ui.painter();
    let line = Stroke::new(1.2_f32, ink);
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    // A point at (fx, fy) of the mark's own unit box, (-1,-1) = top-left.
    let at = |fx: f32, fy: f32| Pos2::new(c.x + r * fx, c.y + r * fy);

    match mark {
        Mark::Dot => {
            painter.circle_filled(c, r * 0.55, ink);
        }
        Mark::Ring => {
            painter.circle_stroke(c, r * 0.75, line);
        }
        Mark::Check => {
            painter.line_segment([at(-0.7, 0.05), at(-0.15, 0.6)], line);
            painter.line_segment([at(-0.15, 0.6), at(0.75, -0.6)], line);
        }
        Mark::Cross => {
            painter.line_segment([at(-0.6, -0.6), at(0.6, 0.6)], line);
            painter.line_segment([at(0.6, -0.6), at(-0.6, 0.6)], line);
        }
        Mark::Plus => {
            painter.line_segment([at(0.0, -0.7), at(0.0, 0.7)], line);
            painter.line_segment([at(-0.7, 0.0), at(0.7, 0.0)], line);
        }
        Mark::Bang => {
            painter.line_segment([at(0.0, -0.75), at(0.0, 0.25)], line);
            painter.circle_filled(at(0.0, 0.65), r * 0.16, ink);
        }
        Mark::Info => {
            painter.circle_stroke(c, r * 0.8, line);
            painter.circle_filled(at(0.0, -0.4), r * 0.13, ink);
            painter.line_segment([at(0.0, -0.05), at(0.0, 0.5)], line);
        }
        Mark::Play => {
            painter.add(Shape::convex_polygon(
                vec![at(-0.55, -0.75), at(-0.55, 0.75), at(0.8, 0.0)],
                ink,
                Stroke::NONE,
            ));
        }
        Mark::Stop => {
            painter.rect_filled(
                Rect::from_center_size(c, Vec2::splat(r * 1.2)),
                1.0_f32,
                ink,
            );
        }
        Mark::Down => {
            painter.line_segment([at(-0.65, -0.25), at(0.0, 0.45)], line);
            painter.line_segment([at(0.0, 0.45), at(0.65, -0.25)], line);
        }
        Mark::Right => {
            painter.line_segment([at(-0.35, -0.6), at(0.35, 0.0)], line);
            painter.line_segment([at(0.35, 0.0), at(-0.35, 0.6)], line);
        }
        Mark::Search => {
            painter.circle_stroke(at(-0.15, -0.15), r * 0.55, line);
            painter.line_segment([at(0.25, 0.25), at(0.75, 0.75)], line);
        }
        Mark::Gear => {
            painter.circle_stroke(c, r * 0.45, line);
            painter.circle_stroke(c, r * 0.8, Stroke::new(1.0_f32, ink));
        }
        Mark::Panel => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(r * 1.4)),
                2.0_f32,
                line,
                egui::StrokeKind::Middle,
            );
        }
        Mark::Layers => {
            for (i, fy) in [-0.55_f32, 0.05].into_iter().enumerate() {
                let w = if i == 0 { 0.7 } else { 0.55 };
                painter.add(Shape::convex_polygon(
                    vec![
                        at(0.0, fy - 0.25),
                        at(w, fy),
                        at(0.0, fy + 0.25),
                        at(-w, fy),
                    ],
                    Color32::TRANSPARENT,
                    line,
                ));
            }
        }
        Mark::Cube => {
            painter.line(vec![at(-0.7, -0.35), at(0.0, -0.8), at(0.7, -0.35)], line);
            painter.line(vec![at(-0.7, -0.35), at(-0.7, 0.5), at(0.0, 0.85)], line);
            painter.line(vec![at(0.7, -0.35), at(0.7, 0.5), at(0.0, 0.85)], line);
            painter.line_segment([at(0.0, -0.05), at(0.0, 0.85)], line);
            painter.line(vec![at(-0.7, -0.35), at(0.0, -0.05), at(0.7, -0.35)], line);
        }
        Mark::Bug => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(r * 0.9, r * 1.3)),
                2.0_f32,
                line,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([at(-0.45, -0.2), at(-0.85, -0.5)], line);
            painter.line_segment([at(-0.45, 0.25), at(-0.85, 0.35)], line);
            painter.line_segment([at(0.45, -0.2), at(0.85, -0.5)], line);
            painter.line_segment([at(0.45, 0.25), at(0.85, 0.35)], line);
        }
        Mark::Code => {
            painter.line(vec![at(-0.2, -0.6), at(-0.75, 0.0), at(-0.2, 0.6)], line);
            painter.line(vec![at(0.2, -0.6), at(0.75, 0.0), at(0.2, 0.6)], line);
        }
        Mark::Sliders => {
            for (i, fy) in [-0.55_f32, 0.0, 0.55].into_iter().enumerate() {
                painter.line_segment([at(-0.8, fy), at(0.8, fy)], line);
                let fx = [-0.3_f32, 0.35, -0.1][i];
                painter.circle_filled(at(fx, fy), r * 0.18, ink);
            }
        }
        Mark::Inbox => {
            painter.line(vec![at(-0.8, -0.4), at(-0.8, 0.55), at(0.8, 0.55)], line);
            painter.line_segment([at(0.8, 0.55), at(0.8, -0.4)], line);
            painter.line_segment([at(-0.8, -0.4), at(-0.35, 0.05)], line);
            painter.line_segment([at(0.8, -0.4), at(0.35, 0.05)], line);
            painter.line_segment([at(-0.35, 0.05), at(0.35, 0.05)], line);
        }
        Mark::Clipboard => {
            painter.rect_stroke(
                Rect::from_min_max(at(-0.65, -0.55), at(0.65, 0.85)),
                2.0_f32,
                line,
                egui::StrokeKind::Middle,
            );
            painter.rect_filled(
                Rect::from_center_size(at(0.0, -0.6), Vec2::new(r * 0.7, r * 0.4)),
                1.0_f32,
                ink,
            );
        }
        Mark::Folder => {
            painter.line(vec![at(-0.8, 0.6), at(-0.8, -0.45), at(-0.2, -0.45)], line);
            painter.line(vec![at(-0.2, -0.45), at(0.05, -0.15), at(0.8, -0.15)], line);
            painter.line(vec![at(0.8, -0.15), at(0.8, 0.6), at(-0.8, 0.6)], line);
        }
        Mark::Chart => {
            for (i, fx) in [-0.5_f32, 0.05, 0.6].into_iter().enumerate() {
                let top = [-0.1_f32, -0.6, 0.15][i];
                painter.line_segment([at(fx, 0.7), at(fx, top)], Stroke::new(1.6_f32, ink));
            }
        }
        Mark::None => {}
    }
}

/// Reserves `side × side` and paints a mark in it. Allocation uses a hover
/// sense only, so a mark inside a clickable row never steals the row's click.
pub fn mark(ui: &mut Ui, mark: Mark, side: f32, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    draw_mark(ui, rect, mark, ink);
}

/// The mark sized for a badge or a label row (12px).
pub const MARK_SM: f32 = 12.0;
/// The mark sized for a card header or a navigation row (16px).
pub const MARK_MD: f32 = 16.0;
/// The mark sized for a page or metric header (20px).
pub const MARK_LG: f32 = 20.0;

// ---------------------------------------------------------------------------
// Badges & chips
// ---------------------------------------------------------------------------

/// A status badge: a tonal container, a 12px mark and the status text. The
/// design system requires colour *plus* explicit state text, so the label is
/// always rendered, never reduced to a colour (`badge-*` in the prototypes).
pub fn badge(ui: &mut Ui, p: &Palette, tone: Tone, label_text: &str) {
    badge_mark(ui, p, tone, Mark::for_status(label_text), label_text);
}

/// A badge with an explicitly chosen mark (severity, for instance).
pub fn badge_mark(ui: &mut Ui, p: &Palette, tone: Tone, mark: Mark, label_text: &str) {
    let fg = color(p.on_container(tone));
    Frame::new()
        .fill(color(p.container(tone)))
        .corner_radius(radius::SM)
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                if mark != Mark::None {
                    self::mark(ui, mark, MARK_SM, fg);
                }
                ui.label(ink(p.on_container(tone), text::LABEL_SM, label_text));
            });
        });
}

/// A numeric count pill (`badge-numeric`), used on navigation rows.
pub fn count_pill(ui: &mut Ui, p: &Palette, tone: Tone, count: u64) {
    Frame::new()
        .fill(color(p.container(tone)))
        .corner_radius(999.0_f32)
        .inner_margin(Margin::symmetric(5, 0))
        .show(ui, |ui| {
            ui.label(ink(p.on_container(tone), text::LABEL_SM, count.to_string()));
        });
}

/// An 8px status dot with a text state beside it (the status bar's `Ready`).
pub fn dot_status(ui: &mut Ui, p: &Palette, tone: Tone, state: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::XS;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 3.5, color(p.accent(tone)));
        ui.label(ink(p.on_surface, text::LABEL_SM, state));
    });
}

/// A text button inside a table row or card footer (`查看`, `取消`).
///
/// Returns `true` when pressed. `danger` renders in the error accent over the
/// error container on hover, exactly as the prototype's row action does.
pub fn link_button(ui: &mut Ui, p: &Palette, text_label: &str, tone: Tone) -> bool {
    let galleys = measure(ui, text_label, font_id(text::LABEL_SM, false));
    let size = Vec2::new(galleys.x + space::SM, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fg = color(p.accent(tone));
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius::SM, color(p.container(tone)));
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text_label,
        font_id(text::LABEL_SM, false),
        fg,
    );
    response.clicked()
}

/// A separator bar `|` in `outline-variant`, used by the status bar.
pub fn vsep(ui: &mut Ui, p: &Palette) {
    ui.label(ink(p.outline_variant, text::LABEL_SM, "|"));
}

/// A 1px horizontal hairline spanning the available width.
pub fn hrule(ui: &mut Ui, p: &Palette) {
    let stroke = hairline(p);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// The four prototype button variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// `button-primary` — filled `primary`, the page's one main action.
    Primary,
    /// `button-tonal` — filled `container-high` in the role's container colour.
    Tonal(Tone),
    /// An outlined neutral button (`bg-container-lowest border-outline-variant`).
    Outlined,
    /// `button-text` — no fill, role-coloured label.
    Text(Tone),
}

/// A prototype push button: 6px corners, 12×4 padding, `label-lg`, an optional
/// leading mark, and the hover fill the stylesheet specifies.
pub fn button(ui: &mut Ui, p: &Palette, kind: ButtonKind, label_text: &str) -> Response {
    button_mark(ui, p, kind, Mark::None, label_text)
}

/// A button with a leading mark (`button-with-icon`).
pub fn button_mark(
    ui: &mut Ui,
    p: &Palette,
    kind: ButtonKind,
    mark: Mark,
    label_text: &str,
) -> Response {
    let (base, hover, fg, stroke) = match kind {
        ButtonKind::Primary => (p.primary, p.primary_container, p.on_primary, None),
        ButtonKind::Tonal(tone) => (
            p.container(tone),
            p.container(tone),
            p.on_container(tone),
            Some(p.outline_variant),
        ),
        ButtonKind::Outlined => (
            p.container_lowest,
            p.container_low,
            p.on_surface,
            Some(p.outline_variant),
        ),
        ButtonKind::Text(tone) => (p.container_lowest, p.container(tone), p.accent(tone), None),
    };
    let text_size = measure(ui, label_text, font_id(text::LABEL_LG, false));
    let mark_space = if mark == Mark::None {
        0.0
    } else {
        MARK_MD + space::SM
    };
    let size = Vec2::new(
        text_size.x + space::MD * 2.0 + mark_space,
        text::LABEL_LG + space::SM * 2.0,
    );
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if !enabled {
        base
    } else if response.hovered() || response.has_focus() {
        hover
    } else {
        base
    };
    let label_font = font_id(text::LABEL_LG, false);
    ui.painter().rect_filled(rect, radius::DEFAULT, color(fill));
    if let Some(rgb) = stroke {
        ui.painter().rect_stroke(
            rect,
            radius::DEFAULT,
            Stroke::new(1.0_f32, color(rgb)),
            egui::StrokeKind::Inside,
        );
    }
    let mut cursor_x = rect.min.x + space::MD;
    if mark != Mark::None {
        let box_rect = Rect::from_min_size(
            Pos2::new(cursor_x, rect.center().y - MARK_MD * 0.5),
            Vec2::splat(MARK_MD),
        );
        draw_mark(
            ui,
            box_rect,
            mark,
            color(if enabled { fg } else { p.on_surface_variant }),
        );
        cursor_x += mark_space;
    }
    ui.painter().text(
        Pos2::new(cursor_x, rect.center().y),
        Align2::LEFT_CENTER,
        label_text,
        label_font,
        color(if enabled { fg } else { p.on_surface_variant }),
    );
    response
}

// ---------------------------------------------------------------------------
// Cards
// ---------------------------------------------------------------------------

/// `card-elevated` — a `container-lowest` surface with a hairline and 8px
/// corners: the base for every metric card, table wrapper and list panel.
pub fn card<R>(
    ui: &mut Ui,
    p: &Palette,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    Frame::new()
        .fill(color(p.container_lowest))
        .stroke(hairline(p))
        .corner_radius(radius::MD)
        .inner_margin(space::LG)
        .show(ui, add_contents)
}

/// A card with custom inner padding (dense lists use 12px).
pub fn card_padded<R>(
    ui: &mut Ui,
    p: &Palette,
    padding: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    Frame::new()
        .fill(color(p.container_lowest))
        .stroke(hairline(p))
        .corner_radius(radius::MD)
        .inner_margin(padding)
        .show(ui, add_contents)
}

/// A hairline box on the workbench canvas — the toolbar chips and the sidebar's
/// AppContext row.
pub fn chip<R>(
    ui: &mut Ui,
    p: &Palette,
    fill: Rgb,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    Frame::new()
        .fill(color(fill))
        .stroke(hairline(p))
        .corner_radius(radius::DEFAULT)
        .inner_margin(Margin::symmetric(space::SM as i8, space::XS as i8))
        .show(ui, add_contents)
}

/// A page header: the bilingual `headline-lg` title with a one-line
/// explanation on the left, the page's actions on the right (the prototype's
/// `flex items-center justify-between` row). The closure returns whatever the
/// caller needs — usually a `bool` per action.
pub fn page_header<R>(
    ui: &mut Ui,
    p: &Palette,
    title_text: &str,
    subtitle: &str,
    actions: impl FnOnce(&mut Ui) -> R,
) -> R {
    let title_height = if subtitle.is_empty() {
        text::HEADLINE_LG
    } else {
        text::HEADLINE_LG + text::BODY_SM + space::XS
    };
    let rect = Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(ui.available_width(), title_height),
    );
    let head = rect;
    ui.allocate_rect(rect, Sense::empty());
    ui.painter().text(
        Pos2::new(head.min.x, head.min.y + text::HEADLINE_LG * 0.5),
        Align2::LEFT_CENTER,
        title_text,
        font_id(text::HEADLINE_LG, false),
        color(p.on_surface),
    );
    if !subtitle.is_empty() {
        ui.painter().text(
            Pos2::new(
                head.min.x,
                head.min.y + text::HEADLINE_LG + space::XS + text::BODY_SM * 0.5,
            ),
            Align2::LEFT_CENTER,
            subtitle,
            font_id(text::BODY_SM, false),
            color(p.outline),
        );
    }
    // The action cluster hugs the right edge, laid out right-to-left so the
    // primary action sits outermost, exactly as the prototype markup does.
    let builder = UiBuilder::new()
        .id_salt(("page-actions", title_text))
        .max_rect(Rect::from_min_max(
            Pos2::new(head.max.x - head.width() * 0.5, head.min.y),
            head.max,
        ))
        .layout(Layout::right_to_left(Align::Center));
    ui.scope_builder(builder, actions).inner
}

/// A section header row: `title-md` on the left, an optional link on the right.
/// Returns `true` when the link was pressed.
pub fn section_header(ui: &mut Ui, p: &Palette, title_text: &str, link: Option<&str>) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        ui.label(title(p, title_text));
        if let Some(link_text) = link {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if link_button(ui, p, link_text, Tone::Primary) {
                    pressed = true;
                }
            });
        }
    });
    pressed
}

// ---------------------------------------------------------------------------
// Measurement
// ---------------------------------------------------------------------------

/// Measures a single-line run so a hand-painted control can size itself to its
/// label instead of guessing a width.
#[must_use]
pub fn measure(ui: &Ui, text_label: &str, font: FontId) -> Vec2 {
    let height = font.size;
    ui.fonts_mut(|fonts| {
        let galley = fonts.layout_no_wrap(text_label.to_owned(), font, Color32::WHITE);
        Vec2::new(galley.size().x, height)
    })
}

/// Composites `over` onto `under` at `alpha` in gamma space, which is what a
/// CSS `color/30` wash does in the prototype. Pure, so the selected-row tint is
/// unit-testable instead of eyeballed.
#[must_use]
pub fn blend(over: Rgb, under: Rgb, alpha: f32) -> Rgb {
    let a = alpha.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let top = ((over >> shift) & 0xFF) as f32;
        let bottom = ((under >> shift) & 0xFF) as f32;
        (top * a + bottom * (1.0 - a)).round() as Rgb
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// A 28×28 icon-only toolbar button (`button-icon`).
pub fn icon_button(ui: &mut Ui, p: &Palette, mark: Mark, tooltip: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    if response.hovered() && ui.is_enabled() {
        ui.painter()
            .rect_filled(rect, radius::DEFAULT, color(p.container));
    }
    draw_mark(ui, rect.shrink(6.0), mark, color(p.on_surface_variant));
    if tooltip.is_empty() {
        response
    } else {
        response.on_hover_text(tooltip)
    }
}

/// The toolbar logo tile: a 24px `primary` square carrying a mark.
pub fn logomark(ui: &mut Ui, p: &Palette, mark: Mark) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, radius::DEFAULT, color(p.primary));
    draw_mark(ui, rect.shrink(4.0), mark, color(p.on_primary));
}

// ---------------------------------------------------------------------------
// Ink roles & truncation
// ---------------------------------------------------------------------------

/// The text roles the prototypes use, resolved against the active palette at
/// paint time. Storing a role rather than a colour is what lets a cell be built
/// in one function and rendered under either theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// `on-surface` — the default.
    Surface,
    /// `outline` — timestamps, ids, explanations.
    Outline,
    /// `on-surface-variant` — headers and descriptions.
    Variant,
    /// `primary` — an actionable term.
    Primary,
    /// `secondary` — a source location.
    Secondary,
    /// A semantic role's accent colour.
    Accent(Tone),
    /// A semantic role's on-container colour.
    OnContainer(Tone),
}

impl Ink {
    /// The concrete colour for this palette.
    #[must_use]
    pub fn resolve(self, p: &Palette) -> Color32 {
        match self {
            Ink::Surface => color(p.on_surface),
            Ink::Outline => color(p.outline),
            Ink::Variant => color(p.on_surface_variant),
            Ink::Primary => color(p.primary),
            Ink::Secondary => color(p.secondary),
            Ink::Accent(tone) => color(p.accent(tone)),
            Ink::OnContainer(tone) => color(p.on_container(tone)),
        }
    }
}

/// The prototype truncates a long name with one ellipsis instead of wrapping the
/// row. Pure: `keep` counts *characters*, so the pixel budget stays with the
/// caller and the rule is unit-testable.
#[must_use]
pub fn fit_text(value: &str, keep: usize) -> String {
    if value.chars().count() <= keep {
        return value.to_owned();
    }
    let cut = keep.saturating_sub(1).max(1);
    let head: String = value.chars().take(cut).collect();
    if head.trim_end().is_empty() {
        "…".to_owned()
    } else {
        format!("{}…", head.trim_end())
    }
}

/// Paints one run no wider than `max_width`, ellipsising when it would overflow.
pub fn text_fitted(
    ui: &Ui,
    at: Pos2,
    anchor: Align2,
    value: &str,
    font: FontId,
    rgb: Color32,
    max_width: f32,
) {
    if value.is_empty() || max_width <= 4.0 {
        return;
    }
    if measure(ui, value, font.clone()).x <= max_width {
        ui.painter().text(at, anchor, value, font, rgb);
        return;
    }
    // Shrink the character budget, then let `fit_text` add the ellipsis. The
    // geometric step keeps this to a handful of cached galley layouts.
    let mut keep = value.chars().count();
    while keep > 1 && measure(ui, &fit_text(value, keep), font.clone()).x > max_width {
        let step = keep.div_ceil(8).max(1);
        keep = keep.saturating_sub(step);
    }
    ui.painter()
        .text(at, anchor, fit_text(value, keep), font, rgb);
}

// ---------------------------------------------------------------------------
// Tables (`table-standard` / `table-selectable`)
// ---------------------------------------------------------------------------

/// What a table cell holds. Everything here is data the caller already resolved:
/// the grid never queries a service, never estimates and never renders a
/// placeholder for a value that does not exist ([`Content::Blank`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// No value is known — the cell stays empty.
    Blank,
    /// A single run of text.
    Text {
        /// The text.
        value: String,
        /// The prototype type size.
        font_size: f32,
        /// Whether to use the monospace family.
        monospace: bool,
        /// The ink role.
        ink: Ink,
    },
    /// A status badge: colour *and* explicit state text.
    Badge {
        /// The semantic role.
        tone: Tone,
        /// The state label.
        label: String,
    },
    /// A bare mark.
    Glyph {
        /// The semantic role.
        tone: Tone,
        /// The mark.
        mark: Mark,
    },
}

impl Content {
    /// `mono-sm` / `on-surface`: ids, hashes, `N / M` counts.
    #[must_use]
    pub fn id(value: impl Into<String>) -> Self {
        Self::run(value, text::MONO_SM, true, Ink::Surface)
    }

    /// `body-sm` / `on-surface`: names and titles.
    #[must_use]
    pub fn name(value: impl Into<String>) -> Self {
        Self::run(value, text::BODY_SM, false, Ink::Surface)
    }

    /// `mono-sm` / `outline`: timestamps, byte sizes, secondary ids.
    #[must_use]
    pub fn meta(value: impl Into<String>) -> Self {
        Self::run(value, text::MONO_SM, true, Ink::Outline)
    }

    /// `label-md` / `on-surface-variant`: descriptions.
    #[must_use]
    pub fn faint(value: impl Into<String>) -> Self {
        Self::run(value, text::LABEL_MD, false, Ink::Variant)
    }

    /// `mono-sm` in a role colour — a fidelity band, a source location.
    #[must_use]
    pub fn accent(value: impl Into<String>, ink: Ink) -> Self {
        Self::run(value, text::MONO_SM, true, ink)
    }

    #[must_use]
    fn run(value: impl Into<String>, font_size: f32, monospace: bool, ink: Ink) -> Self {
        Self::Text {
            value: value.into(),
            font_size,
            monospace,
            ink,
        }
    }

    /// A badge whose tone comes from a lifecycle status string.
    #[must_use]
    pub fn status(label: impl Into<String>) -> Self {
        let value = label.into();
        Self::Badge {
            tone: style::tone_for_status(&value),
            label: value,
        }
    }

    /// A badge whose tone comes from a diagnostic severity.
    #[must_use]
    pub fn severity(label: impl Into<String>) -> Self {
        let value = label.into();
        Self::Badge {
            tone: style::tone_for_severity(&value),
            label: value,
        }
    }
}

/// One column: a header label, a width share and an alignment.
#[derive(Debug, Clone, Copy)]
pub struct Column {
    /// The `label-md` header text.
    pub label: &'static str,
    /// Relative share of the grid width.
    pub weight: f32,
    /// Cell alignment.
    pub align: Align,
}

impl Column {
    /// A left-aligned column.
    #[must_use]
    pub const fn left(label: &'static str, weight: f32) -> Self {
        Self {
            label,
            weight,
            align: Align::Min,
        }
    }

    /// A right-aligned column: counts, sizes, actions.
    #[must_use]
    pub const fn right(label: &'static str, weight: f32) -> Self {
        Self {
            label,
            weight,
            align: Align::Max,
        }
    }
}

/// A row's paint state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    /// Ground colour only.
    Plain,
    /// The prototype's `aria-selected="true"` wash.
    Selected,
}

/// A fixed-column grid sized to one width. Rows are hairline-separated; hover
/// takes `container-low` and a selected row a 30 %-alpha `surface-variant`.
pub struct Table<'a> {
    columns: &'a [Column],
    widths: Vec<f32>,
    row_height: f32,
}

impl<'a> Table<'a> {
    /// Distributes `width` across `columns` by weight.
    #[must_use]
    pub fn new(width: f32, columns: &'a [Column]) -> Self {
        let total: f32 = columns.iter().map(|c| c.weight.max(0.1)).sum();
        let widths = columns
            .iter()
            .map(|c| width * c.weight.max(0.1) / total.max(f32::EPSILON))
            .collect();
        Self {
            columns,
            widths,
            row_height: text::BODY_MD + space::SM * 2.0,
        }
    }

    /// The grid width.
    #[must_use]
    pub fn width(&self) -> f32 {
        self.widths.iter().sum()
    }

    /// The row pitch, so a `ScrollArea` can be sized to whole rows.
    #[must_use]
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    /// The header strip: `container-low` ground, `label-md` in
    /// `on-surface-variant`, one hairline below.
    pub fn header(&self, ui: &mut Ui, p: &Palette) {
        let height = text::LABEL_MD + space::SM * 2.0;
        let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(self.width(), height));
        ui.allocate_rect(rect, Sense::hover());
        ui.painter()
            .rect_filled(rect, 0.0_f32, color(p.container_low));
        ui.painter()
            .hline(rect.x_range(), rect.max.y - 0.5, hairline(p));
        let mut x = rect.min.x;
        for (column, width) in self.columns.iter().zip(&self.widths) {
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(("head", column.label))
                    .max_rect(Rect::from_min_size(
                        Pos2::new(x + space::MD, rect.min.y),
                        Vec2::new(width - space::MD * 2.0, rect.height()),
                    ))
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.label(faint(p, column.label));
                },
            );
            x += width;
        }
    }

    /// Paints one static row and returns its rectangle for [`Table::cell_ui`].
    pub fn row(&self, ui: &mut Ui, p: &Palette, state: RowState, cells: &[Content]) -> Rect {
        let rect = self.ground(ui, p, state);
        self.paint_cells(ui, p, rect, cells);
        rect
    }

    /// A clickable row (`table-selectable`). Returns whether the row was
    /// pressed *and* its band, so a caller can place the row's action controls
    /// with [`Table::cell_ui`] instead of recomputing the geometry — the action
    /// cell and the row selection stay two separate interactions.
    pub fn row_selectable(
        &self,
        ui: &mut Ui,
        p: &Palette,
        row_id: Id,
        selected: bool,
        cells: &[Content],
    ) -> (bool, Rect) {
        let rect = self.ground(
            ui,
            p,
            if selected {
                RowState::Selected
            } else {
                RowState::Plain
            },
        );
        let response = ui.interact(rect, row_id, Sense::click());
        if response.hovered() && !selected {
            ui.painter()
                .rect_filled(rect, 0.0_f32, color(p.container_low));
        }
        self.paint_cells(ui, p, rect, cells);
        (response.clicked(), rect)
    }

    /// Reserves the row band and paints its ground.
    fn ground(&self, ui: &mut Ui, p: &Palette, state: RowState) -> Rect {
        let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(self.width(), self.row_height));
        ui.allocate_rect(rect, Sense::hover());
        if state == RowState::Selected {
            ui.painter().rect_filled(
                rect,
                0.0_f32,
                color(blend(p.surface_variant, p.container_lowest, 0.30)),
            );
        }
        ui.painter()
            .hline(rect.x_range(), rect.max.y - 0.5, hairline(p));
        rect
    }

    /// Lays `cells` out over an allocated row band.
    pub fn paint_cells(&self, ui: &mut Ui, p: &Palette, rect: Rect, cells: &[Content]) {
        let mut x = rect.min.x;
        for (index, (column, width)) in self.columns.iter().zip(&self.widths).enumerate() {
            let budget = (width - space::MD * 2.0).max(0.0);
            let cell_rect = Rect::from_min_size(
                Pos2::new(x + space::MD, rect.min.y),
                Vec2::new(budget, rect.height()),
            );
            match cells.get(index) {
                None | Some(Content::Blank) => {}
                Some(Content::Text {
                    value,
                    font_size,
                    monospace,
                    ink,
                }) => {
                    let anchor = match column.align {
                        Align::Min => (cell_rect.min.x, Align2::LEFT_CENTER),
                        Align::Center => (cell_rect.center().x, Align2::CENTER_CENTER),
                        Align::Max => (cell_rect.max.x, Align2::RIGHT_CENTER),
                    };
                    text_fitted(
                        ui,
                        Pos2::new(anchor.0, rect.center().y),
                        anchor.1,
                        value,
                        font_id(*font_size, *monospace),
                        ink.resolve(p),
                        budget,
                    );
                }
                Some(Content::Badge { tone, label }) => {
                    let badge_width =
                        measure(ui, label, font_id(text::LABEL_SM, false)).x + MARK_SM + 16.0;
                    let left = match column.align {
                        Align::Min => cell_rect.min.x,
                        Align::Center => cell_rect.center().x - badge_width * 0.5,
                        Align::Max => cell_rect.max.x - badge_width,
                    };
                    ui.scope_builder(
                        UiBuilder::new()
                            .id_salt(("badge", rect.min.y as i64, index))
                            .max_rect(Rect::from_min_size(
                                Pos2::new(left, rect.center().y - 9.0),
                                Vec2::new(badge_width, 18.0),
                            ))
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| badge(ui, p, *tone, label),
                    );
                }
                Some(Content::Glyph { tone, mark }) => {
                    draw_mark(
                        ui,
                        Rect::from_center_size(
                            Pos2::new(
                                if column.align == Align::Max {
                                    cell_rect.max.x - MARK_MD * 0.5
                                } else {
                                    cell_rect.min.x + MARK_MD * 0.5
                                },
                                rect.center().y,
                            ),
                            Vec2::splat(MARK_MD),
                        ),
                        *mark,
                        color(p.accent(*tone)),
                    );
                }
            }
            x += width;
        }
    }

    /// Hands the caller a `Ui` clipped to one cell, for row actions.
    pub fn cell_ui<R>(
        &self,
        ui: &mut Ui,
        row: Rect,
        column: usize,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> InnerResponse<R> {
        let (x, width) = self.cell_rect(column);
        ui.scope_builder(
            UiBuilder::new()
                .id_salt(("cell", row.min.y as i64, column))
                .max_rect(Rect::from_min_size(
                    Pos2::new(x, row.min.y),
                    Vec2::new(width, row.height()),
                ))
                .layout(Layout::left_to_right(Align::Center)),
            add_contents,
        )
    }

    /// The content x-offset and width of one column.
    #[must_use]
    pub fn cell_rect(&self, column: usize) -> (f32, f32) {
        let before: f32 = self.widths.iter().take(column).sum();
        let width = self
            .widths
            .get(column)
            .copied()
            .unwrap_or(self.widths.last().copied().unwrap_or(0.0));
        (before + space::MD, (width - space::MD * 2.0).max(0.0))
    }
}

// ---------------------------------------------------------------------------
// Tabs & rails
// ---------------------------------------------------------------------------

/// A filter pill (`tabs-horizontal`): `surface-variant` in `primary` when
/// active, a hairline `container-lowest` chip otherwise.
pub fn pill(ui: &mut Ui, p: &Palette, label_text: &str, active: bool) -> Response {
    let size = Vec2::new(
        measure(ui, label_text, font_id(text::LABEL_SM, false)).x + space::SM * 2.0,
        text::LABEL_SM + space::XS * 2.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let (fill, ink, stroke) = if active {
        (p.surface_variant, p.primary, None)
    } else {
        let fill = if response.hovered() {
            p.container_low
        } else {
            p.container_lowest
        };
        (fill, p.on_surface_variant, Some(p.outline_variant))
    };
    ui.painter().rect_filled(rect, radius::DEFAULT, color(fill));
    if let Some(rgb) = stroke {
        ui.painter().rect_stroke(
            rect,
            radius::DEFAULT,
            Stroke::new(1.0_f32, color(rgb)),
            egui::StrokeKind::Inside,
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label_text,
        font_id(text::LABEL_SM, false),
        color(ink),
    );
    response
}

/// A horizontal pill tab bar. Returns the tab the user pressed.
pub fn tab_bar<T: Copy + PartialEq>(
    ui: &mut Ui,
    p: &Palette,
    items: &[T],
    label: impl Fn(T) -> String,
    active: T,
) -> Option<T> {
    let mut pressed = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::SM;
        for item in items {
            let response = pill(ui, p, &label(*item), *item == active);
            if response.clicked() && *item != active {
                pressed = Some(*item);
            }
        }
    });
    pressed
}

// ---------------------------------------------------------------------------
// Navigation rows
// ---------------------------------------------------------------------------

/// One sidebar row: a 16px mark, the English domain term, an optional count pill.
/// The active row is `surface-variant` in `primary` and one size up, exactly as
/// the prototype's `aria-current="page"` row is. Returns `true` when pressed.
#[allow(clippy::too_many_arguments)] // flat component call: one argument per prototype slot
pub fn nav_row(
    ui: &mut Ui,
    p: &Palette,
    mark_of: Mark,
    label_text: &str,
    count: Option<u64>,
    count_tone: Tone,
    active: bool,
    width: f32,
) -> bool {
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(width, 30.0));
    let response = ui.allocate_rect(rect, Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, radius::DEFAULT, color(p.surface_variant));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, radius::DEFAULT, color(p.container));
    }
    let rgb = if active {
        p.primary
    } else {
        p.on_surface_variant
    };
    let pill_space = if count.is_some() { 26.0 } else { 0.0 };
    draw_mark(
        ui,
        Rect::from_center_size(
            Pos2::new(rect.min.x + space::SM + MARK_MD * 0.5, rect.center().y),
            Vec2::splat(MARK_MD),
        ),
        mark_of,
        color(rgb),
    );
    text_fitted(
        ui,
        Pos2::new(rect.min.x + space::SM * 2.0 + MARK_MD, rect.center().y),
        Align2::LEFT_CENTER,
        label_text,
        font_id(
            if active {
                text::LABEL_LG
            } else {
                text::LABEL_MD
            },
            false,
        ),
        color(rgb),
        (rect.max.x - pill_space - (rect.min.x + space::SM * 2.0 + MARK_MD)).max(0.0),
    );
    if let Some(count_value) = count {
        let box_rect = Rect::from_min_size(
            Pos2::new(rect.max.x - space::SM - 20.0, rect.center().y - 8.0),
            Vec2::new(20.0, 16.0),
        );
        ui.painter()
            .rect_filled(box_rect, 999.0_f32, color(p.container(count_tone)));
        ui.painter().text(
            box_rect.center(),
            Align2::CENTER_CENTER,
            count_value.to_string(),
            font_id(text::LABEL_SM, false),
            color(p.on_container(count_tone)),
        );
    }
    response.clicked()
}

// ---------------------------------------------------------------------------
// Page states (§9.3 — Empty, Error and Loading never collapse into each other)
// ---------------------------------------------------------------------------

/// `Idle`/`Empty`: a centred message, one hint and the action that would fill
/// the page. Returns `true` when the action was pressed.
pub fn empty_state(
    ui: &mut Ui,
    p: &Palette,
    message: &str,
    hint: &str,
    action: Option<&str>,
) -> bool {
    let mut pressed = false;
    ui.vertical_centered(|ui| {
        ui.add_space(space::XL);
        mark(ui, Mark::Inbox, MARK_LG, color(p.outline_variant));
        ui.add_space(space::SM);
        ui.label(ink(p.on_surface_variant, text::BODY_MD, message));
        if !hint.is_empty() {
            ui.label(caption(p, hint));
        }
        if let Some(label_text) = action {
            pressed = button(ui, p, ButtonKind::Outlined, label_text).clicked();
        }
        ui.add_space(space::XL);
    });
    pressed
}

/// `Error`: the stable code and message verbatim on an `error-container` card,
/// plus `重试` only when the shared error model says the failure is retryable.
pub fn error_state(ui: &mut Ui, p: &Palette, message: &str, retryable: bool) -> bool {
    let mut retry = false;
    let ink = p.on_error_container;
    card_padded(ui, p, space::MD, |ui| {
        ui.horizontal(|ui| {
            mark(ui, Mark::Cross, MARK_MD, color(p.error));
            ui.label(strong(ink, text::BODY_MD, message));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if retryable {
                    retry = button(ui, p, ButtonKind::Primary, "重试").clicked();
                }
            });
        });
    });
    retry
}

/// `Loading`: the state stated in words. A decorative spinner would claim
/// progress the Task Runtime has not reported, so none is drawn (§6.2).
pub fn loading_state(ui: &mut Ui, p: &Palette, message: &str) {
    ui.horizontal(|ui| {
        mark(ui, Mark::Ring, MARK_MD, color(p.info));
        ui.label(ink(p.on_surface_variant, text::BODY_MD, message));
    });
}

/// A strong `body-md` run in an explicit `Rgb` (the error card's message).
#[must_use]
pub fn strong(rgb: Rgb, size: f32, s: impl Into<String>) -> RichText {
    ink(rgb, size, s).strong()
}

// ---------------------------------------------------------------------------
// Inspector rows, fields, bars
// ---------------------------------------------------------------------------

/// A `label-md` key with its value on the same row (`属性检查器 Inspector`): the
/// value hugs the right edge so ids, hashes and byte counts stay scannable.
pub fn kv_row(ui: &mut Ui, p: &Palette, key: &str, value: &str, monospace: bool) {
    let width = ui.available_width();
    let rect = Rect::from_min_size(ui.cursor().min, Vec2::new(width, text::BODY_SM + space::XS));
    ui.allocate_rect(rect, Sense::hover());
    text_fitted(
        ui,
        Pos2::new(rect.min.x, rect.center().y),
        Align2::LEFT_CENTER,
        key,
        font_id(text::LABEL_MD, false),
        color(p.outline),
        (width * 0.4).max(0.0),
    );
    text_fitted(
        ui,
        Pos2::new(rect.max.x, rect.center().y),
        Align2::RIGHT_CENTER,
        value,
        font_id(
            if monospace {
                text::MONO_SM
            } else {
                text::BODY_SM
            },
            monospace,
        ),
        color(p.on_surface),
        (width * 0.55).max(0.0),
    );
}

/// A labelled text field on a hairline `container-lowest` surface.
pub fn text_field(
    ui: &mut Ui,
    p: &Palette,
    label_text: &str,
    value: &mut String,
    hint: &str,
    width: f32,
    monospace: bool,
) -> Response {
    if !label_text.is_empty() {
        ui.label(faint(p, label_text));
    }
    Frame::new()
        .fill(color(p.container_lowest))
        .stroke(hairline(p))
        .corner_radius(radius::DEFAULT)
        .inner_margin(Margin::symmetric(6, 3))
        .show(ui, |ui| {
            ui.add_sized(
                Vec2::new(width, text::BODY_MD),
                egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .desired_width((width - 12.0).max(0.0))
                    .font(if monospace {
                        TextStyle::Monospace
                    } else {
                        TextStyle::Body
                    }),
            )
        })
        .inner
}

/// A 32×18 pill switch. Returns the response; the caller checks `clicked()`.
pub fn toggle(ui: &mut Ui, p: &Palette, on: bool, label_text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(32.0, 18.0), Sense::click());
    ui.painter().rect_filled(
        rect.shrink(1.0),
        999.0_f32,
        color(if on { p.primary } else { p.container_highest }),
    );
    let knob_x = if on {
        rect.max.x - 9.0
    } else {
        rect.min.x + 9.0
    };
    ui.painter().circle_filled(
        Pos2::new(knob_x, rect.center().y),
        6.0,
        color(if on {
            p.on_primary
        } else {
            p.on_surface_variant
        }),
    );
    if !label_text.is_empty() {
        ui.label(body_md(p, label_text));
    }
    response
}

/// A progress bar fed only by real counts. A `None`/`0` total renders an empty
/// track — the bar is never used to imply an estimated percentage (§6.2).
pub fn real_bar(ui: &mut Ui, p: &Palette, completed: u64, total: Option<u64>) {
    let width = ui.available_width().min(180.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, 3.0_f32, color(p.container_highest));
    let fraction = match total {
        Some(total) if total > 0 => (completed.min(total) as f32 / total as f32).clamp(0.0, 1.0),
        _ => 0.0,
    };
    if fraction > 0.0 {
        let fill = Rect::from_min_max(
            rect.min,
            Pos2::new(rect.min.x + rect.width() * fraction, rect.max.y),
        );
        ui.painter().rect_filled(fill, 3.0_f32, color(p.primary));
    }
}

/// The `N / M` cell of a task row; an unknown total reads `N / —`, never `N / 0`.
#[must_use]
pub fn count_cell(completed: u64, total: Option<u64>) -> String {
    match total {
        Some(total) if total > 0 => format!("{completed} / {total}"),
        _ => format!("{completed} / —"),
    }
}

/// A metric card: an eyebrow label with a mark or a badge, a large numeral and
/// one qualifier. Every value is resolved by the caller from real DTO fields.
#[allow(clippy::too_many_arguments)] // flat component call: one argument per prototype slot
pub fn metric_card(
    ui: &mut Ui,
    p: &Palette,
    eyebrow: &str,
    mark: Mark,
    value: &str,
    qualifier: &str,
    tone: Option<(Tone, &str)>,
    width: f32,
) {
    let box_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(width, 96.0));
    ui.allocate_rect(box_rect, Sense::hover());
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(("metric-card", eyebrow))
            .max_rect(box_rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            card_padded(ui, p, space::LG, |ui| {
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(faint(p, eyebrow));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some((tone, state)) = tone {
                            badge(ui, p, tone, state);
                        } else {
                            self::mark(ui, mark, MARK_MD, color(p.primary));
                        }
                    });
                });
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(metric(p, value));
                        if !qualifier.is_empty() {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(caption(p, qualifier));
                            });
                        }
                    });
                });
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{DARK, LIGHT};

    /// Runs `add` inside a real egui pass on a headless context and returns the
    /// shapes it produced. egui needs no window for this, so the component layer
    /// is exercised in CI (DT-027) even though nothing is displayed.
    fn painted(add: impl Fn(&mut Ui)) -> usize {
        let ctx = egui::Context::default();
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| add(ui));
        });
        output.shapes.len()
    }

    #[test]
    fn truncation_keeps_one_ellipsis_and_never_grows() {
        assert_eq!(fit_text("AbstractBeanFactory", 25), "AbstractBeanFactory");
        assert_eq!(fit_text("AbstractBeanFactory", 8), "Abstrac…");
        // The budget can be smaller than the ellipsis itself; the run still
        // collapses instead of returning the whole name.
        assert_eq!(fit_text("AbstractBeanFactory", 1), "A…");
        assert_eq!(fit_text("  ", 1), "…");
        assert_eq!(fit_text("", 4), "");
    }

    #[test]
    fn an_unknown_total_is_a_dash_never_a_zero() {
        assert_eq!(count_cell(412, Some(640)), "412 / 640");
        assert_eq!(count_cell(84, None), "84 / —");
        // A zero total is as unknown as no total: `0 / 0` would read as a real
        // denominator the runtime never reported.
        assert_eq!(count_cell(0, Some(0)), "0 / —");
    }

    #[test]
    fn the_wash_is_the_css_alpha_it_replaces() {
        assert_eq!(blend(0xFF_00_00, 0x00_00_FF, 0.0), 0x00_00_FF);
        assert_eq!(blend(0xFF_00_00, 0x00_00_FF, 1.0), 0xFF_00_00);
        // 30 % of #FFDBD0 over #FFFFFF — the prototype's selected row. Each
        // channel is interpolated in gamma space, exactly as `bg-surface-variant/30`
        // composites in a browser: G = 219·0.3 + 255·0.7 = 244, B = 208·0.3 + 255·0.7 = 241.
        assert_eq!(
            blend(LIGHT.surface_variant, LIGHT.container_lowest, 0.30),
            0xFF_F4_F1
        );
        // Out-of-range alphas clamp instead of wrapping into a new colour.
        assert_eq!(blend(0xFF_00_00, 0x00_00_FF, 1.5), 0xFF_00_00);
    }

    #[test]
    fn marks_speak_the_status_language_of_the_badges() {
        assert_eq!(Mark::for_status("Running"), Mark::Ring);
        assert_eq!(Mark::for_status("Completed"), Mark::Check);
        assert_eq!(Mark::for_status("CompletedWithWarnings"), Mark::Bang);
        assert_eq!(Mark::for_status("Partial"), Mark::Bang);
        assert_eq!(Mark::for_status("Failed"), Mark::Cross);
        assert_eq!(Mark::for_status("Cancelled"), Mark::Cross);
        assert_eq!(Mark::for_status("Unsupported"), Mark::Info);
        // An unrecognised status gets a neutral dot, never a tick.
        assert_eq!(Mark::for_status("Quantum"), Mark::Dot);
        assert_eq!(
            Mark::for_status("partial"),
            Mark::Bang,
            "case is normalised"
        );
        assert_eq!(Mark::for_severity("fatal"), Mark::Cross);
        assert_eq!(Mark::for_severity("warning"), Mark::Bang);
        assert_eq!(Mark::for_severity("trace"), Mark::Dot);
    }

    #[test]
    fn content_derives_its_badge_role_from_the_status_alone() {
        let Content::Badge { tone, label } = Content::status("Partial") else {
            panic!("a status always becomes a badge");
        };
        assert_eq!(tone, Tone::Warning);
        assert_eq!(label, "Partial", "the text is carried, never dropped");
        assert_eq!(
            Content::severity("Error"),
            Content::Badge {
                tone: Tone::Error,
                label: "Error".to_owned()
            }
        );
    }

    #[test]
    fn the_grid_hands_every_column_its_share() {
        const COLUMNS: [Column; 4] = [
            Column::left("任务 ID", 1.0),
            Column::left("目标输入", 3.0),
            Column::right("单元", 1.0),
            Column::right("状态", 1.0),
        ];
        let table = Table::new(600.0, &COLUMNS);
        assert!((table.width() - 600.0).abs() < 0.01);
        assert_eq!(table.widths.len(), COLUMNS.len());
        assert!(
            table.widths[1] > table.widths[0] * 2.0,
            "the name column outweighs the id column"
        );
        // Cell offsets advance and stay inside the grid.
        let mut last = 0.0;
        for column in 0..COLUMNS.len() {
            let (x, width) = table.cell_rect(column);
            assert!(x >= last, "columns do not overlap");
            assert!(width > 0.0, "column {column} is not squeezed out");
            last = x + width;
        }
        assert!(last <= 600.0 + space::MD);
        // A zero weight still reserves a usable band.
        const ONE: [Column; 1] = [Column::left("x", 0.0)];
        let degenerate = Table::new(400.0, &ONE);
        assert!(degenerate.widths[0] > 0.0);
    }

    #[test]
    fn ink_roles_stay_distinct_in_both_themes() {
        for p in [&LIGHT, &DARK] {
            assert_ne!(Ink::Surface.resolve(p), Ink::Variant.resolve(p));
            assert_ne!(Ink::Surface.resolve(p), Ink::Outline.resolve(p));
            assert_ne!(
                Ink::Accent(Tone::Warning).resolve(p),
                Ink::OnContainer(Tone::Warning).resolve(p),
                "a badge needs its ink to differ from its ground"
            );
            assert_ne!(
                Ink::Accent(Tone::Error).resolve(p),
                Ink::Accent(Tone::Success).resolve(p)
            );
        }
        assert_ne!(Ink::Surface.resolve(&LIGHT), Ink::Surface.resolve(&DARK));
    }

    #[test]
    fn every_primitive_paints_headlessly() {
        let shapes = painted(|ui| {
            let p = &LIGHT;
            page_header(ui, p, "工作台概览 Dashboard", "实时查询", |ui| {
                button(ui, p, ButtonKind::Primary, "新建反编译任务").clicked()
                    || button_mark(
                        ui,
                        p,
                        ButtonKind::Outlined,
                        Mark::Folder,
                        "导入 JAR / Class",
                    )
                    .clicked()
            });
            card(ui, p, |ui| {
                ui.label(heading(p, "卡片"));
                badge(ui, p, Tone::Success, "Completed");
                badge_mark(ui, p, Tone::Info, Mark::Ring, "Running");
                count_pill(ui, p, Tone::Warning, 4);
                dot_status(ui, p, Tone::Success, "Connected");
                link_button(ui, p, "取消", Tone::Error);
                hrule(ui, p);
                icon_button(ui, p, Mark::Gear, "Settings");
                logomark(ui, p, Mark::Cube);
                toggle(ui, p, true, "Console");
                real_bar(ui, p, 412, Some(640));
                real_bar(ui, p, 84, None);
                kv_row(ui, p, "Content Hash", "sha256:1f2e", true);
                let mut buffer = String::new();
                text_field(ui, p, "Project", &mut buffer, "名称", 160.0, false);
                tab_bar(
                    ui,
                    p,
                    &["全部", "Running"],
                    |item| (*item).to_owned(),
                    "全部",
                );
                empty_state(ui, p, "尚无任务", "提交一次反编译", Some("新建反编译任务"));
                error_state(ui, p, "CV-APP-STO-001: 存储不可用", true);
                loading_state(ui, p, "Loading tasks");
                section_header(ui, p, "最近与运行中任务", Some("进入 Task Center"));
                chip(ui, p, p.container, |ui| {
                    ui.label(mono(p, "spring-core-6.1.4"));
                });
                nav_row(
                    ui,
                    p,
                    Mark::Panel,
                    "Dashboard",
                    None,
                    Tone::Info,
                    true,
                    200.0,
                );
                nav_row(
                    ui,
                    p,
                    Mark::Clipboard,
                    "Tasks",
                    Some(1),
                    Tone::Info,
                    false,
                    200.0,
                );
            });
            metric_card(
                ui,
                p,
                "当前运行任务",
                Mark::Ring,
                "412 / 640",
                "Semantic Recovery",
                None,
                220.0,
            );
            metric_card(
                ui,
                p,
                "Artifact 存储状态",
                Mark::Cube,
                "428.6 MB",
                "1,284 Artifacts",
                Some((Tone::Success, "Verified")),
                220.0,
            );
            text_fitted(
                ui,
                Pos2::ZERO,
                Align2::LEFT_TOP,
                "org.springframework.beans.factory.support.AbstractBeanFactory",
                font_id(text::BODY_SM, false),
                Color32::BLACK,
                120.0,
            );
        });
        assert!(shapes > 40, "the primitives painted {shapes} shapes");
    }

    #[test]
    fn a_table_paints_one_band_per_row() {
        const COLUMNS: [Column; 3] = [
            Column::left("任务 ID", 1.0),
            Column::left("单元", 1.0),
            Column::right("状态", 1.0),
        ];
        let cells = vec![
            Content::id("TSK-0419"),
            Content::id(count_cell(412, Some(640))),
            Content::status("Running"),
        ];
        let one = painted(|ui| {
            let table = Table::new(480.0, &COLUMNS);
            table.header(ui, &LIGHT);
            table.row(ui, &LIGHT, RowState::Plain, &cells);
        });
        let three = painted(|ui| {
            let table = Table::new(480.0, &COLUMNS);
            table.header(ui, &LIGHT);
            for index in 0..3usize {
                let selected = index == 1;
                let (pressed, row) =
                    table.row_selectable(ui, &LIGHT, Id::new(index), selected, &cells);
                assert!(!pressed, "a headless pass has no pointer to click");
                table.cell_ui(ui, row, 2, |ui| {
                    link_button(ui, &LIGHT, "查看", Tone::Primary);
                });
            }
        });
        assert!(one > 0 && three > one, "{one} then {three} shapes");
    }
}
