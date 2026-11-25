//! Ivory Precision design tokens (docs/stitch_ 2/classveil_desktop_design_system.md).
//!
//! The prototype design system is a *token* document: a warm-ivory light palette
//! with burnt-orange primaries, a deep-cerulean technical secondary, semantic
//! status colours, a 4px spacing grid, soft-modular corner radii and a fixed
//! workbench geometry (44px toolbar / 216px sidebar / 280px inspector / 28px
//! status bar). This module is the single place those numbers enter the Rust
//! build: every widget in [`crate::widgets`] and every page in [`crate::pages`]
//! reads a token here instead of writing a literal, so the UI cannot drift from
//! the prototype file by accident.
//!
//! Two halves, deliberately:
//! * the **token tables** ([`Palette`], [`LIGHT`], [`DARK`], [`space`],
//!   [`radius`], [`layout`], [`text`], [`Tone`], [`tone_for_status`], …) are
//!   plain data with no egui type in their signature, so they are unit-testable
//!   on a headless host and can be asserted straight against the prototype
//!   hex values;
//! * the **mapping** ([`visuals`], [`apply`]) turns those tokens into
//!   `egui::Visuals` / `egui::Style`.
//!
//! Like [`crate::fonts`], this module is a *registered* exception to the crate
//! rule "only the shell renders with egui" (see the crate docs): it configures
//! a `Context`, it never creates a widget, reads a frame or touches `eframe`.
//! The boundary is guarded by a unit test.
//!
//! Typography: the prototype names Titillium Web / Plus Jakarta Sans / Spline
//! Sans Mono. Classveil ships no font binary and never downloads one, so the
//! bundled egui families stay in charge; what *is* honoured here is the token
//! scale (sizes, line heights) and the CJK fallback chain from
//! [`crate::fonts`], which is what makes the Chinese labels render.

use crate::state::Theme;

/// A colour as `0xRRGGBB`, the same notation the prototype uses.
pub type Rgb = u32;

/// One semantic role: a colour *triplet* rather than a bare hue, so a status
/// never travels without its readable foreground and container pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Burnt-orange workspace accent (active state, primary action).
    Primary,
    /// Deep cerulean technical reference (offsets, source-map links).
    Secondary,
    /// Blue technical detail (type parameters, ids).
    Tertiary,
    /// `Complete` / `Verified` / `Available`.
    Success,
    /// `Partial` / `Warnings` / `Cancelling`.
    Warning,
    /// `Failed` / `Fatal` / `Broken Reference`.
    Error,
    /// `Running` / `Queued` / informational.
    Info,
    /// No claim to make: neutral chrome.
    Neutral,
}

/// The full token set of one theme variant. Field names mirror the prototype
/// YAML keys so a diff against the design-system file is mechanical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub primary: Rgb,
    pub on_primary: Rgb,
    pub primary_container: Rgb,
    pub on_primary_container: Rgb,
    pub secondary: Rgb,
    pub on_secondary: Rgb,
    pub secondary_container: Rgb,
    pub on_secondary_container: Rgb,
    pub tertiary: Rgb,
    pub on_tertiary: Rgb,
    pub tertiary_container: Rgb,
    pub on_tertiary_container: Rgb,
    pub error: Rgb,
    pub on_error: Rgb,
    pub error_container: Rgb,
    pub on_error_container: Rgb,
    pub success: Rgb,
    pub on_success: Rgb,
    pub success_container: Rgb,
    pub on_success_container: Rgb,
    pub warning: Rgb,
    pub on_warning: Rgb,
    pub warning_container: Rgb,
    pub on_warning_container: Rgb,
    pub info: Rgb,
    pub on_info: Rgb,
    pub info_container: Rgb,
    pub on_info_container: Rgb,
    pub background: Rgb,
    pub on_background: Rgb,
    pub surface: Rgb,
    pub surface_dim: Rgb,
    pub surface_bright: Rgb,
    pub container_lowest: Rgb,
    pub container_low: Rgb,
    pub container: Rgb,
    pub container_high: Rgb,
    pub container_highest: Rgb,
    pub on_surface: Rgb,
    pub surface_variant: Rgb,
    pub on_surface_variant: Rgb,
    pub outline: Rgb,
    pub outline_variant: Rgb,
    pub inverse_surface: Rgb,
    pub inverse_on_surface: Rgb,
    pub inverse_primary: Rgb,
}

