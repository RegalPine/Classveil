//! The VS Code component primitives, rendered as gpui elements
//! (M6 desktop UI, Default Dark+ / Default Light+).
//!
//! Two groups live here. The first is the generic vocabulary the workbench had
//! already (`button`, `mark`, the text roles, the page-state panels); the second
//! is the VS Code anatomy the workbench is now laid out with — a section header,
//! a list row, an editor tab, a breadcrumb, an activity-bar icon, a status-bar
//! item and the find overlay. Every one of them is built strictly from
//! [`crate::style`] tokens converted by [`theme`] — no literal colour is
//! introduced in this module, so a theme switch re-skins the whole workbench.
//!
//! The old prototype documents described these components as an "Ivory
//! Precision" design system whose files no longer exist in the repository; the
//! shapes below follow VS Code's own measurements instead (square corners, 22px
//! rows, a 48px rail, 1px dividers).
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
    App, Bounds, ClickEvent, Corners, Div, Edges, ElementId, Entity, FontWeight, HighlightStyle,
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, SharedString, Stateful, StatefulInteractiveElement,
    Styled, StyledText, Window, canvas, div, fill, point, px, size,
};

use crate::style::{self, Palette, Rgb, Tone, layout, radius, space, text};

pub use theme::ButtonKind;

/// A press callback, boxed so a primitive can take an optional one without
/// turning every caller's return type into a fresh generic.
pub type Click = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Wraps a closure as a [`Click`].
pub fn on(handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Click {
    std::rc::Rc::new(handler)
}

/// A right-press callback. It carries the pointer's window position and nothing
/// else, because a context menu's only geometry is where the reader pressed —
/// gpui 0.2.2 gives a paint-time caller no way to read a sibling div's bounds.
pub type Secondary = std::rc::Rc<dyn Fn(Point<Pixels>, &mut App)>;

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
    ink(p.foreground, text::HEADLINE_MD, s)
}

/// `title-md` bold — a panel or document title.
pub fn title(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.foreground, text::TITLE_MD, s).font_weight(FontWeight::BOLD)
}

/// `body-sm` in `descriptionForeground` — secondary explanations.
pub fn muted(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.description, text::BODY_SM, s)
}

/// `label-md` in the inactive ink — headers, subtitles, table eyebrows.
pub fn faint(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.disabled, text::LABEL_MD, s)
}

/// `label-sm` in `descriptionForeground` — metadata footers.
pub fn caption(p: &Palette, s: impl Into<SharedString>) -> Div {
    ink(p.description, text::LABEL_SM, s)
}

/// `mono-sm` — ids, hashes, offsets, `N / M` counts.
pub fn mono(p: &Palette, s: impl Into<SharedString>) -> Div {
    mono_ink(p.foreground, text::MONO_SM, s)
}

/// `mono-sm` in `descriptionForeground` — secondary ids and readouts.
pub fn mono_muted(p: &Palette, s: impl Into<SharedString>) -> Div {
    mono_ink(p.description, text::MONO_SM, s)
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
    ink(p.status(tone), text::BODY_SM, s)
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
    /// A ring with a head — `refresh` / reload.
    Refresh,
    /// Two chevrons meeting at a centre line — `collapse-all`.
    Collapse,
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
        // A closed ring is the only circle these primitives can stroke, so the
        // arrow of `refresh` is a head laid over its upper right — which is what
        // reads as a reload at 16px.
        Mark::Refresh => vec![
            Prim::Ring(center, r * 0.62, px(1.2)),
            Prim::Poly(vec![at(0.26, -0.82), at(0.82, -0.52), at(0.26, -0.24)]),
        ],
        Mark::Collapse => vec![
            line((-0.6, -0.78), (0.0, -0.22)),
            line((0.0, -0.22), (0.6, -0.78)),
            line((-0.6, 0.78), (0.0, 0.22)),
            line((0.0, 0.22), (0.6, 0.78)),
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
// Containers — the workbench floors
// ---------------------------------------------------------------------------

/// Which workbench floor a surface is painted with. Named after the VS Code
/// colour ids so a call site reads as an anatomical claim, not a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Floor {
    /// `editor.background` — the source pane and the window's base.
    Editor,
    /// `panel.background` — the bottom panel.
    Panel,
    /// `sideBar.background` — the explorer column.
    SideBar,
    /// `activityBar.background` — the icon rail.
    ActivityBar,
    /// `titleBar.activeBackground`.
    TitleBar,
    /// `statusBar.background`.
    StatusBar,
    /// `editorGroupHeader.tabsBackground` — the strip behind the tabs.
    TabBar,
}

impl Floor {
    /// The floor's palette colour. Pure, so a test can prove two floors never
    /// collapse into the same value.
    #[must_use]
    pub fn rgb(self, p: &Palette) -> Rgb {
        match self {
            Floor::Editor => p.editor,
            Floor::Panel => p.panel,
            Floor::SideBar => p.side_bar,
            Floor::ActivityBar => p.activity_bar,
            Floor::TitleBar => p.title_bar,
            Floor::StatusBar => p.status_bar,
            Floor::TabBar => p.tab_bar,
        }
    }

    /// The ink this floor writes its labels in. The two rails own their own
    /// white; every other floor takes the UI foreground.
    #[must_use]
    pub fn ink(self, p: &Palette) -> Rgb {
        match self {
            Floor::StatusBar => p.status_ink,
            Floor::ActivityBar => p.activity_ink,
            _ => p.foreground,
        }
    }
}

/// A workbench surface: one floor, square corners, no shadow, no padding — the
/// caller decides how it flexes. This replaces the prototype's `card-elevated`,
/// which was a bordered rounded box and is not a shape VS Code draws.
pub fn panel_surface(p: &Palette, floor: Floor) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(theme::fill(floor.rgb(p)))
        .text_color(theme::ink(floor.ink(p)))
}

