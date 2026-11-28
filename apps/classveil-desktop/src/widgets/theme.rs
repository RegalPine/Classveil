//! Design tokens rendered as gpui styles (JRX-TECH-013 §3.2, JRX-TECH-019 §10.3).
//!
//! [`crate::style`] holds the token *tables* and knows nothing about any UI
//! framework; this module is where those tables become gpui colours, lengths and
//! fonts. It replaces egui's global `Visuals`/`Style` install step, which has no
//! gpui equivalent: gpui is a retained-mode tree, so a style is *attached to an
//! element* rather than configured once per context. The consequence, taken
//! seriously, is that there is no global mutable style state to reason about —
//! every primitive receives the palette it renders with as an argument.
//!
//! The rules mirror the parent module: pure functions, no IO, no `notify`, no
//! state. Decisions (which tone a status takes, which palette a theme selects)
//! stay in `style`; this module only converts.

use gpui::{Fill, Font, Hsla, Pixels, Rgba, StyleRefinement, TextStyle, px, transparent_black};

use crate::state::Theme;
use crate::style::{self, Palette, Rgb, Tone};

/// A token colour as an opaque paint fill.
///
/// `Rgb` is already `0xRRGGBB`, gpui's own hex literal, so no HSL round-trip is
/// involved and the prototype hex stays the single source of truth.
#[must_use]
pub fn fill(value: Rgb) -> Rgba {
    gpui::rgb(value)
}

/// A token colour as text ink or a stroke.
#[must_use]
pub fn ink(value: Rgb) -> Hsla {
    fill(value).into()
}

/// A token colour at an explicit alpha, for translucent fills over a surface.
#[must_use]
pub fn alpha(value: Rgb, alpha: f32) -> Hsla {
    let mut color = ink(value);
    color.a = alpha.clamp(0.0, 1.0);
    color
}

/// The 1px hairline that carries all hierarchy in this system.
///
/// egui measured a stroke as a `Stroke`; gpui measures it as a width plus a
/// colour, so only the width is a token here.
#[must_use]
pub fn hairline() -> Pixels {
    px(1.0)
}

/// A token length, in the prototype's points, as gpui logical pixels.
///
/// gpui applies the window's scale factor at paint time, so a token needs no
/// `pixels_per_point` multiplication (the egui `scale` field is gone for good).
#[must_use]
pub fn pt(value: f32) -> Pixels {
    px(value)
}

/// The palette a theme selects — the render surface's one entry point to tokens.
#[must_use]
pub fn palette_of(theme: Theme) -> &'static Palette {
    style::palette(theme)
}

/// The monospace family for the host, delegated to the font decision layer.
///
/// gpui ships no monospace face, so a mono run must name one; the table and the
/// never-assume-a-font rule behind it live in [`crate::fonts`].
#[must_use]
pub fn mono_family() -> &'static str {
    crate::fonts::mono_family(std::env::consts::OS)
}

/// The `Font` a run of one family needs, keeping the window's weight/style.
#[must_use]
pub fn font_for(base: &TextStyle, monospace: bool) -> Font {
    if monospace {
        Font {
            family: mono_family().into(),
            ..base.font()
        }
    } else {
        base.font()
    }
}

/// A hover style refinement that swaps the background — the shape egui's
/// `widgets.hovered` visual used to describe.
pub fn hover_fill(value: Rgb) -> impl FnOnce(StyleRefinement) -> StyleRefinement {
    move |mut style: StyleRefinement| {
        style.background = Some(Fill::from(ink(value)));
        style
    }
}

/// A pressed style refinement, standing in for egui's `widgets.active`.
pub fn active_fill(value: Rgb) -> impl FnOnce(StyleRefinement) -> StyleRefinement {
    move |mut style: StyleRefinement| {
        style.background = Some(Fill::from(ink(value)));
        style
    }
}

