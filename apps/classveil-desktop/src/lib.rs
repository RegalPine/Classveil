//! Classveil Desktop — presentation layer over the shared Application Services
//! (JRX-M5-WF-110).
//!
//! The crate is split so that everything meaningful is testable **without a
//! display**: [`bootstrap`], [`state`], [`message`], [`outline`], [`runtime`],
//! [`filedialog`] (its pick *decisions* are pure; only the OS call is not),
//! [`commands`] (the shortcut table) and [`view`]
//! depend only on `classveil-application` / `classveil-infrastructure`, never
//! on egui (§11.1, §15.2). [`app`] (the `eframe::App`) is the only module that
//! renders, and it is a thin projection of the view models produced by [`view`].
//! [`filedialog`] touches no egui at all: its routing and filter rules are pure,
//! and only the OS panel call behind it needs a desktop session. [`fonts`] is the
//! one registered exception: it may build `FontDefinitions` and call
//! `Context::set_fonts` — the fallback *chain* is a tested decision, not rendering
//! (TECH-019 §10.5) — but it never creates a widget, reads a frame or uses
//! `eframe`; its platform tables ([`fonts::candidates`], [`fonts::resolve`]) are
//! egui-free so they run on a headless host, and a unit test guards the boundary.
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
pub mod message;
pub mod outline;
pub mod runtime;
pub mod state;
pub mod view;

pub use bootstrap::{DesktopBootstrap, DesktopStartup};
pub use commands::{Action, Event, Key, Modifiers, action_for, action_for_event, shortcut_label};
pub use filedialog::{INPUT_FILTERS, PickOutcome, pick, start_dir, title};
pub use fonts::{Installed, Resolution, candidates, resolve};
pub use message::DesktopMessage;
pub use outline::{ClassOutline, OutlineEntry, outline_of};
pub use runtime::{DecompileHandle, TaskRunner};
pub use state::{
    DesktopState, Page, PathFields, PathSlot, PendingJump, PickTarget, SourceTab, Theme, ViewState,
};