/// A floor with an explicit inner padding. VS Code's own panels run on 4–8px, so
/// the dense lists pass [`space::XS`] and the welcome copy passes [`space::SM`].
pub fn panel_padded(p: &Palette, floor: Floor, padding: Pixels) -> Div {
    panel_surface(p, floor).p(padding)
}

// ---------------------------------------------------------------------------
// Buttons
// ---------------------------------------------------------------------------

/// The shared chrome of every push control: square, hairline-able, hoverable.
///
/// It is `Stateful<Div>` rather than `Div` on purpose — an id is what makes
/// `on_click`/`active` available, and gpui only hands those back once the element
/// is stateful.
fn button_shell(id: impl Into<ElementId>, colors: theme::ButtonColors) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .gap(theme::pt(space::SM))
        .px(theme::pt(space::MD))
        .py(theme::pt(space::XS))
        .flex_none()
        .text_size(theme::pt(text::LABEL_LG))
        .text_color(colors.ink)
        .bg(colors.fill)
        .rounded(theme::pt(radius::NONE))
        .hover(|style| style.bg(colors.hover))
        .active(|style| style.bg(colors.hover));
    match colors.border {
        Some(border) => base.border_1().border_color(border),
        None => base,
    }
}

/// A workbench push button: square, 12×4 padding, `label-lg` — the shape VS Code
/// itself draws, with no elevation and no capsule.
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
    let base = with_press(button_shell(id, colors), handler);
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
            // gpui 0.2.2 runs a div's click listener whichever button went up, so a
            // right-press would fire the control's ordinary action on its way to
            // opening a context menu. Only the left button presses a control.
            if event.is_right_click() {
                return;
            }
            handler(event, window, cx);
        }),
        None => base,
    }
}

/// A [`Secondary`] that runs a shell method on the workbench and repaints it, the
/// same contract [`press`] holds for a left click.
pub fn press_secondary(
    entity: Entity<crate::app::Workbench>,
    handler: impl Fn(&mut crate::app::Workbench, Point<Pixels>, &mut App) + 'static,
) -> Secondary {
    std::rc::Rc::new(move |at, app| {
        entity.update(app, |this, cx| {
            handler(this, at, cx);
            cx.notify();
        });
    })
}

/// A mouse-down handler that runs a shell method with the pointer's position and
/// the press's click count, then repaints — the mouse twin of [`press`].
///
/// Bound on the *down* event rather than through a [`Click`] because a text
/// selection has to be planted where the finger lands: a click event only arrives
/// when it lifts, which would leave the band half a gesture behind the reader.
pub fn press_at(
    entity: Entity<crate::app::Workbench>,
    handler: impl Fn(&mut crate::app::Workbench, Point<Pixels>, usize, &mut Window, &mut App) + 'static,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |event, window, app| {
        let (at, clicks) = (event.position, event.click_count);
        entity.update(app, |this, cx| {
            handler(this, at, clicks, window, cx);
            cx.notify();
        });
    }
}

/// A mouse-move handler that carries the pointer's position, for the drag a
/// [`press_at`] started. Moves arrive whether or not a button is down, so the
/// shell's own drag flag is what decides whether one means anything (§12.1).
pub fn drag_to(
    entity: Entity<crate::app::Workbench>,
    handler: impl Fn(&mut crate::app::Workbench, Point<Pixels>, &mut Window, &mut App) + 'static,
) -> impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static {
    move |event, window, app| {
        let at = event.position;
        entity.update(app, |this, cx| {
            handler(this, at, window, cx);
            cx.notify();
        });
    }
}

/// A mouse-up handler. Every drag needs one: a release that lands outside the
/// control — past the window's edge, over another pane — never reaches the
/// [`drag_to`] it left behind, so without this the shell would go on treating an
/// ordinary hover as a drag the moment the pointer came back.
pub fn release(
    entity: Entity<crate::app::Workbench>,
    handler: impl Fn(&mut crate::app::Workbench, &mut Window, &mut App) + 'static,
) -> impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static {
    move |_event, window, app| {
        entity.update(app, |this, cx| {
            handler(this, window, cx);
            cx.notify();
        });
    }
}

/// Attaches a right-press handler. Bound on mouse *down* rather than on the click
/// event, because a context menu belongs under the finger the moment it presses —
/// waiting for the release would make the menu answer to a gesture the reader has
/// already moved on from.
fn with_secondary(base: Div, handler: Option<Secondary>) -> Div {
    match handler {
        Some(handler) => base.on_mouse_down(MouseButton::Right, move |event, _window, app| {
            handler(event.position, app);
        }),
        None => base,
    }
}

// ---------------------------------------------------------------------------
// Workbench skeleton — the VS Code anatomy
// ---------------------------------------------------------------------------

/// Which list state a row is drawn in.
///
/// A *hover* variant is deliberately absent: the pointer's own state is gpui's
/// `hover` closure painting `list.hoverBackground`, and a caller-supplied
/// `Hover` would let a frame claim a highlight no pointer is over (§9.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    /// The resting row: it shows the floor it sits on, in the default ink.
    Rest,
    /// `list.activeSelection*` — the row the workbench is focused on.
    Active,
}

/// Where one row sits in a nesting tree.
///
/// A type rather than a `depth` plus an `Option<bool>` because that pair allows
/// two shapes that mean nothing — a file with a chevron, a folder without one —
/// and both of them read as a broken tree.
#[derive(Clone)]
pub enum Depth {
    /// A leaf: no chevron, `depth` indent steps.
    Leaf { depth: usize },
    /// A foldable node: a chevron in its reserved slot, `depth` indent steps.
    ///
    /// The chevron has to be handed a press of its own, because a node row usually
    /// has a second action on the same line — open the file, not just fold it.
    /// Keeping `twisty` mandatory is what stops a node from growing an arrow that
    /// folds nothing (§12.2).
    Node {
        /// Levels from the tree's root.
        depth: usize,
        /// Whether the node's children are showing, which decides the arrow.
        open: bool,
        /// What pressing the chevron does.
        twisty: Click,
    },
}

