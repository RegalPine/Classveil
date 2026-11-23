//! Classveil Application Services
//!
//! Coordinates application use cases and execution workflows. Depends only
//! on the public APIs of Domain and Engine; external capabilities are
//! expressed as ports implemented by Infrastructure (JRX-TECH-003).

#![forbid(unsafe_code)]

pub mod assembly;
pub mod bootstrap;
pub mod common;
pub mod dto;
pub mod error;
pub mod input;
pub mod memory;
pub mod ports;
pub mod repo;
pub mod services;

pub use assembly::{ApplicationServices, ServiceDependencies};
pub use bootstrap::{
    ApplicationConfig, ApplicationLifecycle, ApplicationMode, ApplicationPaths, ApplicationState,
    BootstrapOptions, ConfigError, LogLevel, PathError, ShutdownPolicy,
};
pub use common::{
    ArtifactId, ArtifactKind, DiagnosticId, DiagnosticSeverity, IdGenerator, InputId,
    InputSourceKind, InputStatus, Page, PageRequest, PartialGenerationPolicy, ProjectId, ResultId,
    ResultStatus, TaskId, TaskStatus, Timestamp,
};
pub use error::{ApplicationError, ErrorContext, UserFacingError};
pub use services::{
    ArtifactService, ConfigurationService, DecompileService, DiagnosticsService, InputService,
    ProjectService, ResultService, TaskService,
};
