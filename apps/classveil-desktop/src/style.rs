//! VS Code design tokens (Default Dark+ / Default Light+).
//!
//! The workbench used to be skinned by an "Ivory Precision" prototype document
//! that no longer exists in the repository; its tokens are now replaced by the
//! ones Visual Studio Code ships, because that is the look the product targets.
//! This module stays the *single* place those numbers enter the Rust build: every
//! widget in [`crate::widgets`] and every page in [`crate::pages`] reads a token
//! here instead of writing a literal, so the UI cannot drift from the theme by
//! accident.
//!
//! Provenance, stated per value so a future diff is mechanical rather than
//! archaeological:
//! * ★ — verbatim from an official VS Code theme JSON
//!   (`extensions/theme-defaults/themes/{dark_plus,dark_vs,dark_modern,
//!   light_plus,light_vs,light_modern}.json`).
//! * ☆ — a Default Dark+ / Default Light+ workbench colour that lives in VS
//!   Code's per-theme-type defaults rather than in those JSONs (noted inline).
//!
//! Changing the whole skin to, say, Dark Modern means editing *this table only*.
//!
//! Two halves, deliberately:
//! * the **token tables** ([`Palette`], [`LIGHT`], [`DARK`], [`space`],
//!   [`radius`], [`layout`], [`text`], [`Tone`], [`tone_for_status`], …) are
//!   plain data with no UI-framework type in their signature, so they are
//!   unit-testable on a headless host and can be asserted straight against the
//!   theme values above.
//!
//! The **mapping** half (`color` / `hairline` / `visuals` / `apply`) left with
//! the egui backend: gpui has no global `Visuals` or `Style` to install, so a
//! token is applied per element. That conversion lives in
//! [`crate::widgets::theme`], which belongs to the render surface; this module is
//! framework-free by construction rather than by registered exception, and a unit
//! test guards that no framework type can even be named here.
//!
//! Typography: VS Code's workbench renders in the platform UI face at 13pt and
//! its editor at 12pt monospace. Classveil ships no font binary and never
//! downloads one, so the platform faces gpui registers stay in charge; what *is*
//! honoured here is the token scale (sizes, line heights) and the CJK fallback
//! chain from [`crate::fonts`], which is what makes the Chinese labels render.

use crate::state::Theme;

/// A colour as `0xRRGGBB`, the same notation the VS Code theme JSONs use.
pub type Rgb = u32;

/// One semantic role: the status colour a diagnostic or lifecycle state earns.
/// VS Code carries status as *ink and icon*, never as a filled pill, so a role
/// resolves to exactly one colour plus the surface it must stay readable on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// VS Code accent blue — the active state, the primary action.
    Primary,
    /// VS Code keyword blue — a technical reference (offsets, source links).
    Secondary,
    /// VS Code constant blue — a technical detail (type parameters, ids).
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

/// The Java token colours, verbatim from the theme's `tokenColors` rules.
///
/// The set is bounded by what [`crate::highlight`] can actually emit: VS Code
/// distinguishes control-flow keywords (`#C586C0`) and function names
/// (`#DCDCAA`) from plain keywords, but `TokenKind` has no such class, so those
/// finer scopes are deliberately *not* modelled rather than approximated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Syntax {
    /// `keyword` / `storage` ★
    pub keyword: Rgb,
    /// `entity.name.type`, also the `storage.type.*.java` group ★
    pub r#type: Rgb,
    /// `storage.type.annotation.java` shares the type scope group ★
    pub annotation: Rgb,
    /// `string` ★
    pub literal: Rgb,
    /// `constant.numeric` ★
    pub number: Rgb,
    /// `comment` ★
    pub comment: Rgb,
}

/// The explorer/outline symbol colours: VS Code's `symbolIcon.*Foreground` family.
///
/// These are a separate table from [`Syntax`] on purpose. A structure list is not
/// a code editor: an Eclipse or VS Code outline colours a row by *what the symbol
/// is*, never by the tokens that spell its declaration. Reusing the syntax table
/// would paint `public String greet(String who)` the way the editor paints that
/// very line, and the tree would stop reading as an outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symbols {
    /// `symbolIcon.classForeground` — a type. Shares the theme's type ink, because
    /// a class name means the same thing in either surface.
    pub r#type: Rgb,
    /// `symbolIcon.fieldForeground` / `propertyForeground` — a field or constant.
    pub field: Rgb,
    /// `symbolIcon.methodForeground` / `functionForeground` — a method or ctor.
    pub method: Rgb,
}