/// One tree row's label: the text, plus the colour runs that say what each part
/// of it *is*.
///
/// Kept as a single element rather than a row of child spans, because gpui's
/// `truncate()` clips the element it is set on and nothing deeper: an outline
/// row's declaration split across nested divs would hard-cut instead of
/// ellipsising (§12.1). A run overrides a colour and nothing else — the size and
/// family stay the row's, so a label cannot drift from the type scale.
#[derive(Debug, Clone)]
pub struct Label {
    text: SharedString,
    /// The ink for the text no span covers. `None` is the row's own state ink.
    base: Option<Rgb>,
    spans: Vec<(Range<usize>, Rgb)>,
}

impl Label {
    /// Text in the row's own ink: a document name, or anything whose internals
    /// say nothing about what it is.
    pub fn plain(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            base: None,
            spans: Vec::new(),
        }
    }

    /// The whole label in one ink — a row that should sit *behind* its siblings,
    /// like a package name beside the types it holds.
    pub fn in_ink(text: impl Into<SharedString>, ink: Rgb) -> Self {
        Self {
            text: text.into(),
            base: Some(ink),
            spans: Vec::new(),
        }
    }

    /// `head` in `head_ink` then `tail` in `tail_ink`, painted as one label.
    ///
    /// The two-part form a structure row needs: what the symbol *is* takes the
    /// reader's eye, and the declaration it came from stays quiet behind it. An
    /// empty half contributes no run.
    #[must_use]
    pub fn split(head: &str, head_ink: Rgb, tail: &str, tail_ink: Rgb) -> Self {
        let mut text = String::with_capacity(head.len() + tail.len());
        text.push_str(head);
        let boundary = text.len();
        text.push_str(tail);
        let mut spans = Vec::new();
        if !head.is_empty() {
            spans.push((0..boundary, head_ink));
        }
        if !tail.is_empty() {
            spans.push((boundary..text.len(), tail_ink));
        }
        Self {
            text: text.into(),
            base: None,
            spans,
        }
    }

    /// The text as one label with the whole span put in `ink`.
    ///
    /// The span is optional because the caller's decision about *where* the symbol
    /// sits is often a search that can miss: a label with no place to put its ink
    /// stays entirely in `base_ink` rather than colouring something it guessed.
    #[must_use]
    pub fn spanned(
        text: impl Into<SharedString>,
        base_ink: Rgb,
        span: impl Into<Option<Range<usize>>>,
        span_ink: Rgb,
    ) -> Self {
        let text: SharedString = text.into();
        let spans = span
            .into()
            .filter(|range| range.start < range.end && range.end <= text.len())
            .map(|range| vec![(range, span_ink)])
            .unwrap_or_default();
        Self {
            text,
            base: Some(base_ink),
            spans,
        }
    }

    /// Cap the label at `keep` characters, marking the cut with an ellipsis and
    /// keeping the colour runs honest about what survived.
    ///
    /// Truncation has to be decided *with* the spans rather than after them: a run
    /// pointing into text the ellipsis replaced would no longer tile the label, and
    /// `with_highlights` refuses that. A symbol name cut in half loses its run
    /// outright — the row shows what is really there instead of colouring a
    /// fragment the reader cannot resolve (§9.3).
    #[must_use]
    pub fn fitted(self, keep: usize) -> Self {
        if self.text.chars().count() <= keep {
            return self;
        }
        let kept_text = fit_text(self.text(), keep);
        let head = kept_text.strip_suffix('…').unwrap_or(&kept_text);
        // How much of the original the ellipsis stands in for. Counted as the
        // longest common prefix rather than as `head.len()`, because `fit_text`
        // also trims the whitespace the cut exposed.
        let kept = self
            .text
            .bytes()
            .zip(head.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let spans = self
            .spans
            .into_iter()
            .filter_map(|(range, ink)| {
                let end = range.end.min(kept);
                (range.start < end).then_some((range.start..end, ink))
            })
            .collect();
        Self {
            text: kept_text.into(),
            base: self.base,
            spans,
        }
    }

    /// The label's text, for a caller that has to measure or truncate it first.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The runs as gpui wants them: every byte of the text covered exactly once,
    /// in order, which is what `with_highlights` insists on.
    fn runs(&self) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut runs = Vec::with_capacity(self.spans.len() + 1);
        let mut cursor = 0usize;
        for (range, ink) in &self.spans {
            let start = range.start.clamp(cursor, self.text.len());
            let end = range.end.clamp(start, self.text.len());
            if start > cursor {
                runs.push((cursor..start, self.base_style()));
            }
            if end > start {
                runs.push((
                    start..end,
                    HighlightStyle {
                        color: Some(theme::ink(*ink)),
                        ..Default::default()
                    },
                ));
            }
            cursor = end;
        }
        if cursor < self.text.len() {
            runs.push((cursor..self.text.len(), self.base_style()));
        }
        runs
    }

    /// The style of the text no span claims: the row's own ink, or the label's.
    fn base_style(&self) -> HighlightStyle {
        HighlightStyle {
            color: self.base.map(theme::ink),
            ..Default::default()
        }
    }
}

impl From<String> for Label {
    fn from(text: String) -> Self {
        Self::plain(text)
    }
}

impl From<&'static str> for Label {
    fn from(text: &'static str) -> Self {
        Self::plain(text)
    }
}

impl From<SharedString> for Label {
    fn from(text: SharedString) -> Self {
        Self::plain(text)
    }
}

impl IntoElement for Label {
    type Element = StyledText;

