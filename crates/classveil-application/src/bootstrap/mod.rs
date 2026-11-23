//! Application Bootstrap abstractions (JRX-M5-WF-101).
//!
//! This module holds the presentation-agnostic startup model: options,
//! configuration, path layout, lifecycle and the ports Infrastructure
//! implements. The concrete composition root (`ApplicationBootstrap::build`)
//! lives in `classveil-infrastructure` because it wires the SQLite, filesystem
//! and runtime adapters, and Infrastructure depends on Application (never the
//! reverse).

pub mod config;
pub mod lifecycle;
pub mod options;
pub mod paths;
pub mod ports;

pub use config::{
    ApplicationConfig, ApplicationSettings, ConfigError, DatabaseSettings, DecompilerSettings,
    LoggingSettings, RuntimeSettings, StorageSettings,
};
pub use lifecycle::{ApplicationLifecycle, ApplicationState, ShutdownPolicy};
pub use options::{ApplicationMode, BootstrapOptions, LogLevel};
pub use paths::{ApplicationPaths, PathError};
pub use ports::{ArtifactStoragePort, DatabasePort, PipelineRuntimePort, TaskRuntimePort};