/// The six workbench floors and the ink each one carries, resolved from one
/// palette in a single pass.
///
/// VS Code draws its hierarchy out of floor colour plus a 1px hairline — no
/// shadow, no corner radius — so the shell's chrome is exactly a table of those
/// floors. Building it once per frame keeps every `bg(…)` in `app.rs`/`pages.rs`
/// reading a token instead of re-deriving one, and makes a missing floor a type
/// error rather than a colour nobody noticed had gone.
#[derive(Debug, Clone, Copy)]
pub struct ChromeColors {
    // --- the floors ---
    /// `editor.background`, which is also the window's base.
    pub editor: Hsla,
    /// `panel.background` — the bottom panel.
    pub panel: Hsla,
    /// `sideBar.background`.
    pub side_bar: Hsla,
    /// `activityBar.background`.
    pub activity_bar: Hsla,
    /// `titleBar.activeBackground`.
    pub title_bar: Hsla,
    /// `statusBar.background` — the blue rail.
    pub status_bar: Hsla,
    // --- the edges ---
    /// A control's resting outline.
    pub border: Hsla,
    /// The hairline between two floors.
    pub divider: Hsla,
    // --- ink ---
    /// Default UI ink.
    pub foreground: Hsla,
    /// Secondary ink: section headers, explanations.
    pub description: Hsla,
    /// Inactive/unavailable ink.
    pub disabled: Hsla,
    // --- the tab strip ---
    /// The strip behind the tabs.
    pub tab_bar: Hsla,
    /// The focused tab (deliberately the editor floor).
    pub tab_active: Hsla,
    /// Every other tab.
    pub tab_inactive: Hsla,
    /// The 1px accent over the focused tab.
    pub tab_accent: Hsla,
    // --- list states ---
    /// `list.hoverBackground`.
    pub list_hover: Hsla,
    /// `list.activeSelectionBackground`.
    pub list_active: Hsla,
    /// The ink that survives the active row.
    pub list_active_ink: Hsla,
    // --- the rails ---
    /// Ink on the status rail.
    pub status_ink: Hsla,
    /// The selected rail icon.
    pub activity_ink: Hsla,
    /// An unselected rail icon.
    pub activity_ink_idle: Hsla,
}

impl ChromeColors {
    /// Resolves the chrome out of one theme variant.
    #[must_use]
    pub fn new(p: &Palette) -> Self {
        Self {
            editor: ink(p.editor),
            panel: ink(p.panel),
            side_bar: ink(p.side_bar),
            activity_bar: ink(p.activity_bar),
            title_bar: ink(p.title_bar),
            status_bar: ink(p.status_bar),
            border: ink(p.border),
            divider: ink(p.divider),
            foreground: ink(p.foreground),
            description: ink(p.description),
            disabled: ink(p.disabled),
            tab_bar: ink(p.tab_bar),
            tab_active: ink(p.tab_active),
            tab_inactive: ink(p.tab_inactive),
            tab_accent: ink(p.tab_accent),
            list_hover: ink(p.list_hover),
            list_active: ink(p.list_active),
            list_active_ink: ink(p.list_active_ink),
            status_ink: ink(p.status_ink),
            activity_ink: ink(p.activity_ink),
            activity_ink_idle: ink(p.activity_ink_idle),
        }
    }
}

/// The three VS Code button forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// `button.background` filled, white label, no border — the page's one
    /// main action.
    Primary,
    /// A quiet control: transparent, `foreground` label, 1px `border`, and the
    /// list-hover wash on pointer-over. VS Code's own secondary buttons carry no
    /// fill at rest either.
    Secondary,
    /// A link-shaped control: no fill, no border, role-coloured label.
    Text(Tone),
}

/// The ink a status-bearing label or icon takes. VS Code reports a state as
/// *colour plus glyph* and never as a filled container, so the role resolves to
/// exactly one ink — the same value a mark is painted with.
#[must_use]
pub fn status_ink(p: &Palette, tone: Tone) -> Hsla {
    ink(p.status(tone))
}

/// The `(fill, ink)` pair for a count badge — a count, never a status claim.
///
/// The values are the token layer's [`Palette::count_badge`]; this only turns them
/// into gpui colours so the badge and its ink cannot drift apart.
#[must_use]
pub fn count_badge(p: &Palette) -> (Hsla, Hsla) {
    let (badge, ink_badge) = p.count_badge();
    (ink(badge), ink(ink_badge))
}