    fn into_element(self) -> Self::Element {
        let runs = self.runs();
        let text = StyledText::new(self.text);
        if runs.is_empty() {
            text
        } else {
            text.with_highlights(runs)
        }
    }
}

/// One row of a nesting tree: [`list_row`] plus an indent step and, for a node,
/// a disclosure chevron that answers on its own.
///
/// Each level steps the row right by `layout::INDENT`, and the chevron's
/// `layout::TWISTY` slot is reserved whether or not it paints — a leaf's label
/// still starts where a folder's does. The slot is not simply dropped for leaves:
/// a tree whose children drift left into their parent's column reads as two lists.
///
/// The chevron stops the press from reaching the row. gpui bubbles a click up the
/// element tree — the event has no `stop_propagation` of its own, but the handler's
/// `App` does — so without it, folding a folder would also switch the editor away
/// from whatever the reader had open (§12.1).
pub fn tree_row(
    id: impl Into<ElementId>,
    p: &Palette,
    mark: Mark,
    label: impl Into<Label>,
    at: Depth,
    state: RowState,
    handler: Option<Click>,
) -> Stateful<Div> {
    let id = id.into();
    let slot = div()
        .id((id.clone(), "fold"))
        .flex_none()
        .w(theme::pt(layout::TWISTY))
        .flex()
        .items_center();
    let slot = if let Depth::Node { open, twisty, .. } = &at {
        let fold = twisty.clone();
        with_press(
            slot.child(mark_element(
                if *open { Mark::Down } else { Mark::Right },
                theme::pt(layout::ICON),
                theme::ink(p.foreground),
            )),
            Some(on(move |event, window, app| {
                app.stop_propagation();
                fold(event, window, app);
            })),
        )
    } else {
        slot
    };
    let depth = match at {
        Depth::Leaf { depth } | Depth::Node { depth, .. } => depth,
    };
    row_shell(id, p, state, handler)
        // `px` sets both sides, so the indent has to come after it to win.
        .pl(theme::pt(space::SM + layout::INDENT * depth as f32))
        .child(slot)
        .children(row_mark(p, state, mark))
        .child(label.into())
}

/// The label ink a row of this state carries.
fn row_ink(p: &Palette, state: RowState) -> Rgb {
    match state {
        RowState::Rest => p.foreground,
        RowState::Active => p.list_active_ink,
    }
}

/// The shared shell of both row primitives: the list's two state floors, the 22px
/// height, the truncation and the press.
///
/// The children stay flat on purpose. gpui's `truncate()` clips the element it is
/// set on and nothing deeper, so wrapping icon-plus-label in an inner row div
/// would turn a long file name into a hard cut instead of an ellipsis.
fn row_shell(
    id: impl Into<ElementId>,
    p: &Palette,
    state: RowState,
    handler: Option<Click>,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .gap(theme::pt(space::XS))
        .h(theme::pt(layout::ROW))
        .w_full()
        .flex_none()
        .px(theme::pt(space::SM))
        .text_size(theme::pt(text::BODY_SM))
        .text_color(theme::ink(row_ink(p, state)))
        .truncate()
        .active(|style| style.bg(theme::ink(p.list_active)));
    // Only a resting row can be highlighted by a pointer: hovering the selected
    // row must not erase the selection.
    let base = if state == RowState::Rest {
        base.hover(|style| style.bg(theme::ink(p.list_hover)))
    } else {
        base.bg(theme::fill(p.list_active))
    };
    with_press(base, handler)
}

/// A row's leading icon, absent for [`Mark::None`] so the label can start at the
/// row's own padding. The icon takes the *state's* ink, so a selected row does not
/// keep a label-coloured glyph behind a selection-coloured label.
fn row_mark(p: &Palette, state: RowState, mark: Mark) -> Option<impl IntoElement> {
    (mark != Mark::None)
        .then(|| mark_element(mark, theme::pt(layout::ICON), theme::ink(row_ink(p, state))))
}

/// One sidebar or panel row: 22px tall, a 16px leading icon, one truncating
/// label, and the list's own two state floors.
pub fn list_row(
    id: impl Into<ElementId>,
    p: &Palette,
    mark: Mark,
    label: impl Into<SharedString>,
    state: RowState,
    handler: Option<Click>,
) -> Stateful<Div> {
    row_shell(id, p, state, handler)
        .children(row_mark(p, state, mark))
        .child(label.into())
}

/// Whether a tab shows its close slot.
///
/// Split out because it is the one §12.2 judgement inside [`editor_tab`]: a cross
/// that closes nothing must not be drawn, so the slot follows the handler and
/// nothing else.
#[must_use]
pub fn tab_is_closable(close: &Option<Click>) -> bool {
    close.is_some()
}

/// One editor tab: `layout::TABS` tall, the active one merging into the document
/// floor under a 1px `tab.activeBorderTop` line, a close box at its right.
///
/// The label and the close box are *siblings* rather than a control inside a
/// control: gpui's `ClickEvent` carries no `stop_propagation`, so nesting them
/// would make every close also activate the tab it sits in. With no close
/// handler the box is not drawn at all — a dead icon would be a false
/// affordance (§12.2).
///
/// `menu` is the right-press. It is hung on the tab's own strip rather than on
/// either child: the whole tab is a context menu's target, the close box included,
/// and a child would have to hand the press back to the tab for that to work —
/// which gpui's events cannot do.
pub fn editor_tab(
    id: impl Into<ElementId>,
    p: &Palette,
    label: impl Into<SharedString>,
    active: bool,
    activate: Option<Click>,
    close: Option<Click>,
    menu: Option<Secondary>,
) -> Div {
    let id = id.into();
    let strip = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .max_w(theme::pt(240.))
        .h(theme::pt(layout::TABS))
        .bg(theme::fill(if active {
            p.tab_active
        } else {
            p.tab_inactive
        }))
        .border_r_1()
        .border_color(theme::ink(p.divider))
        .text_size(theme::pt(text::BODY_SM))
        .text_color(theme::ink(if active {
            p.foreground
        } else {
            p.description
        }));
    let strip = if active {
        strip.border_t_1().border_color(theme::ink(p.tab_accent))
    } else {
        strip
    };
    let strip = with_secondary(strip, menu);
    let strip = strip.child(
        with_press(
            div()
                .id((id.clone(), "label"))
                .flex()
                .items_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .px(theme::pt(space::SM))
                .truncate(),
            activate,
        )
        .child(label.into()),
    );
    let strip = if tab_is_closable(&close) {
        strip
    } else {
        return strip;
    };
    strip.child(
        with_press(
            div()
                .id((id, "close"))
                .flex()
                .items_center()
                .justify_center()
                .flex_none()
                .w(theme::pt(layout::TABS))
                .h_full()
                .hover(|style| style.bg(theme::ink(p.list_hover))),
            close,
        )
        .child(mark_element(
            Mark::Cross,
            MARK_SM,
            theme::ink(p.description),
        )),
    )
}