/// The full token set of one theme variant. Field names mirror the VS Code
/// colour ids' own vocabulary (`editor`, `sideBar`, `activityBar`, `tab`,
/// `list`, `statusBar`, …) so a diff against a theme JSON is mechanical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    // --- surfaces: the workbench's six floors ---
    /// `editor.background` — the source pane, and the window's base.
    pub editor: Rgb,
    /// `panel.background` — the bottom panel.
    pub panel: Rgb,
    /// `sideBar.background` — the explorer column.
    pub side_bar: Rgb,
    /// `activityBar.background` — the icon rail.
    pub activity_bar: Rgb,
    /// `titleBar.activeBackground` — the title/toolbar strip.
    pub title_bar: Rgb,
    /// `statusBar.background` — the status rail.
    pub status_bar: Rgb,
    // --- editor tabs ---
    /// `editorGroupHeader.tabsBackground` — the strip behind the tabs.
    pub tab_bar: Rgb,
    /// `tab.activeBackground` — the focused tab (VS Code makes it the editor
    /// floor, which is the whole trick: the tab *is* the document).
    pub tab_active: Rgb,
    /// `tab.inactiveBackground` — every other tab.
    pub tab_inactive: Rgb,
    /// `tab.activeBorderTop` — the 1px accent line over the focused tab.
    pub tab_accent: Rgb,
    // --- text ---
    /// `foreground` — default UI ink.
    pub foreground: Rgb,
    /// `descriptionForeground` / `sideBarTitle.foreground` — secondary ink.
    pub description: Rgb,
    /// inactive/unavailable ink.
    pub disabled: Rgb,
    /// `statusBar.foreground` — ink on [`Palette::status_bar`].
    pub status_ink: Rgb,
    /// `activityBar.foreground` — icon ink on the rail.
    pub activity_ink: Rgb,
    /// `activityBar.inactiveForeground` — unselected icon ink on the rail.
    pub activity_ink_idle: Rgb,
    // --- interaction ---
    /// `textLink.foreground`-class accent: selection chrome, active markers.
    pub accent: Rgb,
    /// `focusBorder` — the ring a focused control earns.
    pub focus: Rgb,
    /// `button.background` — the primary action's fill.
    pub button: Rgb,
    /// `button.hoverBackground`.
    pub button_hover: Rgb,
    /// `badge.background` — a count, never a status claim.
    pub badge: Rgb,
    /// `badge.foreground`.
    pub badge_ink: Rgb,
    // --- state surfaces ---
    /// `panel.border` / `input.border` — a control's resting outline.
    pub border: Rgb,
    /// `widget.border` / `tab.border` — the 1px hairline between two floors.
    pub divider: Rgb,
    /// `list.hoverBackground`.
    pub list_hover: Rgb,
    /// `list.activeSelectionBackground`.
    pub list_active: Rgb,
    /// `list.activeSelectionForeground` — ink that survives [`Palette::list_active`].
    pub list_active_ink: Rgb,
    /// `editor.selectionBackground` — the text selection band.
    pub selection: Rgb,
    /// `editor.findMatchBackground` — the current find hit.
    pub find_match: Rgb,
    /// `editor.lineHighlightBackground` — the line a locate landed on.
    pub line_highlight: Rgb,
    // --- editor gutters ---
    /// `editorLineNumber.foreground`.
    pub gutter: Rgb,
    /// `editorLineNumber.activeForeground`.
    pub gutter_active: Rgb,
    // --- semantic roles ---
    /// `editorError.foreground`.
    pub error: Rgb,
    /// `editorWarning.foreground`.
    pub warning: Rgb,
    /// `editorInfo.foreground`.
    pub info: Rgb,
    /// `editorGutter.addedBackground` — the theme's only real "passed" green.
    pub success: Rgb,
    /// VS Code keyword blue, used for secondary technical references.
    pub secondary: Rgb,
    /// VS Code constant blue, used for a still-uncertain claim.
    pub tertiary: Rgb,
    /// The code-token table for this variant.
    pub syntax: Syntax,
    /// The symbol table the explorer's outline rows are painted from.
    pub symbols: Symbols,
}