/// A button variant resolved against one palette: what to fill, what to fill on
/// hover, what to write the label in and whether a border is due.
#[derive(Debug, Clone, Copy)]
pub struct ButtonColors {
    /// The resting background — transparent for the two unfilled forms.
    pub fill: Hsla,
    /// The background while the pointer is over it.
    pub hover: Hsla,
    /// The label colour.
    pub ink: Hsla,
    /// The border colour, or `None` for the borderless variants.
    pub border: Option<Hsla>,
}

/// The workbench button table (`button.*`, `list.hoverBackground`, `input.border`).
#[must_use]
pub fn button_colors(p: &Palette, kind: ButtonKind) -> ButtonColors {
    // The resting fill is either a palette floor or nothing at all: a VS Code
    // secondary/text button shows the surface it stands on, so it is painted with
    // `transparent_black` rather than with a colour that would fake a floor.
    let (base, hover, fg, stroke) = match kind {
        // `button.foreground` is `#FFFFFF` in both Default Dark+ and Default
        // Light+, which is the same white the status rail writes, so the theme's
        // one white ink token stands for both rather than inventing a literal.
        ButtonKind::Primary => (Some(p.button), p.button_hover, p.status_ink, None),
        ButtonKind::Secondary => (None, p.list_hover, p.foreground, Some(p.border)),
        ButtonKind::Text(tone) => (None, p.list_hover, p.status(tone), None),
    };
    ButtonColors {
        fill: base.map_or_else(transparent_black, ink),
        hover: ink(hover),
        ink: ink(fg),
        border: stroke.map(ink),
    }
}

/// Every colour a [`crate::input::TextInput`] paints with, resolved once per
/// theme change instead of looked up per frame.
#[derive(Debug, Clone, Copy)]
pub struct FieldColors {
    /// The resting background of the box.
    pub fill: Hsla,
    /// The resting border.
    pub border: Hsla,
    /// The border while focused — the accent claim, so it must be visible.
    pub focus: Hsla,
    /// The committed text.
    pub ink: Hsla,
    /// The placeholder, which must never read as a value.
    pub placeholder: Hsla,
    /// The selection band behind the text.
    pub selection: Hsla,
    /// The caret.
    pub caret: Hsla,
    /// The disabled background.
    pub disabled: Hsla,
}