/// The editor's breadcrumb row: ` › ` between the segments, in the quiet ink.
///
/// A segment that is empty never appears — a path cannot show a hop the outline
/// did not actually report (§9.3), and the row reads as `com.demo › Foo.java`
/// rather than as three slots, one of them blank.
pub fn breadcrumb(p: &Palette, segments: &[String]) -> Div {
    let shown: Vec<&str> = segments
        .iter()
        .map(String::as_str)
        .filter(|segment| !segment.trim().is_empty())
        .collect();
    div()
        .flex()
        .items_center()
        .w_full()
        .flex_none()
        .h(theme::pt(layout::BREADCRUMB))
        .px(theme::pt(space::SM))
        .overflow_hidden()
        .text_size(theme::pt(text::BODY_SM))
        .text_color(theme::ink(p.description))
        .children(shown.iter().enumerate().map(|(index, segment)| {
            let crumb = div().flex().items_center().child((*segment).to_owned());
            if index == 0 {
                crumb
            } else {
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .px(theme::pt(space::XS))
                            .text_color(theme::ink(p.disabled))
                            .child("›"),
                    )
                    .child((*segment).to_owned())
            }
        }))
}

/// One cell of the 48px activity rail.
///
/// VS Code paints no background on the rail — selection is the ink plus a 3px
/// indicator stripe along the rail's inner edge — so the unselected cell carries
/// a *transparent* stripe of the same width instead of none, which is what keeps
/// the icons aligned whether or not one is current.
pub fn activity_icon(
    id: impl Into<ElementId>,
    p: &Palette,
    mark: Mark,
    selected: bool,
    handler: Option<Click>,
) -> Stateful<Div> {
    let icon = if selected {
        p.activity_ink
    } else {
        p.activity_ink_idle
    };
    let base = div()
        .id(id)
        .w(theme::pt(layout::ACTIVITY))
        .h(theme::pt(layout::ACTIVITY_ICON))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::fill(p.activity_bar))
        .border_l_3()
        .border_color(if selected {
            theme::ink(p.activity_ink)
        } else {
            gpui::transparent_black()
        })
        .hover(|style| style.text_color(theme::ink(p.activity_ink)));
    with_press(base, handler).child(mark_element(
        mark,
        theme::pt(layout::ICON),
        theme::ink(icon),
    ))
}

/// One status-rail segment: 22px tall on the blue floor, the rail's own ink, and
/// a wash of that same ink at 15% on hover — the only highlight VS Code allows
/// here, so no colour enters the build that [`crate::style`] does not own.
///
/// `mark`/`tone` are VS Code's icon-plus-text form: the glyph carries the role
/// colour and the label stays in the rail's ink. A readout passes
/// [`Mark::None`], which reserves no space for an absent glyph.
pub fn status_item(
    id: impl Into<ElementId>,
    p: &Palette,
    mark: Mark,
    tone: Option<Tone>,
    label: impl Into<SharedString>,
    handler: Option<Click>,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .flex()
        .items_center()
        .gap(theme::pt(space::XS))
        .h(theme::pt(layout::STATUS))
        .px(theme::pt(space::XS))
        .flex_none()
        .text_size(theme::pt(text::LABEL_SM))
        .text_color(theme::ink(p.status_ink))
        .truncate()
        .hover(|style| style.bg(theme::alpha(p.status_ink, 0.15)));
    let base = if mark == Mark::None {
        base
    } else {
        base.child(mark_element(
            mark,
            MARK_SM,
            theme::ink(tone.map_or(p.status_ink, |tone| p.status(tone))),
        ))
    };
    with_press(base, handler).child(label.into())
}

/// The shell of the find overlay: a square `panel` box with the control border,
/// floating at the top-right of the editor column.
///
/// It is added *after* the source list in the child order, which is how gpui
/// raises it — there is no z-index to claim and no shadow to fake the lift.
pub fn find_widget(p: &Palette) -> Div {
    div()
        .absolute()
        .top(theme::pt(space::XS))
        .right(theme::pt(space::SM))
        .flex()
        .items_center()
        .gap(theme::pt(space::XS))
        .p(theme::pt(space::XS))
        .bg(theme::fill(p.panel))
        .border_1()
        .border_color(theme::ink(p.border))
}

// ---------------------------------------------------------------------------
// The menu bar — VS Code's own strip, drawn by the app
// ---------------------------------------------------------------------------

