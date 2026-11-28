//! Classveil Infrastructure
//!
//! Contains infrastructure adapters and external resource integrations.
//! Implements ports defined by Application and uses Platform for
//! operating-system capabilities (JRX-TECH-003). The public `bootstrap`
//! module is the single composition entry used by CLI and Desktop.

#![forbid(unsafe_code)]

pub mod artifact;
pub mod bootstrap;
pub mod build_info;
pub mod database;
pub mod diagnostics;
pub mod error;
pub mod input;
pub mod logging;
pub mod project;
pub mod result;
pub mod runtime;
pub mod task;

pub use artifact::{
    ArtifactError, FileArtifactStorage, SqliteArtifactError, SqliteArtifactLifecycleRepository,
    SqliteArtifactPublicationRepository, SqliteArtifactReferenceCheck,
};
pub use bootstrap::{ApplicationBootstrap, ApplicationContext, BootstrapError, EphemeralContext};
pub use build_info::{BuildInfo, build_info, channel_for_version};
pub use database::{DatabaseError, SqliteDatabase};
pub use diagnostics::{SqliteDiagnosticError, SqliteDiagnosticRepository};
pub use error::InfrastructureError;
pub use input::{LocalInputAdapter, sha256_hex};
pub use logging::{LoggingConfig, LoggingGuard, LoggingInitError, init_logging};
pub use project::{SqliteInputRepository, SqliteProjectRepository};
pub use result::{ResultError, SqliteResultRepository};
pub use runtime::{PipelineRuntime, RuntimeError, TaskRuntime};
pub use task::{
    RecoveryReport, SqliteTaskDispatchRepository, SqliteTaskEventRepository, SqliteTaskRepository,
    TaskError,
};