/// The Dark+ workbench palette.
// The `0xRR_GG_BB` grouping is the theme JSON's own notation; a trailing digit
// group such as `_32` only *looks* like a mistyped literal suffix.
#[allow(clippy::mistyped_literal_suffixes)]
pub const DARK: Palette = Palette {
    // surfaces
    editor: 0x1E_1E_1E,       // ★ editor.background (dark_vs)
    panel: 0x18_18_18,        // ★ panel.background (dark_modern)
    side_bar: 0x25_25_26,     // ★ menu.background / sideBar floor (dark_vs)
    activity_bar: 0x33_33_33, // ☆ Dark+ activityBar.background
    title_bar: 0x3C_3C_3C,    // ☆ Dark+ titleBar (★ inactive #323233, dark_vs)
    status_bar: 0x00_7A_CC,   // ☆ Dark+ statusBar (★ same value as activityBarBadge)
    // tabs
    tab_bar: 0x25_25_26,      // ☆ Dark+ editorGroupHeader.tabsBackground
    tab_active: 0x1E_1E_1E,   // ☆ tab.activeBackground inherits editor.background
    tab_inactive: 0x2D_2D_2D, // ☆ tab.inactiveBackground
    tab_accent: 0x00_7A_CC,   // ☆ tab.activeBorderTop (Dark+ accent blue)
    // text
    foreground: 0xCC_CC_CC,        // ★ foreground
    description: 0x9D_9D_9D,       // ★ descriptionForeground
    disabled: 0x86_86_86,          // ★ activityBar.inactiveForeground
    status_ink: 0xFF_FF_FF,        // ★ statusBar.foreground class
    activity_ink: 0xFF_FF_FF,      // ☆ Dark+ activityBar.foreground
    activity_ink_idle: 0x85_85_85, // ☆ Dark+ inactive icon
    // interaction
    accent: 0x00_7A_CC,       // ☆ Dark+ accent
    focus: 0x00_78_D4,        // ★ focusBorder (dark_modern)
    button: 0x0E_63_9C,       // ☆ Dark+ button.background
    button_hover: 0x11_77_BB, // ☆ Dark+ button.hoverBackground
    badge: 0x61_61_61,        // ★ badge.background (dark_modern)
    badge_ink: 0xF8_F8_F8,    // ★ badge.foreground (dark_modern)
    // state surfaces
    border: 0x45_45_45,          // ★ menu.border (dark_vs)
    divider: 0x30_30_31,         // ★ widget.border (dark_vs)
    list_hover: 0x2A_2D_2E,      // ☆ dark list.hoverBackground
    list_active: 0x09_47_71,     // ☆ dark list.activeSelectionBackground
    list_active_ink: 0xFF_FF_FF, // ★ list.activeSelectionForeground class
    selection: 0x26_4F_78,       // ☆ dark editor.selectionBackground
    find_match: 0x51_5C_6A,      // ☆ dark editor.findMatchBackground
    line_highlight: 0x2A_2D_2E,  // ★ editor.lineHighlightBackground (dark_plus)
    // gutters
    gutter: 0x85_85_85,        // ☆ dark editorLineNumber.foreground
    gutter_active: 0xC6_C6_C6, // ☆ dark editorLineNumber.activeForeground
    // semantic roles
    error: 0xF4_87_71,     // ☆ dark editorError.foreground
    warning: 0xCC_A7_00,   // ☆ dark editorWarning.foreground
    info: 0x37_94_FF,      // ☆ dark editorInfo.foreground
    success: 0x2E_A0_43,   // ★ editorGutter.addedBackground
    secondary: 0x56_9C_D6, // ★ keyword
    tertiary: 0x4F_C1_FF,  // ★ constants/enums (dark_plus)
    syntax: Syntax {
        keyword: 0x56_9C_D6,
        r#type: 0x4E_C9_B0,
        annotation: 0x4E_C9_B0,
        literal: 0xCE_91_78,
        number: 0xB5_CE_A8,
        comment: 0x6A_99_55,
    },
    symbols: Symbols {
        r#type: 0x4E_C9_B0, // ★ entity.name.type (dark_plus), the theme's type teal
        field: 0x9C_DC_FE,  // ★ variable/property ink (dark_plus)
        method: 0xDC_DC_AA, // ★ entity.name.function (dark_plus)
    },
};

/// The Light+ workbench palette. The two floors VS Code keeps in both variants —
/// the blue status rail and the dark activity strip — are what make a light
/// window still read as VS Code.
#[allow(clippy::mistyped_literal_suffixes)] // same `0xRR_GG_BB` grouping as DARK
pub const LIGHT: Palette = Palette {
    // surfaces
    editor: 0xFF_FF_FF,       // ★ editor.background (light_vs)
    panel: 0xF8_F8_F8,        // ★ panel.background (light_modern)
    side_bar: 0xF8_F8_F8,     // ★ sideBar.background (light_modern)
    activity_bar: 0x2C_2C_2C, // ★ light theme's activity strip (dark_vs counterpart
    //                                `modernActivityBar.border: #2C2C2C`)
    title_bar: 0xF8_F8_F8,  // ★ titleBar.activeBackground (light_modern)
    status_bar: 0x00_7A_CC, // ☆ Light+ statusBar.background — the blue rail
    // tabs
    tab_bar: 0xF3_F3_F3,      // ☆ Light+ editorGroupHeader.tabsBackground
    tab_active: 0xFF_FF_FF,   // ★ tab.activeBackground (light_modern)
    tab_inactive: 0xF8_F8_F8, // ★ tab.inactiveBackground (light_modern)
    tab_accent: 0x00_5F_B8,   // ★ tab.activeBorderTop (light_modern)
    // text
    foreground: 0x3B_3B_3B,        // ★ foreground (light_modern)
    description: 0x6F_6F_6F,       // ★ sideBarTitle.foreground (light_vs)
    disabled: 0x8B_94_9E,          // ★ titleBar.inactiveForeground (light_modern)
    status_ink: 0xFF_FF_FF,        // ☆ Light+ statusBar.foreground
    activity_ink: 0xFF_FF_FF,      // ☆ icon ink on the dark strip
    activity_ink_idle: 0xBA_BA_BA, // ☆ unselected icon ink on the dark strip
    // interaction
    accent: 0x00_5F_B8,       // ★ textLink.foreground (light_modern)
    focus: 0x00_5F_B8,        // ★ focusBorder (light_modern)
    button: 0x00_5F_B8,       // ★ button.background (light_modern)
    button_hover: 0x02_58_A8, // ★ button.hoverBackground (light_modern)
    badge: 0xCC_CC_CC,        // ★ badge.background (light_modern)
    badge_ink: 0x3B_3B_3B,    // ★ badge.foreground (light_modern)
    // state surfaces
    border: 0xCE_CE_CE,          // ★ input.border (light_modern)
    divider: 0xE5_E5_E5,         // ★ tab.border (light_modern)
    list_hover: 0xF2_F2_F2,      // ★ list.hoverBackground (light_modern)
    list_active: 0xE8_E8_E8,     // ★ list.activeSelectionBackground (light_modern)
    list_active_ink: 0x00_00_00, // ★ list.activeSelectionForeground (light_modern)
    selection: 0xAD_D6_FF,       // ★ editor.selectionHighlightBackground (light_vs, opaque)
    find_match: 0xBB_80_09,      // ★ peekViewEditor.matchHighlightBackground (light_modern)
    line_highlight: 0xF7_F7_F7,  // ★ editor.lineHighlightBackground (light_vs)
    // gutters
    gutter: 0x6E_76_81,        // ★ editorLineNumber.foreground (light_modern)
    gutter_active: 0x17_11_84, // ★ editorLineNumber.activeForeground (light_modern)
    // semantic roles
    error: 0xCD_31_31,     // ★ invalid foreground (light_vs)
    warning: 0xBB_80_09,   // ★ match-highlight amber (light_modern)
    info: 0x1A_85_FF,      // ☆ light editorInfo.foreground
    success: 0x2E_A0_43,   // ★ editorGutter.addedBackground (light_modern)
    secondary: 0x00_00_FF, // ★ keyword (light_vs)
    tertiary: 0x00_70_C1,  // ★ constants/enums (light_plus)
    syntax: Syntax {
        keyword: 0x00_00_FF,
        r#type: 0x26_7F_99,
        annotation: 0x26_7F_99,
        literal: 0xA3_15_15,
        number: 0x09_86_58,
        comment: 0x00_80_00,
    },
    symbols: Symbols {
        r#type: 0x26_7F_99, // ★ entity.name.type (light_plus)
        field: 0x00_10_80,  // ★ variable/property ink (light_plus)
        method: 0x79_5E_26, // ★ entity.name.function (light_plus)
    },
};