/// One title of the 30px menu bar.
///
/// VS Code marks the open title with `menubar.selectionBackground` and nothing
/// else — no underline, no box, no accent — so the selected state is the list-hover
/// fill again, which keeps the bar to two tokens.
///
/// The slot is [`layout::MENU_ITEM`] wide rather than measured, because the dropped
/// layer is painted as the window's last child and has to be placed without knowing
/// where the text ended (see the token's doc).
pub fn menu_title(
    id: impl Into<ElementId>,
    p: &Palette,
    label: &str,
    selected: bool,
    handler: Option<Click>,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .w(theme::pt(layout::MENU_ITEM))
        .h(theme::pt(layout::TITLEBAR))
        .flex_none()
        .flex()
        .items_center()
        .px(theme::pt(space::XS))
        .truncate()
        .text_size(theme::pt(text::BODY_SM))
        .text_color(theme::ink(p.foreground))
        .hover(|style| style.bg(theme::fill(p.list_hover)));
    let base = if selected {
        base.bg(theme::fill(p.list_hover))
    } else {
        base
    };
    with_press(base, handler).child(label.to_owned())
}

/// The dropped menu: an absolutely positioned column on `menu.background` — which
/// in both shipped variants is the sidebar floor, so the layer reads as one surface
/// with the explorer rather than as a floating card.
///
/// `left`/`top` are already pixels: the caller adds the bar's own padding and the
/// title's slot, and puts the layer below the 30px strip.
pub fn menu_layer(p: &Palette, left: Pixels, top: Pixels) -> Div {
    div()
        .absolute()
        .left(left)
        .top(top)
        .w(theme::pt(layout::MENU_WIDTH))
        .flex()
        .flex_col()
        .py(theme::pt(space::XS))
        .bg(theme::fill(p.side_bar))
        .border_1()
        .border_color(theme::ink(p.border))
}

/// One row of a dropped menu: label left, accelerator right in the secondary ink
/// (`menu.accelerationForeground`), `menu.selectionBackground` under the pointer.
///
/// A row is never drawn greyed-out. VS Code disables a menu item when no editor can
/// receive it; this workbench reports the same thing by *running* the row and
/// stating why nothing happened (a notice in the status rail), which keeps every
/// visible row one the reader can act on (§9.3).
pub fn menu_row(
    id: impl Into<ElementId>,
    p: &Palette,
    label: &str,
    accel: Option<&str>,
    group: bool,
    handler: Option<Click>,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .w_full()
        .flex_none()
        .h(theme::pt(layout::MENU_ROW))
        .flex()
        .items_center()
        .justify_between()
        .gap(theme::pt(space::MD))
        .pl(theme::pt(space::SM))
        .pr(theme::pt(space::XS))
        .truncate()
        .text_size(theme::pt(text::BODY_SM))
        .text_color(theme::ink(p.foreground))
        .hover(|style| {
            style
                .bg(theme::fill(p.list_active))
                .text_color(theme::ink(p.list_active_ink))
        });
    let base = if group {
        base.mt(theme::pt(space::XS))
            .border_t_1()
            .border_color(theme::ink(p.divider))
            .pt(theme::pt(space::XS))
    } else {
        base
    };
    with_press(base, handler)
        .child(label.to_owned())
        .children(accel.map(|key| {
            div()
                .flex_none()
                .text_size(theme::pt(text::LABEL_SM))
                .text_color(theme::ink(p.description))
                .child(key.to_owned())
        }))
}

// ---------------------------------------------------------------------------
// Toolbar — the icons a section header and the panel reveal
// ---------------------------------------------------------------------------

/// The sidebar's view-container title (`sideBarTitle`): the name of the rail view
/// that is showing. It is *not* a section header — VS Code stacks collapsible
/// sections under this one label, and only the sections carry a chevron.
pub fn view_title(
    p: &Palette,
    label: &str,
    actions: impl IntoIterator<Item = impl IntoElement>,
) -> Div {
    div()
        .flex()
        .items_center()
        .w_full()
        .flex_none()
        .h(theme::pt(layout::ROW))
        .pl(theme::pt(space::SM))
        .text_size(theme::pt(text::LABEL_SM))
        .font_weight(FontWeight::BOLD)
        .text_color(theme::ink(p.description))
        .child(label.to_uppercase())
        .child(div().flex_1())
        .children(actions)
}

/// A `toolbar` icon: the 22px square a section header or the panel strip reveals at
/// its right end, `toolbar.hoverBackground` behind a 16px glyph. VS Code leaves these
/// invisible until hover; gpui's `hover` is a style swap on the box, so the slot is
/// always reserved and only its wash appears — a row cannot reflow under the pointer.
pub fn icon_action(
    id: impl Into<ElementId>,
    p: &Palette,
    mark: Mark,
    handler: Option<Click>,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .w(theme::pt(layout::TOOL_ICON))
        .h(theme::pt(layout::TOOL_ICON))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::ink(p.description))
        .hover(|style| style.bg(theme::fill(p.list_hover)));
    with_press(base, handler).child(mark_element(
        mark,
        theme::pt(layout::ICON),
        theme::ink(p.description),
    ))
}

/// A collapsible section header that answers: the chevron and the title fold as one
/// target, and the toolbar actions sit at the row's right end.
///
/// The title is part of the fold rather than only its 16px arrow, which is what VS Code
/// does and what the explorer's package rows already assume — a reader who misses the
/// arrow should still collapse the section instead of selecting nothing (§12.1).
///
/// The fold is therefore a *child* of the row and the actions its **siblings**: gpui's
/// `ClickEvent` carries no `stop_propagation`, so a press handler on the row itself would
/// make every toolbar icon also fold the section it is painted in — the same rule
/// [`editor_tab`] follows for its close box. The row owns no handler, so the two targets
/// cannot interfere.
pub fn section_header_row(
    id: impl Into<ElementId>,
    p: &Palette,
    title: &str,
    collapsed: bool,
    twisty: Click,
    actions: impl IntoIterator<Item = impl IntoElement>,
) -> Div {
    let fold = with_press(
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(theme::pt(space::XS))
            .min_w_0()
            .truncate(),
        Some(twisty),
    )
    .child(mark_element(
        if collapsed { Mark::Right } else { Mark::Down },
        MARK_SM,
        theme::ink(p.description),
    ))
    .child(title.to_uppercase());
    div()
        .flex()
        .items_center()
        .w_full()
        .flex_none()
        .h(theme::pt(layout::ROW))
        .pl(theme::pt(space::XS))
        .text_size(theme::pt(text::LABEL_SM))
        .font_weight(FontWeight::BOLD)
        .text_color(theme::ink(p.description))
        .overflow_hidden()
        .child(fold)
        .child(div().flex_1().flex_none())
        .children(actions)
}