/// The light-first workbench palette, verbatim from the design system.
// The `0xRR_GG_BB` grouping is the design system's notation; a trailing digit
// group such as `_32` only *looks* like a mistyped literal suffix.
#[allow(clippy::mistyped_literal_suffixes)]
pub const LIGHT: Palette = Palette {
    primary: 0x9B_2F_00,
    on_primary: 0xFF_FF_FF,
    primary_container: 0xC2_41_0C,
    on_primary_container: 0xFF_EC_E7,
    secondary: 0x37_55_C3,
    on_secondary: 0xFF_FF_FF,
    secondary_container: 0xDD_E1_FF,
    on_secondary_container: 0x00_21_7A,
    tertiary: 0x00_51_AF,
    on_tertiary: 0xFF_FF_FF,
    tertiary_container: 0xD8_E2_FF,
    on_tertiary_container: 0x00_1A_41,
    error: 0xBA_1A_1A,
    on_error: 0xFF_FF_FF,
    error_container: 0xFF_DA_D6,
    on_error_container: 0x93_00_0A,
    success: 0x14_6C_32,
    on_success: 0xFF_FF_FF,
    success_container: 0xDC_FC_E7,
    on_success_container: 0x14_53_2D,
    warning: 0xB4_53_09,
    on_warning: 0xFF_FF_FF,
    warning_container: 0xFE_F3_C7,
    on_warning_container: 0x78_35_0F,
    info: 0x1D_4E_D8,
    on_info: 0xFF_FF_FF,
    info_container: 0xDB_EA_FE,
    on_info_container: 0x1E_3A_8A,
    background: 0xFB_F9_F6,
    on_background: 0x1B_1C_1A,
    surface: 0xFB_F9_F6,
    surface_dim: 0xDB_DA_D7,
    surface_bright: 0xFF_FF_FF,
    container_lowest: 0xFF_FF_FF,
    container_low: 0xF5_F3_F0,
    container: 0xEF_EE_EB,
    container_high: 0xEA_E8_E5,
    container_highest: 0xE4_E2_DF,
    on_surface: 0x1B_1C_1A,
    surface_variant: 0xFF_DB_D0,
    on_surface_variant: 0x59_41_3A,
    outline: 0x70_58_50,
    outline_variant: 0xD6_CF_CB,
    inverse_surface: 0x30_31_2F,
    inverse_on_surface: 0xF2_F0_ED,
    inverse_primary: 0xFF_B5_9D,
};

/// The dark variant, verbatim from the design system. `success` / `warning` /
/// `info` are declared once for both themes there, so they are repeated here
/// rather than re-tinted: a re-mixed status colour would be an invented value.
#[allow(clippy::mistyped_literal_suffixes)] // same `0xRR_GG_BB` grouping as LIGHT
pub const DARK: Palette = Palette {
    primary: 0xFF_B5_9D,
    on_primary: 0x5D_18_00,
    primary_container: 0xC2_41_0C,
    on_primary_container: 0xFF_EC_E7,
    secondary: 0xB8_C4_FF,
    on_secondary: 0x00_25_84,
    secondary_container: 0x17_3B_AB,
    on_secondary_container: 0xDD_E1_FF,
    tertiary: 0xAD_C6_FF,
    on_tertiary: 0x00_2E_69,
    tertiary_container: 0x00_44_94,
    on_tertiary_container: 0xD8_E2_FF,
    error: 0xFF_B4_AB,
    on_error: 0x69_00_05,
    error_container: 0x93_00_0A,
    on_error_container: 0xFF_DA_D6,
    success: 0x14_6C_32,
    on_success: 0xFF_FF_FF,
    success_container: 0xDC_FC_E7,
    on_success_container: 0x14_53_2D,
    warning: 0xB4_53_09,
    on_warning: 0xFF_FF_FF,
    warning_container: 0xFE_F3_C7,
    on_warning_container: 0x78_35_0F,
    info: 0x1D_4E_D8,
    on_info: 0xFF_FF_FF,
    info_container: 0xDB_EA_FE,
    on_info_container: 0x1E_3A_8A,
    background: 0x13_14_12,
    on_background: 0xE4_E2_DF,
    surface: 0x13_14_12,
    surface_dim: 0x13_14_12,
    surface_bright: 0x39_39_38,
    container_lowest: 0x0E_0E_0D,
    container_low: 0x1B_1C_1A,
    container: 0x1F_20_1E,
    container_high: 0x29_2A_28,
    container_highest: 0x34_35_33,
    on_surface: 0xE4_E2_DF,
    surface_variant: 0x59_41_3A,
    on_surface_variant: 0xE1_BF_B5,
    outline: 0xA8_8A_81,
    outline_variant: 0x3D_3A_37,
    inverse_surface: 0xE4_E2_DF,
    inverse_on_surface: 0x30_31_2F,
    inverse_primary: 0xAC_34_00,
};

