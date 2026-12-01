//! Classveil Desktop — presentation layer over the shared Application Services
//! (JRX-M5-WF-110).
//!
//! The crate is split so that everything meaningful is testable **without a
//! display**: [`bootstrap`], [`state`], [`message`], [`outline`], [`runtime`],
//! [`filedialog`] (its pick *decisions* are pure; only the OS call is not),
//! [`commands`] (the shortcut table), [`menu`] (the menu bar table), [`style`]
//! (the design tokens), [`selection`] (the editor's text range, as two points)
//! and [`view`]
//! depend only on `classveil-application` / `classveil-infrastructure` / each
//! other, never on a UI framework (§11.1, §15.2).
//! [`app`] (the gpui `Render` view) owns the workbench shell; the rendering it
//! drives is a thin projection of the view models produced by [`view`].
//! [`filedialog`] touches no gpui at all: its routing and filter rules are pure,
//! and only the OS panel call behind it needs a desktop session.
//!
//! The *render surface* is [`app`] + [`widgets`] + [`pages`] + [`input`]:
//! [`widgets`] implements the prototype's component primitives (cards, badges,
//! rails, page states) purely from [`style`] tokens mapped by
//! [`widgets::theme`], [`pages`] composes them into the workbench body,
//! [`input`] supplies the single-line text field gpui 0.2.2 does not ship, and
//! [`app`] keeps the shell geometry plus the message plumbing. No other module
//! may name a gpui window, element or view, and none of these layers holds
//! application state — decisions stay in [`state`], data in [`view`].
//!
//! There used to be two *registered exceptions* to that rule ([`style`] building
//! `egui::Visuals`, [`fonts`] building `egui::FontDefinitions`). The gpui
//! migration removed the concept: gpui has no global style to install, so the
//! token mapping lives on the render surface ([`widgets::theme`]) and [`fonts`]
//! keeps only a `TextSystem` registration call. Both modules are now
//! framework-free apart from that one line, and unit tests guard it.
//!
//! This crate contains no `unsafe` code; gpui's own FFI (Metal/OpenGL, wayland,
//! X11) is outside this crate's boundary (`#![forbid(unsafe_code)]`).
//!
//! Desktop never accesses SQLite, artifact storage or the engine directly; it
//! calls the *same* Application Services the CLI calls, which is what makes
//! CLI/Desktop behaviour consistent (§15.2, DT-020).

#![forbid(unsafe_code)]

pub mod app;
pub mod bootstrap;
pub mod commands;
pub mod filedialog;
pub mod fonts;
pub mod highlight;
pub mod input;
pub mod menu;
pub mod message;
pub mod outline;
pub mod pages;
pub mod runtime;
pub mod selection;
pub mod state;
pub mod style;
pub mod view;
pub mod widgets;

pub use bootstrap::{DesktopBootstrap, DesktopStartup};
pub use commands::{Action, Key, Modifiers, action_for, shortcut_label};
pub use filedialog::{INPUT_FILTERS, PickOutcome, pick, start_dir, title};
pub use fonts::{Installed, Resolution, candidates, resolve};
pub use input::TextInput;
pub use menu::Menu;
pub use message::DesktopMessage;
pub use outline::{ClassOutline, OutlineEntry, outline_of};
pub use runtime::{DecompileHandle, TaskRunner};
pub use state::{
    BottomTab, DesktopState, Page, PathFields, PathSlot, PendingJump, PickTarget, SourceTab,
    TaskFilter, Theme, ViewState, select_row,
};

// The design tokens are consumed through their module paths (`style::space::MD`,
// `style::Tone`) rather than re-exported at the crate root: they are names the
// shell qualifies anyway, and a flat re-export would put `text`/`layout` into
// every importer's prelude.
