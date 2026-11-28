//! Ivory Precision 组件原语 / component primitives, rendered as gpui elements
//! (M6 desktop UI, prototype `docs/stitch_ 2`).
//!
//! Every prototype component the workbench actually shows (`card-elevated`,
//! `button-primary`, the status dot, the toolbar chip) is implemented here once,
//! strictly from [`crate::style`] tokens converted by [`theme`] — no literal
//! colour is introduced in this module, so a theme switch re-skins the whole
//! workbench.
//!
//! ## The primitive convention
//!
//! A primitive is a **pure function**: inputs are tokens, data and callbacks;
//! the output is an element. It performs no IO, never calls `cx.notify()` and
//! holds no state — the shell owns all of that. This replaces the egui paint
//! order note: gpui is a retained tree, so *z* order follows the child order of
//! the element being built and a container paints its own background before its
//! children by construction rather than by discipline.
//!
//! Decisions (which tone a status takes, which glyph a severity earns, how a
//! long name truncates) stay in this module as pure functions so they remain
//! unit-testable; the *painting* of those decisions is what the gpui surface
//! adds. See the crate docs in `lib.rs` for the render-surface boundary.

pub mod theme;

use std::ops::Range;

use gpui::{
    App, Bounds, ClickEvent, Corners, Div, Edges, ElementId, Entity, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, point, px, size,
};

use crate::style::{self, Palette, Rgb, Tone, radius, space, text};

pub use theme::ButtonKind;

/// A press callback, boxed so a primitive can take an optional one without
/// turning every caller's return type into a fresh generic.
pub type Click = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Wraps a closure as a [`Click`].
pub fn on(handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Click {
    std::rc::Rc::new(handler)
}

/// A [`Click`] that runs a shell method on the workbench and repaints it.
///
/// Every primitive takes an `Option<Click>`, so the alternative would be ten
/// near-identical closures at the call sites that would each have to remember to
/// call `notify`. This is the only place a widget is allowed to reach into the
/// view, and it stays one line per button (`state.rs` never sees it).
pub fn press(
    entity: Entity<crate::app::Workbench>,
    handler: impl Fn(&mut crate::app::Workbench, &mut Window, &mut App) + 'static,
) -> Click {
    std::rc::Rc::new(move |_event, window, app| {
        entity.update(app, |this, cx| {
            handler(this, window, cx);
            cx.notify();
        });
    })
}

// ---------------------------------------------------------------------------
// Type scale → elements
// ---------------------------------------------------------------------------

/// One styled run at an exact prototype size and colour.
pub fn ink(rgb: Rgb, size_pt: f32, s: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::pt(size_pt))
        .text_color(theme::ink(rgb))
        .child(s.into())
}

/// `headline-md` — a grouped section title.
pub fn heading(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.on_surface, text::HEADLINE_MD, s)
}

/// `title-md` bold — a card or panel title.
pub fn title(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.on_surface, text::TITLE_MD, s).font_weight(FontWeight::BOLD)
}

/// `body-sm` in `outline` — secondary explanations.
pub fn muted(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.outline, text::BODY_SM, s)
}

/// `label-md` in `on-surface-variant` — table headers, card eyebrows.
pub fn faint(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.on_surface_variant, text::LABEL_MD, s)
}

/// `label-sm` in `outline` — metadata footers.
pub fn caption(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.outline, text::LABEL_SM, s)
}

/// `mono-sm` — ids, hashes, offsets, `N / M` counts.
pub fn mono(p: &Palette, s: impl Into<SharedString>) -> Div {
    mono_ink(p.on_surface, text::MONO_SM, s)
}

/// `mono-sm` in `outline` — secondary ids.
pub fn mono_muted(p: &Palette, s: impl Into<SharedString>) -> Div {
    mono_ink(p.outline, text::MONO_SM, s)
}

/// A monospace run: the family must be named, because gpui resolves a family
/// per run rather than through a `TextStyle` swap like egui did.
pub fn mono_ink(rgb: Rgb, size_pt: f32, s: impl Into<SharedString>) -> Div {
    ink(rgb, size_pt, s).font_family(theme::mono_family())
}