/// Picks the palette of a session theme. Light is the product default: the
/// prototype is a "light-first engineering workbench".
#[must_use]
pub const fn palette(theme: Theme) -> &'static Palette {
    match theme {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    }
}

impl Palette {
    /// The accent colour of a role.
    #[must_use]
    pub const fn accent(&self, tone: Tone) -> Rgb {
        match tone {
            Tone::Primary => self.primary,
            Tone::Secondary => self.secondary,
            Tone::Tertiary => self.tertiary,
            Tone::Success => self.success,
            Tone::Warning => self.warning,
            Tone::Error => self.error,
            Tone::Info => self.info,
            Tone::Neutral => self.on_surface_variant,
        }
    }

    /// The filled background of a badge or metric for a role.
    #[must_use]
    pub const fn container(&self, tone: Tone) -> Rgb {
        match tone {
            Tone::Primary => self.primary_container,
            Tone::Secondary => self.secondary_container,
            Tone::Tertiary => self.tertiary_container,
            Tone::Success => self.success_container,
            Tone::Warning => self.warning_container,
            Tone::Error => self.error_container,
            Tone::Info => self.info_container,
            Tone::Neutral => self.container_high,
        }
    }

    /// The readable foreground of [`Palette::container`].
    #[must_use]
    pub const fn on_container(&self, tone: Tone) -> Rgb {
        match tone {
            Tone::Primary => self.on_primary_container,
            Tone::Secondary => self.on_secondary_container,
            Tone::Tertiary => self.on_tertiary_container,
            Tone::Success => self.on_success_container,
            Tone::Warning => self.on_warning_container,
            Tone::Error => self.on_error_container,
            Tone::Info => self.on_info_container,
            Tone::Neutral => self.on_surface_variant,
        }
    }
}

/// Lowercases a status label and drops separators, so the DTO's `Display`
/// text (`Broken Reference`), its `Debug` name (`BrokenReference`) and the
/// snake-case form stored in SQLite (`hash_mismatch`) all reach one table entry.
#[must_use]
pub fn normalize_status(status: &str) -> String {
    status
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .flat_map(char::to_lowercase)
        .collect()
}

/// Task / class / artifact lifecycle status → semantic role. The mapping is a
/// decision, so it lives here as pure data: an unknown status renders neutral
/// instead of borrowing a colour that would claim a state it is not in.
#[must_use]
pub fn tone_for_status(status: &str) -> Tone {
    match normalize_status(status).as_str() {
        "complete" | "completed" | "valid" | "verified" | "available" | "published" | "ready"
        | "registered" | "active" | "resolved" | "connected" | "ok" => Tone::Success,
        "completedwithwarnings"
        | "completewithwarnings"
        | "readywithwarnings"
        | "warnings"
        | "warning"
        | "partial"
        | "cancelling"
        | "pending"
        | "staging"
        | "validating"
        | "publishing"
        | "deleting"
        | "changed"
        | "suppressed"
        | "rolledback" => Tone::Warning,
        "failed" | "fatal" | "error" | "cancelled" | "broken" | "brokenreference" | "corrupted"
        | "interrupted" | "resourcelimited" | "rejected" | "invalid" | "unavailable"
        | "deleted" | "missing" | "sizemismatch" | "hashmismatch" | "formatmismatch"
        | "unreadable" => Tone::Error,
        "running" | "queued" | "dispatching" | "created" | "inspecting" | "scanning"
        | "ingesting" | "inprogress" => Tone::Info,
        "unsupported" => Tone::Tertiary,
        _ => Tone::Neutral,
    }
}

/// Diagnostic severity → semantic role. Trace and unknown severities stay
/// neutral; nothing is silently down-coloured to `info`.
#[must_use]
pub fn tone_for_severity(severity: &str) -> Tone {
    match normalize_status(severity).as_str() {
        "fatal" | "error" => Tone::Error,
        "warning" => Tone::Warning,
        "uncertain" => Tone::Tertiary,
        "info" => Tone::Info,
        _ => Tone::Neutral,
    }
}