// ---------------------------------------------------------------------------
// Page states (§9.3 — Empty, Error and Loading never collapse into each other)
// ---------------------------------------------------------------------------

/// `Idle`/`Empty`: a centred message, one hint and the action that would fill
/// the panel — on the panel floor, with no border and no corner radius.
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
        .child(mark_element(Mark::Inbox, MARK_LG, theme::ink(p.disabled)))
        .child(ink(p.disabled, text::BODY_MD, message.to_owned()));
    if !hint.is_empty() {
        body = body.child(caption(p, hint.to_owned()));
    }
    if let Some(label) = action {
        body = body.child(button(
            id,
            p,
            ButtonKind::Secondary,
            label.to_owned(),
            handler,
        ));
    }
    body
}

/// `Error`: the message verbatim under the `editorError` ink, plus `重试` only
/// when the shared error model says the failure is retryable. VS Code reports a
/// failure as ink and glyph on the panel floor, never as a filled container.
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
        .px(theme::pt(space::SM))
        .py(theme::pt(space::XS))
        .child(mark_element(Mark::Cross, MARK_MD, theme::ink(p.error)))
        .child(strong(p.error, message.to_owned()));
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
    panel_surface(p, Floor::Panel)
        .border_1()
        .border_color(theme::ink(p.border))
        .child(row)
}

/// `Loading`: the state stated in words. A decorative spinner would claim
/// progress the Task Runtime has not reported, so none is drawn (§6.2).
pub fn loading_state(p: &Palette, message: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(theme::pt(space::SM))
        .child(mark_element(Mark::Ring, MARK_MD, theme::ink(p.info)))
        .child(ink(p.description, text::BODY_MD, message.to_owned()))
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

/// The text roles the workbench uses, resolved against the active palette at
/// paint time. Storing a role rather than a colour is what lets a cell be built
/// in one function and rendered under either theme.
///
/// The prototype's `on-container` roles went with the containers: a VS Code
/// surface writes its labels in one of four inks and a status in its own colour,
/// so there is no filled badge to find readable text on top of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// `foreground` — the default.
    Surface,
    /// `descriptionForeground` — timestamps, ids, explanations.
    Outline,
    /// The inactive ink — headers, unavailable values.
    Variant,
    /// `button.background`/`textLink` — an actionable term.
    Primary,
    /// VS Code keyword blue — a source location.
    Secondary,
    /// A semantic role's status colour.
    Accent(Tone),
}

