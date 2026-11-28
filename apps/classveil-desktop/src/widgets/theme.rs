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

use gpui::{Fill, Font, Hsla, Pixels, Rgba, StyleRefinement, TextStyle, px};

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

/// A button variant resolved against one palette: what to fill, what to fill on
/// hover, what to write the label in and whether a border is due.
#[derive(Debug, Clone, Copy)]
pub struct ButtonColors {
    /// The resting background.
    pub fill: Hsla,
    /// The background while the pointer is over it.
    pub hover: Hsla,
    /// The label colour.
    pub ink: Hsla,
    /// The border colour, or `None` for the borderless variants.
    pub border: Option<Hsla>,
}

/// The prototype's button colour table (`styles.buttons.{primary,tonal,…}`).
#[must_use]
pub fn button_colors(p: &Palette, kind: ButtonKind) -> ButtonColors {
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
    ButtonColors {
        fill: ink(base),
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
    #[must_use]
    pub fn new(p: &Palette) -> Self {
        Self {
            fill: ink(p.container_lowest),
            border: ink(p.outline_variant),
            focus: ink(p.primary),
            ink: ink(p.on_surface),
            placeholder: ink(p.outline),
            selection: ink(p.surface_variant),
            caret: ink(p.primary),
            disabled: ink(p.container_low),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{DARK, LIGHT};

    #[test]
    fn a_token_reaches_gpui_without_a_hex_drift() {
        // The point of this module is a *lossless* mapping: 0x9B2F00 must arrive
        // as (155, 47, 0) and nothing else.
        let rgba = fill(LIGHT.primary);
        assert_eq!(rgba.r, 0x9B as f32 / 255.0);
        assert_eq!(rgba.g, 0x2F as f32 / 255.0);
        assert_eq!(rgba.b, 0x00 as f32 / 255.0);
        assert_eq!(rgba.a, 1.0);
        let hsla = ink(LIGHT.primary);
        assert_eq!(hsla.a, 1.0);
        assert_eq!(alpha(LIGHT.primary, 0.5).a, 0.5);
    }

    #[test]
    fn alpha_clamps_rather_than_inventing_a_colour() {
        assert_eq!(alpha(LIGHT.primary, -1.0).a, 0.0);
        assert_eq!(alpha(LIGHT.primary, 9.0).a, 1.0);
    }

    #[test]
    fn the_dark_palette_is_not_the_light_one() {
        // A palette passed by mistake would silently re-skin the workbench.
        assert_ne!(ink(LIGHT.background), ink(DARK.background));
        assert_eq!(
            ink(palette_of(Theme::Dark).background),
            ink(DARK.background)
        );
        assert_eq!(
            ink(palette_of(Theme::Light).background),
            ink(LIGHT.background)
        );
    }

    #[test]
    fn each_button_variant_keeps_its_prototype_pairing() {
        let primary = button_colors(&LIGHT, ButtonKind::Primary);
        assert_eq!(primary.fill, ink(LIGHT.primary));
        assert_eq!(primary.hover, ink(LIGHT.primary_container));
        assert_eq!(primary.ink, ink(LIGHT.on_primary));
        assert_eq!(primary.border, None, "a filled primary carries no border");
        let outlined = button_colors(&LIGHT, ButtonKind::Outlined);
        assert_eq!(outlined.border, Some(ink(LIGHT.outline_variant)));
        let tonal = button_colors(&LIGHT, ButtonKind::Tonal(Tone::Success));
        assert_eq!(tonal.ink, ink(LIGHT.on_container(Tone::Success)));
        assert_eq!(tonal.fill, ink(LIGHT.success_container));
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