/// The Java token colours, derived from palette roles only — the design system
/// reserves the semantic status colours for task/diagnostic state, so syntax
/// never borrows `success` / `warning` / `error`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Syntax {
    pub keyword: Rgb,
    pub r#type: Rgb,
    pub annotation: Rgb,
    pub literal: Rgb,
    pub number: Rgb,
    pub comment: Rgb,
}

impl Palette {
    /// The syntax palette for this theme variant.
    #[must_use]
    pub const fn syntax(&self) -> Syntax {
        Syntax {
            keyword: self.secondary,
            r#type: self.tertiary,
            annotation: self.primary_container,
            literal: self.primary,
            number: self.on_surface_variant,
            comment: self.outline,
        }
    }
}

/// Corner radii — "Soft Modular Workbench".
pub mod radius {
    /// Inline status badges and code tokens (`4px`).
    pub const SM: f32 = 4.0;
    /// Buttons, tabs, inputs (`6px`).
    pub const DEFAULT: f32 = 6.0;
    /// Cards and workspace panels (`8px`).
    pub const MD: f32 = 8.0;
    /// Floating surfaces (`12px`).
    pub const LG: f32 = 12.0;
}

/// The 4px base grid — "Compact Engineering".
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    /// A full page margin / section gap.
    pub const SECTION: f32 = 24.0;
}

/// The single-window workbench geometry.
pub mod layout {
    /// Main toolbar height.
    pub const TOOLBAR: f32 = 44.0;
    /// Navigation sidebar width.
    pub const SIDEBAR: f32 = 216.0;
    /// Right inspector width.
    pub const INSPECTOR: f32 = 280.0;
    /// Source Tree column inside the viewer.
    pub const SOURCE_TREE: f32 = 240.0;
    /// Status bar height.
    pub const STATUS: f32 = 28.0;
    /// Collapsed bottom panel height (tabs only).
    pub const PANEL_BAR: f32 = 34.0;
    /// Expanded bottom panel height.
    pub const PANEL: f32 = 190.0;
    /// One toolbar/sidebar icon box.
    pub const ICON: f32 = 16.0;
    /// Minimum window size the layout is verified against.
    pub const MIN_WIDTH: f32 = 720.0;
    pub const MIN_HEIGHT: f32 = 420.0;
}

/// The type scale, in points, from the prototype's `typography` block.
pub mod text {
    pub const DISPLAY_LG: f32 = 36.0;
    pub const HEADLINE_LG: f32 = 24.0;
    pub const HEADLINE_MD: f32 = 18.0;
    pub const TITLE_MD: f32 = 15.0;
    pub const TITLE_SM: f32 = 13.0;
    pub const BODY_MD: f32 = 13.0;
    pub const BODY_SM: f32 = 12.0;
    pub const LABEL_LG: f32 = 13.0;
    pub const LABEL_MD: f32 = 12.0;
    pub const LABEL_SM: f32 = 11.0;
    pub const MONO_MD: f32 = 13.0;
    pub const MONO_SM: f32 = 11.0;
}

// --- egui mapping ----------------------------------------------------------

/// Converts a token into an opaque egui colour.
#[must_use]
pub fn color(rgb: Rgb) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
    )
}

/// The 1px hairline that carries all hierarchy in this system.
#[must_use]
pub fn hairline(p: &Palette) -> egui::Stroke {
    egui::Stroke::new(1.0_f32, color(p.outline_variant))
}