/// Picks the palette of a session theme. Dark is the product default: VS Code
/// opens in Dark+ on a machine with no theme preference set.
#[must_use]
pub const fn palette(theme: Theme) -> &'static Palette {
    match theme {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    }
}

impl Palette {
    /// The status colour of a role — the ink and the icon, the only two places
    /// VS Code puts a status. `Neutral` borrows no colour at all.
    #[must_use]
    pub const fn status(&self, tone: Tone) -> Rgb {
        match tone {
            Tone::Primary => self.accent,
            Tone::Secondary => self.secondary,
            Tone::Tertiary => self.tertiary,
            Tone::Success => self.success,
            Tone::Warning => self.warning,
            Tone::Error => self.error,
            Tone::Info => self.info,
            Tone::Neutral => self.description,
        }
    }

    /// The `(fill, ink)` pair of a count badge — `badge.background` over
    /// `badge.foreground`.
    ///
    /// This replaces the Material `container()/on_container()` derivation, which
    /// produced a tinted box per role. VS Code gives the whole workbench one grey
    /// badge, because a count is a quantity and not a status (§14.1).
    #[must_use]
    pub const fn count_badge(&self) -> (Rgb, Rgb) {
        (self.badge, self.badge_ink)
    }
}

/// Lowercases a status label and drops separators, so the DTO's `Display`
/// text (`Broken Reference`), its `Debug` name (`BrokenReference`) and the
/// snake-case form the DTO stores (`hash_mismatch`) all reach one table entry.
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

/// Corners — VS Code is square. The four names survive because every call site
/// reads one (`card`, `button`, `chip` used to ask for their own), and keeping
/// them at `0.0` is the honest encoding of "this system has no corner radius"
/// rather than a hunt for literals.
pub mod radius {
    /// VS Code rounds nothing; a floating layer is square too.
    pub const NONE: f32 = 0.0;
    /// Inline code tokens (`0px`).
    pub const SM: f32 = 0.0;
    /// Buttons, tabs, inputs (`0px`).
    pub const DEFAULT: f32 = 0.0;
    /// Panels (`0px`).
    pub const MD: f32 = 0.0;
    /// Floating surfaces (`0px`).
    pub const LG: f32 = 0.0;
}

/// The density grid. VS Code's workbench runs on 4px steps with 22px rows, which
/// is materially tighter than the prototype it replaced.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    /// A full page margin / section gap.
    pub const SECTION: f32 = 24.0;
}