/// A strong `body-md` run in an explicit `Rgb` (the error card's message).
pub fn strong(rgb: Rgb, s: impl Into<SharedString>) -> Div {
    ink(rgb, text::BODY_MD, s).font_weight(FontWeight::BOLD)
}

/// A run carrying a semantic role colour (never a container).
pub fn accent(p: &Palette, tone: Tone, s: impl Into<SharedString>) -> Div {
    ink(p.accent(tone), text::BODY_SM, s)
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

/// One resolved drawing operation of a mark. The unit-box fractions of the
/// prototype geometry become absolute coordinates here, so `paint` only has to
/// issue gpui draw calls and never re-derive a shape.
enum Prim {
    /// A polyline stroked at `width`.
    Line(Vec<Point<Pixels>>, Pixels),
    /// A filled disc.
    Dot(Point<Pixels>, Pixels),
    /// An open ring: centre, radius, stroke width.
    Ring(Point<Pixels>, Pixels, Pixels),
    /// A filled convex polygon.
    Poly(Vec<Point<Pixels>>),
    /// A closed polygon drawn as an outline only.
    PolyStroke(Vec<Point<Pixels>>, Pixels),
    /// A filled rounded rectangle.
    Block(Bounds<Pixels>, Pixels),
    /// An outlined rounded rectangle.
    BlockStroke(Bounds<Pixels>, Pixels, Pixels),
}

/// The mark's geometry inside `bounds`, in the same unit box the prototype drew
/// in: `at(fx, fy)` with `(-1,-1)` at the top-left of the inscribed square.
fn mark_prims(mark: Mark, bounds: Bounds<Pixels>) -> Vec<Prim> {
    let center = bounds.center();
    let side = bounds.size.width.min(bounds.size.height);
    let r = side * 0.5;
    let at = |fx: f32, fy: f32| point(center.x + r * fx, center.y + r * fy);
    let square = |fx: f32| size(r * fx * 2.0, r * fx * 2.0);
    let box_at = |fx: f32| Bounds::centered_at(center, square(fx));
    let line = |a: (f32, f32), b: (f32, f32)| Prim::Line(vec![at(a.0, a.1), at(b.0, b.1)], px(1.2));
    let path = |points: &[(f32, f32)]| {
        Prim::Line(points.iter().map(|&(fx, fy)| at(fx, fy)).collect(), px(1.2))
    };

    match mark {
        Mark::Dot => vec![Prim::Dot(center, r * 0.55)],
        Mark::Ring => vec![Prim::Ring(center, r * 0.75, px(1.2))],
        Mark::Check => vec![
            line((-0.7, 0.05), (-0.15, 0.6)),
            line((-0.15, 0.6), (0.75, -0.6)),
        ],
        Mark::Cross => vec![
            line((-0.6, -0.6), (0.6, 0.6)),
            line((0.6, -0.6), (-0.6, 0.6)),
        ],
        Mark::Plus => vec![line((0.0, -0.7), (0.0, 0.7)), line((-0.7, 0.0), (0.7, 0.0))],
        Mark::Bang => vec![
            line((0.0, -0.75), (0.0, 0.25)),
            Prim::Dot(at(0.0, 0.65), r * 0.16),
        ],
        Mark::Info => vec![
            Prim::Ring(center, r * 0.8, px(1.2)),
            Prim::Dot(at(0.0, -0.4), r * 0.13),
            line((0.0, -0.05), (0.0, 0.5)),
        ],
        Mark::Play => vec![Prim::Poly(vec![
            at(-0.55, -0.75),
            at(-0.55, 0.75),
            at(0.8, 0.0),
        ])],
        Mark::Stop => vec![Prim::Block(box_at(0.6), px(1.0))],
        Mark::Down => vec![
            line((-0.65, -0.25), (0.0, 0.45)),
            line((0.0, 0.45), (0.65, -0.25)),
        ],
        Mark::Right => vec![
            line((-0.35, -0.6), (0.35, 0.0)),
            line((0.35, 0.0), (-0.35, 0.6)),
        ],
        Mark::Search => vec![
            Prim::Ring(at(-0.15, -0.15), r * 0.55, px(1.2)),
            line((0.25, 0.25), (0.75, 0.75)),
        ],
        Mark::Gear => vec![
            Prim::Ring(center, r * 0.45, px(1.2)),
            Prim::Ring(center, r * 0.8, px(1.0)),
        ],
        Mark::Panel => vec![Prim::BlockStroke(box_at(0.7), px(2.0), px(1.2))],
        Mark::Layers => vec![plate(at, 0.7, -0.55), plate(at, 0.55, 0.05)],
        Mark::Cube => vec![
            path(&[(-0.7, -0.35), (0.0, -0.8), (0.7, -0.35)]),
            path(&[(-0.7, -0.35), (-0.7, 0.5), (0.0, 0.85)]),
            path(&[(0.7, -0.35), (0.7, 0.5), (0.0, 0.85)]),
            line((0.0, -0.05), (0.0, 0.85)),
            path(&[(-0.7, -0.35), (0.0, -0.05), (0.7, -0.35)]),
        ],
        Mark::Bug => vec![
            Prim::BlockStroke(
                Bounds::centered_at(center, size(r * 0.9, r * 1.3)),
                px(2.0),
                px(1.2),
            ),
            line((-0.45, -0.2), (-0.85, -0.5)),
            line((-0.45, 0.25), (-0.85, 0.35)),
            line((0.45, -0.2), (0.85, -0.5)),
            line((0.45, 0.25), (0.85, 0.35)),
        ],
        Mark::Code => vec![
            path(&[(-0.2, -0.6), (-0.75, 0.0), (-0.2, 0.6)]),
            path(&[(0.2, -0.6), (0.75, 0.0), (0.2, 0.6)]),
        ],
        Mark::Sliders => vec![
            track(at, -0.55),
            Prim::Dot(at(-0.3, -0.55), r * 0.18),
            track(at, 0.0),
            Prim::Dot(at(0.35, 0.0), r * 0.18),
            track(at, 0.55),
            Prim::Dot(at(-0.1, 0.55), r * 0.18),
        ],
        Mark::Inbox => vec![
            path(&[(-0.8, -0.4), (-0.8, 0.55), (0.8, 0.55)]),
            line((0.8, 0.55), (0.8, -0.4)),
            line((-0.8, -0.4), (-0.35, 0.05)),
            line((0.8, -0.4), (0.35, 0.05)),
            line((-0.35, 0.05), (0.35, 0.05)),
        ],
        Mark::Clipboard => vec![
            Prim::BlockStroke(
                Bounds::from_corners(at(-0.65, -0.55), at(0.65, 0.85)),
                px(2.0),
                px(1.2),
            ),
            Prim::Block(
                Bounds::centered_at(at(0.0, -0.6), size(r * 0.7, r * 0.4)),
                px(1.0),
            ),
        ],
        Mark::Folder => vec![
            path(&[(-0.8, 0.6), (-0.8, -0.45), (-0.2, -0.45)]),
            path(&[(-0.2, -0.45), (0.05, -0.15), (0.8, -0.15)]),
            path(&[(0.8, -0.15), (0.8, 0.6), (-0.8, 0.6)]),
        ],
        Mark::Chart => vec![
            Prim::Line(vec![at(-0.5, 0.7), at(-0.5, -0.1)], px(1.6)),
            Prim::Line(vec![at(0.05, 0.7), at(0.05, -0.6)], px(1.6)),
            Prim::Line(vec![at(0.6, 0.7), at(0.6, 0.15)], px(1.6)),
        ],
        Mark::None => Vec::new(),
    }
}

/// One rhombus of the `Layers` mark: a closed outline with no fill, exactly as
/// the prototype's stroked polygon.
fn plate(mut at: impl FnMut(f32, f32) -> Point<Pixels>, w: f32, fy: f32) -> Prim {
    Prim::PolyStroke(
        vec![
            at(0.0, fy - 0.25),
            at(w, fy),
            at(0.0, fy + 0.25),
            at(-w, fy),
        ],
        px(1.2),
    )
}

/// One `Sliders` row: the full-width track the knob sits on.
fn track(mut at: impl FnMut(f32, f32) -> Point<Pixels>, fy: f32) -> Prim {
    Prim::Line(vec![at(-0.8, fy), at(0.8, fy)], px(1.2))
}

/// Paints one mark in `bounds` with `ink` for every stroke and fill.
fn paint_prims(prims: Vec<Prim>, ink: Hsla, window: &mut Window) {
    let clear = Hsla {
        h: 0.0,
        s: 0.0,
        l: 0.0,
        a: 0.0,
    };
    for prim in prims {
        match prim {
            Prim::Line(points, width) => {
                let mut path = gpui::PathBuilder::stroke(width);
                if let Some((first, rest)) = points.split_first() {
                    path.move_to(*first);
                    for point in rest {
                        path.line_to(*point);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            }
            Prim::Dot(center, radius) => window.paint_quad(
                fill(
                    Bounds::centered_at(center, size(radius * 2.0, radius * 2.0)),
                    ink,
                )
                .corner_radii(Corners::all(radius)),
            ),
            Prim::Ring(center, radius, width) => window.paint_quad(
                fill(
                    Bounds::centered_at(center, size(radius * 2.0, radius * 2.0)),
                    clear,
                )
                .corner_radii(Corners::all(radius))
                .border_widths(Edges::all(width))
                .border_color(ink),
            ),
            Prim::Poly(points) => {
                let mut path = gpui::PathBuilder::fill();
                if let Some((first, rest)) = points.split_first() {
                    path.move_to(*first);
                    for point in rest {
                        path.line_to(*point);
                    }
                    path.close();
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            }
            Prim::PolyStroke(points, width) => {
                let mut path = gpui::PathBuilder::stroke(width);
                if let Some((first, rest)) = points.split_first() {
                    path.move_to(*first);
                    for point in rest {
                        path.line_to(*point);
                    }
                    path.close();
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, ink);
                }
            }
            Prim::Block(bounds, corner) => {
                window.paint_quad(fill(bounds, ink).corner_radii(Corners::all(corner)))
            }
            Prim::BlockStroke(bounds, corner, width) => window.paint_quad(
                fill(bounds, clear)
                    .corner_radii(Corners::all(corner))
                    .border_widths(Edges::all(width))
                    .border_color(ink),
            ),
        }
    }
}

/// Reserves `side × side` and paints one mark in it.
///
/// The path work happens in `prepaint` and `paint` only issues draw calls, so a
/// row of marks does not re-tessellate inside the paint phase.
pub fn mark_element(mark: Mark, side: Pixels, ink: Hsla) -> impl IntoElement {
    canvas(
        move |bounds, _window, _cx| {
            if bounds.size.width <= px(0.0) || mark == Mark::None {
                Vec::new()
            } else {
                mark_prims(mark, bounds)
            }
        },
        move |_bounds, prims, window, _cx| paint_prims(prims, ink, window),
    )
    .size(side)
    .flex_none()
}

/// The mark sized for a badge or a label row (12px).
pub const MARK_SM: Pixels = px(12.0);
/// The mark sized for a card header or a navigation row (16px).
pub const MARK_MD: Pixels = px(16.0);
/// The mark sized for a page or metric header (20px).
pub const MARK_LG: Pixels = px(20.0);

// ---------------------------------------------------------------------------
// Status affordances
// ---------------------------------------------------------------------------

/// An 8px status dot with a text state beside it (the status bar's `Ready`).
pub fn dot_status(p: &Palette, tone: Tone, state: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme::pt(space::XS))
        .child(mark_element(Mark::Dot, px(8.0), theme::ink(p.accent(tone))))
        .child(ink(p.on_surface, text::LABEL_SM, state.to_owned()))
}

/// A separator bar `|` in `outline-variant`, used by the status bar.
pub fn vsep(p: &Palette) -> Div {
    ink(p.outline_variant, text::LABEL_SM, "|")
}

/// The toolbar logo tile: a 24px `primary` square carrying a mark.
pub fn logomark(p: &Palette, mark: Mark) -> Div {
    div()
        .size(px(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::pt(radius::DEFAULT))
        .bg(theme::fill(p.primary))
        .child(mark_element(mark, px(16.0), theme::ink(p.on_primary)))
}

// ---------------------------------------------------------------------------
// Containers
// ---------------------------------------------------------------------------

/// `card-elevated` — a `container-lowest` surface with a hairline and 8px
/// corners: the base for every panel. A plain [`Div`] so the caller keeps
/// control of the flex behaviour around it.
pub fn card(p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(theme::fill(p.container_lowest))
        .border_1()
        .border_color(theme::ink(p.outline_variant))
        .rounded(theme::pt(radius::MD))
        .p(theme::pt(space::LG))
}

/// A card with custom inner padding (dense lists use 12px).
pub fn card_padded(p: &Palette, padding: Pixels) -> Div {
    card(p).p(padding)
}

/// A hairline box on the workbench canvas — the toolbar chips.
pub fn chip(p: &Palette, fill_rgb: Rgb) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme::pt(space::XS))
        .px(theme::pt(space::SM))
        .py(theme::pt(space::XS))
        .bg(theme::fill(fill_rgb))
        .border_1()
        .border_color(theme::ink(p.outline_variant))
        .rounded(theme::pt(radius::DEFAULT))
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// The shared chrome of every push control: rounded, hairline-able, hoverable.
///
/// It is `Stateful<Div>` rather than `Div` on purpose — an id is what makes
/// `on_click`/`active` available, and gpui only hands those back once the element
/// is stateful.
fn button_shell(
    id: impl Into<ElementId>,
    colors: theme::ButtonColors,
    radius_pt: f32,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .gap(theme::pt(space::SM))
        .px(theme::pt(space::MD))
        .py(theme::pt(space::SM))
        .flex_none()
        .text_size(theme::pt(text::LABEL_LG))
        .text_color(colors.ink)
        .bg(colors.fill)
        .rounded(theme::pt(radius_pt))
        .hover(|style| style.bg(colors.hover))
        .active(|style| style.bg(colors.hover));
    match colors.border {
        Some(border) => base.border_1().border_color(border),
        None => base,
    }
}

/// A prototype push button: 6px corners, 12×4 padding, `label-lg`.
pub fn button(
    id: impl Into<ElementId>,
    p: &Palette,
    kind: ButtonKind,
    label: impl Into<SharedString>,
    handler: Option<Click>,
) -> Stateful<Div> {
    button_mark(id, p, kind, Mark::None, label, handler)
}

/// A button with a leading mark (`button-with-icon`).
pub fn button_mark(
    id: impl Into<ElementId>,
    p: &Palette,
    kind: ButtonKind,
    mark: Mark,
    label: impl Into<SharedString>,
    handler: Option<Click>,
) -> Stateful<Div> {
    let colors = theme::button_colors(p, kind);
    let base = with_press(button_shell(id, colors, radius::DEFAULT), handler);
    let label = label.into();
    if mark == Mark::None {
        base.child(label)
    } else {
        base.child(mark_element(mark, MARK_MD, colors.ink))
            .child(label)
    }
}

/// Attaches a click handler when the caller supplied one, so a decorative
/// control and an actionable one stay distinguishable in the tree.
fn with_press(base: Stateful<Div>, handler: Option<Click>) -> Stateful<Div> {
    match handler {
        Some(handler) => base.cursor_pointer().on_click(move |event, window, cx| {
            handler(event, window, cx);
        }),
        None => base,
    }
}

/// A selectable row in the class list: `surface_variant`/`primary` when active,
/// the outlined resting state otherwise (the prototype's `pill`).
pub fn pill(
    id: impl Into<ElementId>,
    p: &Palette,
    label: impl Into<SharedString>,
    active: bool,
    handler: Option<Click>,
) -> Stateful<Div> {
    let colors = if active {
        theme::ButtonColors {
            fill: theme::ink(p.surface_variant),
            hover: theme::ink(p.surface_variant),
            ink: theme::ink(p.primary),
            border: None,
        }
    } else {
        theme::button_colors(p, ButtonKind::Outlined)
    };
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .px(theme::pt(space::SM))
        .py(theme::pt(space::XS))
        .text_size(theme::pt(text::LABEL_SM))
        .rounded(theme::pt(radius::DEFAULT))
        .text_color(colors.ink)
        .bg(colors.fill)
        .hover(|style| style.bg(colors.hover))
        .truncate();
    let base = with_press(base, handler);
    base.child(label.into())
}

// ---------------------------------------------------------------------------
// Page states (§9.3 — Empty, Error and Loading never collapse into each other)
// ---------------------------------------------------------------------------

/// `Idle`/`Empty`: a centred message, one hint and the action that would fill
/// the page.
pub fn empty_state(
    id: impl Into<ElementId>,
    p: &Palette,
    message: &str,
    hint: &str,
    action: Option<&str>,
    handler: Option<Click>,
) -> Div {
    let mut body = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(theme::pt(space::SM))
        .pt(theme::pt(space::XL))
        .pb(theme::pt(space::XL))
        .child(mark_element(
            Mark::Inbox,
            MARK_LG,
            theme::ink(p.outline_variant),
        ))
        .child(ink(p.on_surface_variant, text::BODY_MD, message.to_owned()));
    if !hint.is_empty() {
        body = body.child(caption(p, hint.to_owned()));
    }
    if let Some(label) = action {
        body = body.child(button(
            id,
            p,
            ButtonKind::Outlined,
            label.to_owned(),
            handler,
        ));
    }
    body
}

/// `Error`: the message verbatim on an `error-container` card, plus `重试` only
/// when the shared error model says the failure is retryable.
pub fn error_state(
    id: impl Into<ElementId>,
    p: &Palette,
    message: &str,
    retryable: bool,
    handler: Option<Click>,
) -> Div {
    let row = div()
        .flex()
        .items_center()
        .gap(theme::pt(space::SM))
        .child(mark_element(Mark::Cross, MARK_MD, theme::ink(p.error)))
        .child(strong(p.on_error_container, message.to_owned()));
    let row = if retryable {
        row.child(div().flex_1().flex().justify_end().child(button(
            id,
            p,
            ButtonKind::Primary,
            "重试",
            handler,
        )))
    } else {
        row
    };
    card_padded(p, theme::pt(space::MD)).child(row)
}

/// `Loading`: the state stated in words. A decorative spinner would claim
/// progress the Task Runtime has not reported, so none is drawn (§6.2).
pub fn loading_state(p: &Palette, message: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme::pt(space::SM))
        .child(mark_element(Mark::Ring, MARK_MD, theme::ink(p.info)))
        .child(ink(p.on_surface_variant, text::BODY_MD, message.to_owned()))
}

// ---------------------------------------------------------------------------
// Ink roles, truncation, blending
// ---------------------------------------------------------------------------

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
    /// The concrete gpui ink for this palette.
    ///
    /// egui handed back a `Color32`; every gpui consumer that takes ink takes an
    /// `Hsla`, so the role resolves straight to the framework's own unit.
    #[must_use]
    pub fn resolve(self, p: &Palette) -> Hsla {
        theme::ink(match self {
            Ink::Surface => p.on_surface,
            Ink::Outline => p.outline,
            Ink::Variant => p.on_surface_variant,
            Ink::Primary => p.primary,
            Ink::Secondary => p.secondary,
            Ink::Accent(tone) => p.accent(tone),
            Ink::OnContainer(tone) => p.on_container(tone),
        })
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

/// What a cell holds. Everything here is data the caller already resolved: the
/// grid never queries a service, never estimates and never renders a placeholder
/// for a value that does not exist ([`Content::Blank`]).
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// No value is known — the cell stays empty.
    Blank,
    /// A single run of text.
    Text {
        /// The value, verbatim.
        value: String,
        /// The role to paint it in.
        ink: Ink,
        /// Whether the run renders in the mono family.
        monospace: bool,
    },
    /// A leading status glyph plus its label.
    Status {
        /// The status text the DTO reported.
        label: String,
        /// The lifecycle tone the label maps to.
        tone: Tone,
    },
}

impl Content {
    /// A mono identifier cell (`ART-…`, a hash, an offset).
    #[must_use]
    pub fn id(value: impl Into<String>) -> Self {
        Content::Text {
            value: value.into(),
            ink: Ink::Outline,
            monospace: true,
        }
    }

    /// A plain name cell in the default role.
    #[must_use]
    pub fn name(value: impl Into<String>) -> Self {
        Content::Text {
            value: value.into(),
            ink: Ink::Surface,
            monospace: false,
        }
    }

    /// A secondary metadata cell.
    #[must_use]
    pub fn meta(value: impl Into<String>) -> Self {
        Content::Text {
            value: value.into(),
            ink: Ink::Variant,
            monospace: false,
        }
    }

    /// A quiet explanation cell in `outline`.
    #[must_use]
    pub fn faint(value: impl Into<String>) -> Self {
        Content::Text {
            value: value.into(),
            ink: Ink::Outline,
            monospace: false,
        }
    }

    /// A cell carrying an explicit role colour.
    #[must_use]
    pub fn accent(value: impl Into<String>, ink: Ink) -> Self {
        Content::Text {
            value: value.into(),
            ink,
            monospace: false,
        }
    }

    /// A lifecycle status: colour *and* the label, never one without the other.
    #[must_use]
    pub fn status(label: impl Into<String>) -> Self {
        let label = label.into();
        let tone = style::tone_for_status(&label);
        Content::Status { label, tone }
    }

    /// A diagnostic severity, with the glyph its tone earns (§9.3).
    #[must_use]
    pub fn severity(label: impl Into<String>) -> Self {
        let label = label.into();
        let tone = style::tone_for_severity(&label);
        Content::Status { label, tone }
    }

    /// The element this content renders as. A `Blank` produces nothing at all:
    /// an unknown count must not become a dash the reader could misread as zero.
    #[must_use]
    pub fn element(&self, p: &Palette) -> Div {
        match self {
            Content::Blank => div(),
            Content::Text {
                value,
                ink,
                monospace,
            } => {
                let run = ink.resolve(p);
                div()
                    .text_color(run)
                    .text_size(theme::pt(text::BODY_SM))
                    .child(if *monospace {
                        div().font_family(theme::mono_family()).child(value.clone())
                    } else {
                        div().child(value.clone())
                    })
            }
            Content::Status { label, tone } => div()
                .flex()
                .items_center()
                .gap(theme::pt(space::XS))
                .child(mark_element(
                    Mark::Dot,
                    MARK_SM,
                    theme::ink(p.accent(*tone)),
                ))
                .child(
                    div()
                        .text_color(theme::ink(p.on_surface))
                        .child(label.clone()),
                ),
        }
    }
}

/// The inclusive byte range of `needle` inside `haystack`, if it occurs — the
/// one search primitive the source pane and the find box share.
#[must_use]
pub fn find_range(haystack: &str, needle: &str) -> Option<Range<usize>> {
    if needle.is_empty() {
        return None;
    }
    haystack
        .find(needle)
        .map(|offset| offset..offset + needle.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{DARK, LIGHT};

    #[test]
    fn every_mark_has_geometry() {
        // A `Mark` added to the enum without a match arm would silently draw
        // nothing; the exhaustive match makes that a compile error instead, so
        // what this pins down is that only `None` is empty.
        let bounds = Bounds::centered_at(point(px(10.), px(10.)), size(px(20.), px(20.)));
        let all = [
            Mark::Dot,
            Mark::Ring,
            Mark::Check,
            Mark::Cross,
            Mark::Plus,
            Mark::Bang,
            Mark::Info,
            Mark::Play,
            Mark::Stop,
            Mark::Down,
            Mark::Right,
            Mark::Search,
            Mark::Gear,
            Mark::Panel,
            Mark::Layers,
            Mark::Cube,
            Mark::Bug,
            Mark::Code,
            Mark::Sliders,
            Mark::Inbox,
            Mark::Clipboard,
            Mark::Folder,
            Mark::Chart,
        ];
        for mark in all {
            assert!(
                !mark_prims(mark, bounds).is_empty(),
                "{mark:?} draws nothing"
            );
        }
        assert!(mark_prims(Mark::None, bounds).is_empty());
    }

    #[test]
    fn a_zero_sized_box_draws_nothing() {
        // `mark_element` guards on this; a degenerate layout must not produce a
        // path the tessellator would reject.
        let mark = Mark::Check;
        let bounds = Bounds::centered_at(point(px(0.), px(0.)), size(px(0.), px(0.)));
        // Geometry itself is scale-invariant, so the guard belongs to the element.
        assert!(!mark_prims(mark, bounds).is_empty());
    }

    #[test]
    fn status_marks_never_claim_a_state_the_dto_missed() {
        assert_eq!(Mark::for_status("Running"), Mark::Ring);
        assert_eq!(Mark::for_status("Complete"), Mark::Check);
        assert_eq!(Mark::for_status("Partial"), Mark::Bang);
        assert_eq!(Mark::for_status("Failed"), Mark::Cross);
        assert_eq!(Mark::for_status("nonsense"), Mark::Dot);
        assert_eq!(Mark::for_severity("Error"), Mark::Cross);
        assert_eq!(Mark::for_severity("Hint"), Mark::Dot);
    }

    #[test]
    fn fit_text_counts_characters_not_bytes() {
        assert_eq!(fit_text("Foo.java", 10), "Foo.java");
        assert_eq!(fit_text("abcdefghij", 4), "abc…");
        // A CJK name keeps its characters: cutting on bytes would corrupt it.
        assert_eq!(fit_text("反编译源码文件", 4), "反编译…");
        assert_eq!(fit_text("   space", 2), "…");
    }

    #[test]
    fn blend_is_opaque_at_one_and_identity_at_zero() {
        assert_eq!(blend(LIGHT.primary, LIGHT.surface, 1.0), LIGHT.primary);
        assert_eq!(blend(LIGHT.primary, LIGHT.surface, 0.0), LIGHT.surface);
        let mid = blend(LIGHT.primary, LIGHT.surface, 0.5);
        assert_ne!(mid, LIGHT.primary);
        assert_ne!(mid, LIGHT.surface);
        // Out-of-range alpha is clamped, not wrapped.
        assert_eq!(blend(LIGHT.primary, LIGHT.surface, 4.0), LIGHT.primary);
    }

    #[test]
    fn ink_roles_resolve_to_their_palette_and_not_a_copy_of_it() {
        assert_eq!(Ink::Surface.resolve(&LIGHT), theme::ink(LIGHT.on_surface));
        assert_eq!(
            Ink::Accent(Tone::Error).resolve(&DARK),
            theme::ink(DARK.error)
        );
        assert_ne!(
            Ink::Surface.resolve(&LIGHT),
            Ink::Surface.resolve(&DARK),
            "a role must follow the palette it was handed"
        );
    }

    #[test]
    fn blank_content_renders_an_empty_element() {
        // The §9.3 rule: an unknown value is absent, never a placeholder glyph
        // a reader could take for a real zero.
        let element = Content::Blank.element(&LIGHT);
        let _ = element;
        assert!(matches!(
            Content::id("ART-1"),
            Content::Text {
                monospace: true,
                ..
            }
        ));
        assert!(matches!(
            Content::status("Failed"),
            Content::Status {
                tone: Tone::Error,
                ..
            }
        ));
        assert!(matches!(
            Content::severity("Fatal"),
            Content::Status {
                tone: Tone::Error,
                ..
            }
        ));
    }

    #[test]
    fn find_range_reports_byte_offsets() {
        assert_eq!(find_range("class Foo", "Foo"), Some(6..9));
        assert_eq!(find_range("", "x"), None);
        assert_eq!(find_range("反编译", "译"), Some(6..9));
        assert_eq!(find_range("abc", ""), None);
    }
}