/// Builds the prototype's `Visuals` for one palette.
///
/// Hierarchy comes from tonal layers plus hairlines, so shadows stay at zero
/// everywhere except floating surfaces (the prototype reserves ambient shadow
/// for popups, menus and modals).
#[must_use]
pub fn visuals(p: &Palette, dark: bool) -> egui::Visuals {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.dark_mode = dark;
    visuals.override_text_color = Some(color(p.on_surface));
    visuals.panel_fill = color(p.container_low);
    visuals.window_fill = color(p.container_lowest);
    visuals.window_stroke = hairline(p);
    visuals.faint_bg_color = color(p.container_high);
    visuals.extreme_bg_color = color(p.container_lowest);
    visuals.text_edit_bg_color = Some(color(p.container_lowest));
    visuals.code_bg_color = color(p.container_low);
    visuals.hyperlink_color = color(p.secondary);
    visuals.warn_fg_color = color(p.warning);
    visuals.error_fg_color = color(p.error);
    visuals.window_corner_radius = egui::CornerRadius::from(radius::MD as u8);
    visuals.menu_corner_radius = egui::CornerRadius::from(radius::DEFAULT as u8);
    // egui measures blur/spread in integer device pixels; the prototype's
    // `shadow-md` / `shadow-lg` ambient levels map onto its 4px / 8px blur.
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 4],
        blur: 16,
        spread: 0,
        color: egui::Color32::from_black_alpha(20),
    };
    visuals.popup_shadow = egui::epaint::Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: egui::Color32::from_black_alpha(20),
    };
    visuals.striped = false;
    visuals.button_frame = true;
    visuals.collapsing_header_frame = false;
    visuals.slider_trailing_fill = true;
    visuals.window_highlight_topmost = false;

    let state = |bg_fill: Rgb, weak: Rgb, stroke: Rgb, corner: f32| egui::style::WidgetVisuals {
        bg_fill: color(bg_fill),
        weak_bg_fill: color(weak),
        bg_stroke: egui::Stroke::new(1.0_f32, color(stroke)),
        fg_stroke: egui::Stroke::new(1.0_f32, color(p.on_surface)),
        corner_radius: egui::CornerRadius::from(corner as u8),
        expansion: 0.0,
    };
    visuals.widgets.noninteractive = state(
        p.container_lowest,
        p.container_low,
        p.outline_variant,
        radius::SM,
    );
    visuals.widgets.inactive = state(
        p.container_lowest,
        p.container_lowest,
        p.outline_variant,
        radius::DEFAULT,
    );
    visuals.widgets.hovered = state(p.container, p.container_low, p.outline, radius::DEFAULT);
    visuals.widgets.active = state(p.container_high, p.container, p.primary, radius::DEFAULT);
    visuals.widgets.open = state(p.container, p.container, p.outline, radius::DEFAULT);
    visuals.selection.bg_fill = color(p.surface_variant);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, color(p.primary));
    visuals
}