impl FieldColors {
    /// Resolves the field palette out of one theme variant.
    ///
    /// `input.*` semantics: the box sits on the panel floor, carries the widget
    /// border at rest, and earns the `focusBorder` colour when focused — which is
    /// the only outline VS Code ever draws around a text field.
    #[must_use]
    pub fn new(p: &Palette) -> Self {
        Self {
            fill: ink(p.panel),
            border: ink(p.divider),
            focus: ink(p.focus),
            ink: ink(p.foreground),
            placeholder: ink(p.disabled),
            selection: ink(p.selection),
            caret: ink(p.accent),
            disabled: ink(p.list_hover),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{DARK, LIGHT};

    #[test]
    fn a_token_reaches_gpui_without_a_hex_drift() {
        // The point of this module is a *lossless* mapping: 0x005FB8 must arrive
        // as (0, 95, 184) and nothing else.
        let rgba = fill(LIGHT.accent);
        assert_eq!(rgba.r, 0x00 as f32 / 255.0);
        assert_eq!(rgba.g, 0x5F as f32 / 255.0);
        assert_eq!(rgba.b, 0xB8 as f32 / 255.0);
        assert_eq!(rgba.a, 1.0);
        let hsla = ink(LIGHT.accent);
        assert_eq!(hsla.a, 1.0);
        assert_eq!(alpha(LIGHT.accent, 0.5).a, 0.5);
    }

    #[test]
    fn alpha_clamps_rather_than_inventing_a_colour() {
        assert_eq!(alpha(LIGHT.accent, -1.0).a, 0.0);
        assert_eq!(alpha(LIGHT.accent, 9.0).a, 1.0);
    }

    #[test]
    fn the_dark_palette_is_not_the_light_one() {
        // A palette passed by mistake would silently re-skin the workbench.
        assert_ne!(ink(LIGHT.editor), ink(DARK.editor));
        assert_eq!(ink(palette_of(Theme::Dark).editor), ink(DARK.editor));
        assert_eq!(ink(palette_of(Theme::Light).editor), ink(LIGHT.editor));
    }

    #[test]
    fn each_button_variant_keeps_its_vs_code_pairing() {
        // Three forms, and only three: a filled main action, a bordered quiet one
        // and a link. A pill-shaped tonal button is not a VS Code control.
        let primary = button_colors(&LIGHT, ButtonKind::Primary);
        assert_eq!(primary.fill, ink(LIGHT.button));
        assert_eq!(primary.hover, ink(LIGHT.button_hover));
        assert_eq!(primary.ink, ink(LIGHT.status_ink));
        assert_eq!(primary.border, None, "a filled primary carries no border");
        let secondary = button_colors(&LIGHT, ButtonKind::Secondary);
        assert_eq!(
            secondary.fill.a, 0.0,
            "a secondary button shows the floor it stands on"
        );
        assert_eq!(secondary.border, Some(ink(LIGHT.border)));
        assert_eq!(secondary.hover, ink(LIGHT.list_hover));
        assert_eq!(secondary.ink, ink(LIGHT.foreground));
        let text = button_colors(&DARK, ButtonKind::Text(Tone::Error));
        assert_eq!(text.fill.a, 0.0);
        assert_eq!(text.border, None, "a link carries no outline");
        assert_eq!(text.ink, ink(DARK.error));
        assert_eq!(text.hover, ink(DARK.list_hover));
        // The dark primary is a different blue, so the variant really is resolved
        // against the palette it was handed and not baked in.
        assert_ne!(primary.fill, button_colors(&DARK, ButtonKind::Primary).fill);
    }

    #[test]
    fn the_chrome_resolves_every_floor_without_collapsing_two() {
        let chrome = ChromeColors::new(&DARK);
        let floors = [
            chrome.editor,
            chrome.panel,
            chrome.side_bar,
            chrome.activity_bar,
            chrome.title_bar,
            chrome.status_bar,
            chrome.tab_inactive,
        ];
        for (index, a) in floors.iter().enumerate() {
            for b in floors.iter().skip(index + 1) {
                assert_ne!(a, b, "two chrome floors paint the same colour");
            }
        }
        // The active tab is the document, so it merges with the editor by design.
        assert_eq!(chrome.tab_active, chrome.editor);
        assert_ne!(chrome.divider, chrome.editor, "the hairline must survive");
        assert_ne!(chrome.status_ink, chrome.status_bar);
        assert_ne!(chrome.activity_ink, chrome.activity_ink_idle);
    }

    #[test]
    fn a_status_ink_is_the_role_colour_and_never_a_floor() {
        for p in [&LIGHT, &DARK] {
            assert_eq!(status_ink(p, Tone::Error), ink(p.error));
            assert_eq!(status_ink(p, Tone::Primary), ink(p.accent));
            assert_eq!(status_ink(p, Tone::Neutral), ink(p.description));
            let (fill, ink) = count_badge(p);
            assert_ne!(fill, ink, "an unreadable badge");
            assert_ne!(
                ink,
                status_ink(p, Tone::Error),
                "a badge that reads as a state"
            );
        }
    }

    #[test]
    fn the_mono_family_delegates_to_the_font_layer() {
        // One table, one owner: the theme must not keep its own platform list.
        for os in ["macos", "windows", "linux", "freebsd"] {
            assert_eq!(
                crate::fonts::mono_family(os),
                match os {
                    "macos" => "Menlo",
                    "windows" => "Consolas",
                    "linux" => "DejaVu Sans Mono",
                    _ => crate::fonts::SYSTEM_UI_FONT,
                },
                "{os}"
            );
        }
    }

    #[test]
    fn the_field_palette_separates_placeholder_from_value() {
        let field = FieldColors::new(&LIGHT);
        assert_ne!(
            field.ink, field.placeholder,
            "a placeholder must not read as a committed path"
        );
        assert_ne!(field.focus, field.border, "focus must be visible");
        assert_ne!(field.fill, field.disabled);
    }
}