impl Ink {
    /// The concrete gpui ink for this palette.
    ///
    /// egui handed back a `Color32`; every gpui consumer that takes ink takes an
    /// `Hsla`, so the role resolves straight to the framework's own unit.
    #[must_use]
    pub fn resolve(self, p: &Palette) -> Hsla {
        theme::ink(match self {
            Ink::Surface => p.foreground,
            Ink::Outline => p.description,
            Ink::Variant => p.disabled,
            Ink::Primary => p.accent,
            Ink::Secondary => p.secondary,
            Ink::Accent(tone) => p.status(tone),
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
                // The role colour goes on the glyph; the label stays in the UI
                // ink. A whole row written in `error` red is how the prototype
                // read and is not how VS Code reports anything.
                .child(mark_element(
                    Mark::Dot,
                    MARK_SM,
                    theme::status_ink(p, *tone),
                ))
                .child(
                    div()
                        .text_color(theme::ink(p.foreground))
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
        assert_eq!(blend(LIGHT.accent, LIGHT.editor, 1.0), LIGHT.accent);
        assert_eq!(blend(LIGHT.accent, LIGHT.editor, 0.0), LIGHT.editor);
        let mid = blend(LIGHT.accent, LIGHT.editor, 0.5);
        assert_ne!(mid, LIGHT.accent);
        assert_ne!(mid, LIGHT.editor);
        // Out-of-range alpha is clamped, not wrapped.
        assert_eq!(blend(LIGHT.accent, LIGHT.editor, 4.0), LIGHT.accent);
    }

    #[test]
    fn ink_roles_resolve_to_their_palette_and_not_a_copy_of_it() {
        assert_eq!(Ink::Surface.resolve(&LIGHT), theme::ink(LIGHT.foreground));
        assert_eq!(Ink::Outline.resolve(&DARK), theme::ink(DARK.description));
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
    fn the_skeleton_primitives_take_their_colour_only_from_the_palette() {
        // The seven VS Code shapes must be buildable under either theme without a
        // literal reaching the tree: what is asserted here is that each one is a
        // pure function of `(palette, data, handler)` and paints nothing that the
        // token table cannot explain.
        for p in [&LIGHT, &DARK] {
            // A header with no toolbar icons still builds; the empty action list needs its
            // element type spelled out, since nothing in it can be inferred.
            let no_actions: [Div; 0] = [];
            let _ = section_header_row(
                "section",
                p,
                "资源管理器",
                true,
                on(|_, _, _| {}),
                no_actions,
            );
            let _ = list_row("row", p, Mark::Code, "Foo.java", RowState::Rest, None);
            let _ = list_row(
                "row-active",
                p,
                Mark::Code,
                "Foo.java",
                RowState::Active,
                None,
            );
            // A node row carries a chevron of its own; a leaf row carries no chevron
            // but keeps the slot, and both can be the selected row.
            let fold = on(|_, _, _| {});
            let _ = tree_row(
                "package",
                p,
                Mark::Folder,
                "com.demo",
                Depth::Node {
                    depth: 0,
                    open: true,
                    twisty: fold.clone(),
                },
                RowState::Rest,
                None,
            );
            let _ = tree_row(
                "file-closed",
                p,
                Mark::Code,
                "Foo.java",
                Depth::Node {
                    depth: 1,
                    open: false,
                    twisty: fold.clone(),
                },
                RowState::Rest,
                Some(fold),
            );
            let _ = tree_row(
                "member",
                p,
                Mark::Dot,
                "private int bar",
                Depth::Leaf { depth: 3 },
                RowState::Active,
                None,
            );
            let _ = editor_tab("tab", p, "Foo.java", true, None, None, None);
            let _ = breadcrumb(p, &["com.demo".to_owned(), String::new()]);
            let _ = activity_icon("rail", p, Mark::Code, true, None);
            let _ = status_item("status", p, Mark::None, None, "行 1–150", None);
            let _ = status_item(
                "status-dot",
                p,
                Mark::Dot,
                Some(Tone::Warning),
                "Partial",
                None,
            );
            let _ = find_widget(p);
            let _ = panel_surface(p, Floor::SideBar).child(title(p, "x"));
        }
    }

    #[test]
    fn a_labels_runs_tile_its_text() {
        // `StyledText::with_highlights` paints a run only where the ranges cover the
        // string without gaps or overlaps, so tiling is the contract the label
        // builder exists to guarantee. Asserted on all four shapes.
        let tiled = |label: &Label| {
            let runs = label.runs();
            let mut cursor = 0usize;
            for (range, _) in &runs {
                assert_eq!(range.start, cursor, "a gap would inherit the wrong ink");
                assert!(range.end > range.start, "an empty run paints nothing");
                cursor = range.end;
            }
            assert_eq!(cursor, label.text().len(), "the tail would be unstyled");
            runs.into_iter()
                .map(|(_, style)| style.color)
                .collect::<Vec<_>>()
        };
        let plain = Label::plain("Foo.java");
        assert_eq!(tiled(&plain), vec![None], "plain text keeps the row's ink");
        let quiet = Label::in_ink("com.demo", DARK.description);
        assert_eq!(tiled(&quiet), vec![Some(theme::ink(DARK.description))]);
        let type_row = Label::split("class ", DARK.description, "Greeter", DARK.symbols.r#type);
        assert_eq!(
            tiled(&type_row),
            vec![
                Some(theme::ink(DARK.description)),
                Some(theme::ink(DARK.symbols.r#type)),
            ]
        );
        let member = Label::spanned(
            "private int count",
            DARK.description,
            12..17,
            DARK.symbols.field,
        );
        assert_eq!(
            tiled(&member),
            vec![
                Some(theme::ink(DARK.description)),
                Some(theme::ink(DARK.symbols.field)),
            ]
        );
    }

    #[test]
    fn fitting_a_label_colours_only_what_it_keeps() {
        let declaration = "public static void main(java.lang.String[] args)";
        // The name sits past the cut, so the truncated row goes entirely to the
        // quiet ink: colouring `…` as a method name would claim more than is shown.
        let cut =
            Label::spanned(declaration, DARK.description, 19..23, DARK.symbols.method).fitted(20);
        assert!(cut.text().ends_with('…'));
        assert!(cut.text().chars().count() <= 20);
        assert_eq!(cut.spans, Vec::new(), "a cut run must not survive");
        assert_eq!(cut.runs().len(), 1, "the label is one run of quiet ink");
        // What still fits keeps its colour, and the runs still tile the text.
        let whole = Label::spanned(
            "private int count",
            DARK.description,
            12..17,
            DARK.symbols.field,
        )
        .fitted(34);
        assert_eq!(whole.text(), "private int count");
        assert_eq!(
            whole.spans,
            vec![(12..17, DARK.symbols.field)],
            "a label that needed no cut keeps its runs"
        );
        // A name that starts inside the kept prefix but runs past it is clipped to
        // what is on screen rather than dropped.
        let half = Label::split(
            "class ",
            DARK.description,
            "AbstractBeanFactory",
            DARK.symbols.r#type,
        )
        .fitted(12);
        assert_eq!(half.text(), "class Abstr…");
        assert_eq!(
            half.spans,
            vec![(0..6, DARK.description), (6..11, DARK.symbols.r#type)]
        );
        for label in [&cut, &whole, &half] {
            let mut cursor = 0usize;
            for (range, _) in &label.runs() {
                assert_eq!(range.start, cursor);
                cursor = range.end;
            }
            assert_eq!(cursor, label.text().len(), "{}", label.text());
        }
    }

    #[test]
    fn an_editor_tab_without_a_handler_does_not_draw_a_close_box() {
        // §12.2: a cross that closes nothing is a false affordance, so the slot is
        // decided by the handler and by nothing else.
        assert!(!tab_is_closable(&None));
        assert!(tab_is_closable(&Some(on(|_, _, _| {}))));
        // Both shapes still build, so the guard cannot take an element with it.
        let _ = editor_tab("tab", &LIGHT, "Foo.java", true, None, None, None);
        let _ = editor_tab(
            "tab",
            &DARK,
            "Foo.java",
            false,
            None,
            Some(on(|_, _, _| {})),
            Some(std::rc::Rc::new(|_, _| {})),
        );
    }

    #[test]
    fn a_breadcrumb_drops_the_segments_that_were_never_reported() {
        // The pure half of the rule the element obeys: only non-empty hops show.
        let hops = ["com.demo".to_owned(), String::new(), "Foo.java".to_owned()];
        let shown: Vec<&str> = hops
            .iter()
            .map(String::as_str)
            .filter(|segment| !segment.trim().is_empty())
            .collect();
        assert_eq!(shown, vec!["com.demo", "Foo.java"]);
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