/// Applies the design system to a context: visuals, type scale, spacing, radii
/// and the 100ms state-change animation the motion block specifies.
pub fn apply(ctx: &egui::Context, theme: Theme) {
    let p = palette(theme);
    let mut style = (*ctx.style()).clone();
    style.visuals = visuals(p, theme == Theme::Dark);
    style.spacing.item_spacing = egui::vec2(space::SM, space::XS);
    style.spacing.button_padding = egui::vec2(space::MD, space::XS);
    style.spacing.slider_width = 120.0;
    style.spacing.icon_width = layout::ICON;
    style.spacing.icon_width_inner = layout::ICON - 6.0;
    style.spacing.icon_spacing = space::XS;
    style.spacing.menu_margin = space::SM.into();
    style.spacing.combo_width = 120.0;
    style.spacing.indent = space::LG;
    style.spacing.window_margin = space::MD.into();
    style.text_styles = [
        (
            egui::TextStyle::Small,
            egui::FontId::proportional(text::LABEL_SM),
        ),
        (
            egui::TextStyle::Body,
            egui::FontId::proportional(text::BODY_MD),
        ),
        (
            egui::TextStyle::Button,
            egui::FontId::proportional(text::LABEL_LG),
        ),
        (
            egui::TextStyle::Heading,
            egui::FontId::proportional(text::HEADLINE_MD),
        ),
        (
            egui::TextStyle::Monospace,
            egui::FontId::monospace(text::MONO_MD),
        ),
    ]
    .into();
    style.animation_time = 0.1;
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_egui_surface_stays_confined_to_the_token_mapping() {
        // Second registered exception after fonts.rs: configuring a Context is
        // allowed, building a widget or driving a frame is not.
        let source = include_str!("style.rs");
        let code = source
            .split("#[cfg(test)]")
            .next()
            .expect("the module body precedes its tests")
            .lines()
            // Comments may *name* the forbidden API (this module explains why it
            // avoids it); only real code is counted against the boundary.
            .map(|line| line.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        for forbidden in [
            "eframe",
            "CentralPanel",
            "TopBottomPanel",
            "SidePanel",
            ".button(",
            ".label(",
            "fn update",
            "Ui::new",
            ".show(",
        ] {
            assert!(
                !code.contains(forbidden),
                "style.rs must not use {forbidden}"
            );
        }
    }

    #[test]
    fn light_tokens_match_the_design_system() {
        // Every hex is copied from classveil_desktop_design_system.md; a typo
        // here would silently re-skin the whole workbench.
        assert_eq!(LIGHT.primary, 0x9B_2F_00);
        assert_eq!(LIGHT.primary_container, 0xC2_41_0C);
        assert_eq!(LIGHT.secondary, 0x37_55_C3);
        assert_eq!(LIGHT.tertiary, 0x00_51_AF);
        assert_eq!(LIGHT.background, 0xFB_F9_F6);
        assert_eq!(LIGHT.container_low, 0xF5_F3_F0);
        assert_eq!(LIGHT.container, 0xEF_EE_EB);
        assert_eq!(LIGHT.container_highest, 0xE4_E2_DF);
        assert_eq!(LIGHT.outline, 0x70_58_50);
        assert_eq!(LIGHT.outline_variant, 0xD6_CF_CB);
        assert_eq!(DARK.primary, 0xFF_B5_9D);
        assert_eq!(DARK.background, 0x13_14_12);
        assert_eq!(DARK.container_lowest, 0x0E_0E_0D);
        assert_eq!(DARK.outline_variant, 0x3D_3A_37);
    }

    #[test]
    fn status_colors_are_shared_by_both_themes() {
        // The design system declares `success` / `warning` / `info` once at the
        // top level, so a Completed badge is the same green in either theme.
        // `error` is the exception: it is re-tinted per theme and must stay so.
        for tone in [Tone::Success, Tone::Warning, Tone::Info] {
            assert_eq!(LIGHT.container(tone), DARK.container(tone));
            assert_eq!(LIGHT.on_container(tone), DARK.on_container(tone));
        }
        assert_ne!(LIGHT.error_container, DARK.error_container);
    }

    #[test]
    fn every_role_pairs_a_container_with_a_distinct_foreground() {
        for (name, p) in [("light", &LIGHT), ("dark", &DARK)] {
            for tone in [
                Tone::Primary,
                Tone::Secondary,
                Tone::Tertiary,
                Tone::Success,
                Tone::Warning,
                Tone::Error,
                Tone::Info,
                Tone::Neutral,
            ] {
                assert_ne!(
                    p.container(tone),
                    p.on_container(tone),
                    "{name}/{tone:?}: badge text would be invisible"
                );
                assert_ne!(
                    p.accent(tone),
                    p.container(tone),
                    "{name}/{tone:?}: flat badge"
                );
            }
        }
    }

    #[test]
    fn the_tonal_stack_is_ordered() {
        // Hierarchy is carried by tonal steps, and the two themes lift in
        // opposite directions: ivory darkens as it rises, charcoal brightens.
        let steps = |p: &Palette| {
            [
                p.container_lowest,
                p.container_low,
                p.container,
                p.container_high,
                p.container_highest,
            ]
        };
        let light = steps(&LIGHT);
        let dark = steps(&DARK);
        assert!(
            light.windows(2).all(|w| w[0] > w[1]),
            "light tonal ladder out of order: {light:06X?}"
        );
        assert!(
            dark.windows(2).all(|w| w[0] < w[1]),
            "dark tonal ladder out of order: {dark:06X?}"
        );
    }

    #[test]
    fn the_four_recovery_buckets_never_share_a_colour() {
        let tones = [
            tone_for_status("Complete"),
            tone_for_status("Partial"),
            tone_for_status("Unsupported"),
            tone_for_status("Failed"),
        ];
        for (i, a) in tones.iter().enumerate() {
            for b in tones.iter().skip(i + 1) {
                assert_ne!(a, b, "recovery states collapsed: {a:?} == {b:?}");
            }
        }
    }

    #[test]
    fn known_statuses_take_their_documented_role_and_unknown_stay_neutral() {
        assert_eq!(tone_for_status("Completed"), Tone::Success);
        assert_eq!(tone_for_status("CompletedWithWarnings"), Tone::Warning);
        assert_eq!(tone_for_status("Partial"), Tone::Warning);
        assert_eq!(tone_for_status("Cancelling"), Tone::Warning);
        assert_eq!(tone_for_status("Failed"), Tone::Error);
        assert_eq!(tone_for_status("Cancelled"), Tone::Error);
        assert_eq!(tone_for_status("Corrupted"), Tone::Error);
        assert_eq!(tone_for_status("Running"), Tone::Info);
        assert_eq!(tone_for_status("Queued"), Tone::Info);
        // Spelling variants from DTO Debug output and stored text agree.
        assert_eq!(
            tone_for_status("Broken Reference"),
            tone_for_status("BrokenReference")
        );
        assert_eq!(tone_for_status("hash_mismatch"), Tone::Error);
        // An unlisted status borrows no claim.
        assert_eq!(tone_for_status("SomethingNew"), Tone::Neutral);
        assert_eq!(tone_for_status("Skipped"), Tone::Neutral);
        assert_eq!(tone_for_severity("Fatal"), Tone::Error);
        assert_eq!(tone_for_severity("Trace"), Tone::Neutral);
        assert_eq!(tone_for_severity("uncertain"), Tone::Tertiary);
    }

    #[test]
    fn syntax_colors_never_borrow_the_semantic_status_roles() {
        for p in [&LIGHT, &DARK] {
            let syntax = p.syntax();
            let reserved = [
                p.success,
                p.warning,
                p.error,
                p.info,
                p.success_container,
                p.warning_container,
                p.error_container,
            ];
            for used in [
                syntax.keyword,
                syntax.r#type,
                syntax.annotation,
                syntax.literal,
                syntax.comment,
            ] {
                assert!(!reserved.contains(&used), "a code token claims a status");
            }
        }
    }

    #[test]
    fn theme_selects_the_matching_palette() {
        assert_eq!(palette(Theme::Light), &LIGHT);
        assert_eq!(palette(Theme::Dark), &DARK);
        assert_eq!(color(0x9B_2F_00), egui::Color32::from_rgb(0x9B, 0x2F, 0x00));
    }

    #[test]
    fn visuals_reproduce_the_prototype_layers() {
        let p = palette(Theme::Light);
        let v = visuals(p, false);
        assert!(!v.dark_mode);
        assert_eq!(v.panel_fill, color(p.container_low));
        assert_eq!(v.window_fill, color(p.container_lowest));
        assert_eq!(v.selection.bg_fill, color(p.surface_variant));
        assert_eq!(v.error_fg_color, color(p.error));
        assert_eq!(
            v.widgets.inactive.corner_radius,
            egui::CornerRadius::from(6)
        );
        // The ambient shadow is reserved for floating surfaces only.
        assert_eq!(v.window_shadow.spread, 0);
        assert!(v.popup_shadow.blur > 0);
        let dark = visuals(palette(Theme::Dark), true);
        assert!(dark.dark_mode);
        assert_eq!(dark.panel_fill, color(DARK.container_low));
    }

    #[test]
    fn apply_installs_the_scale_without_touching_the_font_chain() {
        let ctx = egui::Context::default();
        let before = ctx
            .style()
            .text_styles
            .get(&egui::TextStyle::Body)
            .cloned()
            .expect("egui ships a body style");
        apply(&ctx, Theme::Light);
        let after = ctx.style();
        assert_eq!(
            after.text_styles[&egui::TextStyle::Body].size,
            text::BODY_MD
        );
        assert_eq!(
            after.text_styles[&egui::TextStyle::Heading].size,
            text::HEADLINE_MD
        );
        assert_eq!(
            after.text_styles[&egui::TextStyle::Monospace].size,
            text::MONO_MD
        );
        assert_eq!(after.spacing.item_spacing.y, space::XS);
        assert_eq!(after.animation_time, 0.1);
        assert_eq!(after.visuals.panel_fill, color(LIGHT.container_low));
        // Bundled families stay in charge; only the size changed here.
        assert_eq!(
            before.family,
            after.text_styles[&egui::TextStyle::Body].family
        );
        // Both variants are applicable on a headless context.
        apply(&ctx, Theme::Dark);
        assert!(ctx.style().visuals.dark_mode);
    }

    #[test]
    fn the_grid_and_geometry_are_the_prototype_constants() {
        assert_eq!(space::XS, 4.0);
        assert_eq!(space::XL, 24.0);
        assert_eq!(radius::MD, 8.0);
        assert_eq!(layout::TOOLBAR, 44.0);
        assert_eq!(layout::SIDEBAR, 216.0);
        assert_eq!(layout::INSPECTOR, 280.0);
        assert_eq!(layout::STATUS, 28.0);
    }
}