/// The workbench geometry, in the prototype's place: VS Code's own measurements.
pub mod layout {
    /// Title/toolbar strip height (`titleBar`).
    pub const TITLEBAR: f32 = 30.0;
    /// One menu title's slot in that strip (`menubar` item width).
    ///
    /// The width is a token rather than a measurement on purpose: a dropped menu is
    /// painted as the window's last child so it floats above the sidebar and the
    /// editor, and the only way to place it under its title is to know where the
    /// title starts. gpui reports an element's bounds during the paint phase, which
    /// is too late to decide where to put a sibling drawn after it.
    pub const MENU_ITEM: f32 = 56.0;
    /// The dropped menu's width (`menu` column, `menu.width` class).
    pub const MENU_WIDTH: f32 = 260.0;
    /// One menu row's height (`menubar.selectionHeight`).
    pub const MENU_ROW: f32 = 24.0;
    /// A toolbar icon box — the sidebar section's actions and the panel's.
    pub const TOOL_ICON: f32 = 22.0;
    /// Icon rail width (`activityBar`).
    pub const ACTIVITY: f32 = 48.0;
    /// One icon slot inside the rail.
    pub const ACTIVITY_ICON: f32 = 48.0;
    /// Navigation sidebar width (`sideBar` default size).
    pub const SIDEBAR: f32 = 268.0;
    /// Editor tab height (`tab`).
    pub const TABS: f32 = 35.0;
    /// Breadcrumb row height.
    pub const BREADCRUMB: f32 = 22.0;
    /// Status bar height (`statusBar`).
    pub const STATUS: f32 = 22.0;
    /// Bottom panel tab strip height (`panel`).
    pub const PANEL_BAR: f32 = 24.0;
    /// Expanded bottom panel height.
    pub const PANEL: f32 = 160.0;
    /// One sidebar list row height (`list` density).
    pub const ROW: f32 = 22.0;
    /// One source line's height: the 12pt editor font plus the 4pt leading
    /// `editor.lineHeight` resolves to at this size. `uniform_list` needs one
    /// fixed number for every row, so it is a token and not an estimate.
    pub const SOURCE_ROW: f32 = 20.0;
    /// A toolbar/sidebar icon box.
    pub const ICON: f32 = 16.0;
    /// One tree level's indent (☆ `tree.indent`, 8px). Both explorer package
    /// folders and outline members step by this, so the two trees read as one
    /// system rather than two lists that happen to nest.
    pub const INDENT: f32 = 8.0;
    /// The disclosure chevron box a tree row reserves (☆ sized to `ICON`). A leaf
    /// keeps the slot empty rather than dropping it, so a file's label starts
    /// where a folder's label starts.
    pub const TWISTY: f32 = 16.0;
    /// Minimum window size the layout is verified against: the rail (48) plus a
    /// sidebar (268) must still leave a readable editor column.
    pub const MIN_WIDTH: f32 = 900.0;
    pub const MIN_HEIGHT: f32 = 520.0;
}

/// The type scale, in points, from VS Code's workbench measurements.
pub mod text {
    pub const DISPLAY_LG: f32 = 32.0;
    pub const HEADLINE_LG: f32 = 24.0;
    pub const HEADLINE_MD: f32 = 18.0;
    pub const TITLE_MD: f32 = 14.0;
    pub const TITLE_SM: f32 = 13.0;
    pub const BODY_MD: f32 = 13.0;
    pub const BODY_SM: f32 = 13.0;
    pub const LABEL_LG: f32 = 13.0;
    pub const LABEL_MD: f32 = 13.0;
    /// `sideBarSectionHeader` — the uppercase 11pt group label.
    pub const LABEL_SM: f32 = 11.0;
    /// `editor.fontSize` class.
    pub const MONO_MD: f32 = 12.0;
    pub const MONO_SM: f32 = 11.0;
}

