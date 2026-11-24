//! Classveil Desktop — presentation layer over the shared Application Services
//! (JRX-M5-WF-110).
//!
//! The crate is split so that everything meaningful is testable **without a
//! display**: [`bootstrap`], [`state`], [`message`], [`outline`], [`runtime`]
//! and [`view`]
//! depend only on `classveil-application` / `classveil-infrastructure`, never
//! on egui (§11.1, §15.2). Only [`app`] (the `eframe::App`) touches egui, and
//! it is a thin projection of the view models produced by [`view`].
//!
//! Desktop never accesses SQLite, artifact storage or the engine directly; it
//! calls the *same* Application Services the CLI calls, which is what makes
//! CLI/Desktop behaviour consistent (§15.2, DT-020).

#![forbid(unsafe_code)]

pub mod app;
pub mod bootstrap;
pub mod highlight;
pub mod message;
pub mod outline;
pub mod runtime;
pub mod state;
pub mod view;

pub use bootstrap::{DesktopBootstrap, DesktopStartup};
pub use message::DesktopMessage;
pub use outline::{ClassOutline, OutlineEntry, outline_of};
pub use runtime::{DecompileHandle, TaskRunner};
pub use state::{DesktopState, Page, SourceTab, Theme, ViewState};