// The egui mapping (`color` / `hairline` / `visuals` / `apply`) is gone: gpui has
// no global style to install, so tokens are attached per element by
// `crate::widgets::theme`. Nothing below this line may name a framework type.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_framework_type_can_be_named_from_the_token_layer() {
        // This module used to be a *registered exception* allowed to build an
        // `egui::Visuals`. After the gpui migration it is not an exception at all:
        // the mapping moved to `widgets::theme`, so the strongest statement the
        // boundary can make is a positive one — the module body cannot name any
        // framework type, old or new.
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
            "egui", "eframe", "epaint", "gpui", "div(", "Window", "Context", "Render", "Hsla",
            "Color32",
        ] {
            assert!(
                !code.contains(forbidden),
                "style.rs must not be able to name {forbidden}"
            );
        }
        // And the mapping it used to own is really gone, not renamed in place.
        for removed in ["fn visuals", "fn apply", "fn color", "fn hairline"] {
            assert!(!code.contains(removed), "style.rs still carries {removed}");
        }
    }

    #[test]
    fn the_vs_code_token_tables() {
        // Every hex is copied from a VS Code theme JSON or from that theme's
        // documented workbench defaults; a typo here would silently re-skin the
        // whole workbench, so both tables are pinned field by field rather than
        // sampled.
        assert_eq!(DARK.editor, 0x1E_1E_1E); // ★ editor.background
        assert_eq!(DARK.panel, 0x18_18_18); // ★ panel.background
        assert_eq!(DARK.side_bar, 0x25_25_26);
        assert_eq!(DARK.activity_bar, 0x33_33_33);
        assert_eq!(DARK.title_bar, 0x3C_3C_3C);
        assert_eq!(DARK.status_bar, 0x00_7A_CC);
        assert_eq!(DARK.tab_bar, 0x25_25_26);
        assert_eq!(DARK.tab_active, 0x1E_1E_1E);
        assert_eq!(DARK.tab_inactive, 0x2D_2D_2D);
        assert_eq!(DARK.tab_accent, 0x00_7A_CC);
        assert_eq!(DARK.foreground, 0xCC_CC_CC);
        assert_eq!(DARK.description, 0x9D_9D_9D);
        assert_eq!(DARK.disabled, 0x86_86_86);
        assert_eq!(DARK.status_ink, 0xFF_FF_FF);
        assert_eq!(DARK.activity_ink, 0xFF_FF_FF);
        assert_eq!(DARK.activity_ink_idle, 0x85_85_85);
        assert_eq!(DARK.accent, 0x00_7A_CC);
        assert_eq!(DARK.focus, 0x00_78_D4);
        assert_eq!(DARK.button, 0x0E_63_9C);
        assert_eq!(DARK.button_hover, 0x11_77_BB);
        assert_eq!(DARK.badge, 0x61_61_61);
        assert_eq!(DARK.badge_ink, 0xF8_F8_F8);
        assert_eq!(DARK.border, 0x45_45_45);
        assert_eq!(DARK.divider, 0x30_30_31);
        assert_eq!(DARK.list_hover, 0x2A_2D_2E);
        assert_eq!(DARK.list_active, 0x09_47_71);
        assert_eq!(DARK.list_active_ink, 0xFF_FF_FF);
        assert_eq!(DARK.selection, 0x26_4F_78);
        assert_eq!(DARK.find_match, 0x51_5C_6A);
        assert_eq!(DARK.line_highlight, 0x2A_2D_2E);
        assert_eq!(DARK.gutter, 0x85_85_85);
        assert_eq!(DARK.gutter_active, 0xC6_C6_C6);
        assert_eq!(DARK.error, 0xF4_87_71);
        assert_eq!(DARK.warning, 0xCC_A7_00);
        assert_eq!(DARK.info, 0x37_94_FF);
        assert_eq!(DARK.success, 0x2E_A0_43);
        assert_eq!(DARK.secondary, 0x56_9C_D6);
        assert_eq!(DARK.tertiary, 0x4F_C1_FF);
        assert_eq!(DARK.syntax.keyword, 0x56_9C_D6);
        assert_eq!(DARK.syntax.r#type, 0x4E_C9_B0);
        assert_eq!(DARK.syntax.annotation, 0x4E_C9_B0);
        assert_eq!(DARK.syntax.literal, 0xCE_91_78);
        assert_eq!(DARK.syntax.number, 0xB5_CE_A8);
        assert_eq!(DARK.syntax.comment, 0x6A_99_55);
        assert_eq!(DARK.symbols.r#type, 0x4E_C9_B0);
        assert_eq!(DARK.symbols.field, 0x9C_DC_FE);
        assert_eq!(DARK.symbols.method, 0xDC_DC_AA);

        assert_eq!(LIGHT.editor, 0xFF_FF_FF); // ★ editor.background
        assert_eq!(LIGHT.panel, 0xF8_F8_F8);
        assert_eq!(LIGHT.side_bar, 0xF8_F8_F8);
        assert_eq!(LIGHT.activity_bar, 0x2C_2C_2C);
        assert_eq!(LIGHT.title_bar, 0xF8_F8_F8);
        assert_eq!(LIGHT.status_bar, 0x00_7A_CC); // the rail stays blue
        assert_eq!(LIGHT.tab_bar, 0xF3_F3_F3);
        assert_eq!(LIGHT.tab_active, 0xFF_FF_FF);
        assert_eq!(LIGHT.tab_inactive, 0xF8_F8_F8);
        assert_eq!(LIGHT.tab_accent, 0x00_5F_B8);
        assert_eq!(LIGHT.foreground, 0x3B_3B_3B);
        assert_eq!(LIGHT.description, 0x6F_6F_6F);
        assert_eq!(LIGHT.disabled, 0x8B_94_9E);
        assert_eq!(LIGHT.status_ink, 0xFF_FF_FF);
        assert_eq!(LIGHT.activity_ink, 0xFF_FF_FF);
        assert_eq!(LIGHT.activity_ink_idle, 0xBA_BA_BA);
        assert_eq!(LIGHT.accent, 0x00_5F_B8);
        assert_eq!(LIGHT.focus, 0x00_5F_B8);
        assert_eq!(LIGHT.button, 0x00_5F_B8);
        assert_eq!(LIGHT.button_hover, 0x02_58_A8);
        assert_eq!(LIGHT.badge, 0xCC_CC_CC);
        assert_eq!(LIGHT.badge_ink, 0x3B_3B_3B);
        assert_eq!(LIGHT.border, 0xCE_CE_CE);
        assert_eq!(LIGHT.divider, 0xE5_E5_E5);
        assert_eq!(LIGHT.list_hover, 0xF2_F2_F2);
        assert_eq!(LIGHT.list_active, 0xE8_E8_E8);
        assert_eq!(LIGHT.list_active_ink, 0x00_00_00);
        assert_eq!(LIGHT.selection, 0xAD_D6_FF);
        assert_eq!(LIGHT.find_match, 0xBB_80_09);
        assert_eq!(LIGHT.line_highlight, 0xF7_F7_F7);
        assert_eq!(LIGHT.gutter, 0x6E_76_81);
        assert_eq!(LIGHT.gutter_active, 0x17_11_84);
        assert_eq!(LIGHT.error, 0xCD_31_31);
        assert_eq!(LIGHT.warning, 0xBB_80_09);
        assert_eq!(LIGHT.info, 0x1A_85_FF);
        assert_eq!(LIGHT.success, 0x2E_A0_43);
        assert_eq!(LIGHT.secondary, 0x00_00_FF);
        assert_eq!(LIGHT.tertiary, 0x00_70_C1);
        assert_eq!(LIGHT.syntax.keyword, 0x00_00_FF);
        assert_eq!(LIGHT.syntax.r#type, 0x26_7F_99);
        assert_eq!(LIGHT.syntax.annotation, 0x26_7F_99);
        assert_eq!(LIGHT.syntax.literal, 0xA3_15_15);
        assert_eq!(LIGHT.syntax.number, 0x09_86_58);
        assert_eq!(LIGHT.syntax.comment, 0x00_80_00);
        assert_eq!(LIGHT.symbols.r#type, 0x26_7F_99);
        assert_eq!(LIGHT.symbols.field, 0x00_10_80);
        assert_eq!(LIGHT.symbols.method, 0x79_5E_26);

        // A count badge is one grey in each theme, and its ink has to survive it.
        for p in [DARK, LIGHT] {
            let (badge, ink) = p.count_badge();
            assert_ne!(
                badge, ink,
                "a badge whose ink matches its fill reads as a blank"
            );
        }
    }

    #[test]
    fn the_workbench_floors_are_separable() {
        // Hierarchy in VS Code is carried by floor colour alone — no shadow, no
        // radius — so each floor must differ from the editor it sits beside.
        for (name, p) in [("dark", &DARK), ("light", &LIGHT)] {
            for (role, value) in [
                ("panel", p.panel),
                ("sideBar", p.side_bar),
                ("activityBar", p.activity_bar),
                ("titleBar", p.title_bar),
                ("statusBar", p.status_bar),
                ("tabInactive", p.tab_inactive),
            ] {
                assert_ne!(value, p.editor, "{name}: {role} melts into the editor");
            }
            // The active tab *is* the document, so it deliberately equals it.
            assert_eq!(p.tab_active, p.editor, "{name}: an active tab must merge");
            assert_ne!(p.tab_bar, p.tab_inactive, "{name}: no tab strip at all");
            // And a hairline must survive on both the editor and a panel.
            assert_ne!(p.divider, p.editor, "{name}: invisible divider");
            assert_ne!(p.divider, p.side_bar, "{name}: divider lost on the sidebar");
            assert_ne!(
                p.border, p.divider,
                "{name}: control edge == panel hairline"
            );
        }
    }

    #[test]
    fn every_status_role_is_readable_on_the_editor_floor() {
        for (name, p) in [("dark", &DARK), ("light", &LIGHT)] {
            let mut seen = Vec::new();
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
                let ink = p.status(tone);
                assert_ne!(ink, p.editor, "{name}/{tone:?}: an invisible status");
                assert!(!seen.contains(&ink), "{name}: {tone:?} shares a colour");
                seen.push(ink);
            }
            // A count badge is chrome, not a status claim: it must not be able
            // to masquerade as one of the seven colours above.
            assert_ne!(p.badge, p.badge_ink, "{name}: unreadable badge");
            for tone in [Tone::Error, Tone::Warning, Tone::Success, Tone::Info] {
                assert_ne!(
                    p.badge,
                    p.status(tone),
                    "{name}: a badge that reads as a state"
                );
            }
        }
    }

    #[test]
    fn list_and_selection_states_survive_their_own_floor() {
        for (name, p) in [("dark", &DARK), ("light", &LIGHT)] {
            assert_ne!(p.list_hover, p.side_bar, "{name}: an invisible hover");
            assert_ne!(p.list_active, p.list_hover, "{name}: selection == hover");
            assert_ne!(
                p.list_active_ink, p.list_active,
                "{name}: unreadable selection"
            );
            assert_ne!(p.gutter, p.foreground, "{name}: line numbers shout");
            assert_ne!(
                p.gutter, p.gutter_active,
                "{name}: the hit row is not marked"
            );
            assert_ne!(p.button, p.button_hover, "{name}: no press feedback");
            assert_ne!(p.focus, p.border, "{name}: focus ring invisible");
            assert_ne!(
                p.accent, p.foreground,
                "{name}: an action that reads as text"
            );
            assert_ne!(
                p.activity_ink, p.activity_bar,
                "{name}: rail icons invisible"
            );
            assert_ne!(
                p.activity_ink, p.activity_ink_idle,
                "{name}: rail state unreadable"
            );
            assert_ne!(p.status_ink, p.status_bar, "{name}: status bar unreadable");
        }
    }

    #[test]
    fn status_colors_are_shared_by_both_themes_only_where_vs_code_shares_them() {
        // VS Code re-tints the diagnostics per theme but keeps one blue for the
        // status rail and one green for an added line, so those two must agree
        // across the variants and the four diagnostic inks must not.
        assert_eq!(LIGHT.status_bar, DARK.status_bar);
        assert_eq!(LIGHT.success, DARK.success);
        for tone in [Tone::Error, Tone::Warning, Tone::Info, Tone::Secondary] {
            assert_ne!(
                LIGHT.status(tone),
                DARK.status(tone),
                "{tone:?}: the two themes would render identically"
            );
        }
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
    fn syntax_colors_never_borrow_the_diagnostic_roles() {
        // VS Code reserves the diagnostic inks for squiggles and the problem
        // view; a code token that took one would make ordinary text read as a
        // finding. (The keyword blue *is* the secondary reference colour, which
        // is the theme's own design and asserted by the table above.)
        for p in [&LIGHT, &DARK] {
            let syntax = p.syntax;
            let reserved = [p.error, p.warning, p.info, p.success, p.find_match];
            for used in [
                syntax.keyword,
                syntax.r#type,
                syntax.annotation,
                syntax.literal,
                syntax.number,
                syntax.comment,
            ] {
                assert!(!reserved.contains(&used), "a code token claims a status");
            }
            assert_ne!(syntax.comment, p.foreground, "comments would read as code");
        }
    }

    #[test]
    fn an_outline_row_is_never_coloured_like_the_source_it_points_at() {
        // The tree lists Java declarations, so its rows carry text that *looks*
        // like code. If it took the editor's inks it would read as a column of
        // source lines rather than as a structure list, which is the one thing
        // an outline has to avoid being (§14.1).
        for (name, p) in [("dark", &DARK), ("light", &LIGHT)] {
            let symbols = p.symbols;
            for (role, ink) in [
                ("type", symbols.r#type),
                ("field", symbols.field),
                ("method", symbols.method),
            ] {
                // The editor paints ordinary code text in `foreground`.
                assert_ne!(ink, p.foreground, "{name}: a {role} row reads as code");
                // …and a row has to say which kind of symbol it is.
                assert_ne!(ink, p.description, "{name}: a {role} row reads as a note");
                let reserved = [p.error, p.warning, p.info, p.success, p.find_match];
                assert!(
                    !reserved.contains(&ink),
                    "{name}: a {role} row claims a status"
                );
            }
            assert_ne!(
                symbols.field, symbols.method,
                "{name}: fields and methods share a colour"
            );
            assert_ne!(
                symbols.r#type, symbols.method,
                "{name}: types and methods share a colour"
            );
            assert_ne!(
                symbols.r#type, symbols.field,
                "{name}: types and fields share a colour"
            );
            // A located line is marked by a band; it must not be mistaken for the
            // current find hit, nor vanish into the floor it sits on.
            assert_ne!(
                p.line_highlight, p.find_match,
                "{name}: a locate reads as a search hit"
            );
            assert_ne!(p.line_highlight, p.editor, "{name}: an invisible locate");
        }
    }

    #[test]
    fn theme_selects_the_matching_palette() {
        assert_eq!(palette(Theme::Light), &LIGHT);
        assert_eq!(palette(Theme::Dark), &DARK);
    }

    #[test]
    fn the_grid_and_geometry_are_the_vs_code_constants() {
        assert_eq!(space::XS, 4.0);
        assert_eq!(space::XL, 24.0);
        // The skin is square: a rounded panel is the one thing VS Code never draws.
        for corner in [
            radius::NONE,
            radius::SM,
            radius::DEFAULT,
            radius::MD,
            radius::LG,
        ] {
            assert_eq!(corner, 0.0);
        }
        assert_eq!(layout::TITLEBAR, 30.0);
        assert_eq!(layout::ACTIVITY, 48.0);
        assert_eq!(layout::ACTIVITY_ICON, 48.0);
        assert_eq!(layout::SIDEBAR, 268.0);
        assert_eq!(layout::TABS, 35.0);
        assert_eq!(layout::BREADCRUMB, 22.0);
        assert_eq!(layout::STATUS, 22.0);
        assert_eq!(layout::PANEL, 160.0);
        assert_eq!(layout::PANEL_BAR, 24.0);
        assert_eq!(layout::ROW, 22.0);
        assert_eq!(layout::SOURCE_ROW, 20.0);
        assert_eq!(layout::INDENT, 8.0);
        // The menu bar's own geometry. A title gets a fixed slot rather than a measured
        // box, because the dropped column is painted as the window's last child and has no
        // way to learn where the title it hangs under ended; `MENU_WIDTH` is VS Code's
        // `menu.width` class and `MENU_ROW` its item height.
        assert_eq!(layout::MENU_ITEM, 56.0);
        assert_eq!(layout::MENU_WIDTH, 260.0);
        assert_eq!(layout::MENU_ROW, 24.0);
        assert_eq!(
            layout::TOOL_ICON,
            layout::STATUS,
            "a section's action box is rail-tall, which is VS Code's 22px action bar"
        );
        assert_eq!(
            layout::TWISTY,
            layout::ICON,
            "the chevron slot is icon-sized"
        );
        assert_eq!(layout::MIN_WIDTH, 900.0);
        assert_eq!(layout::MIN_HEIGHT, 520.0);
        assert_eq!(text::MONO_MD, 12.0);
        assert_eq!(text::LABEL_SM, 11.0);
    }
}
