//! Classveil Infrastructure
//!
//! Contains infrastructure adapters and external resource integrations.
//! Implements ports defined by Application and uses Platform for
//! operating-system capabilities (JRX-TECH-003). The public `bootstrap`
//! module is the single composition entry used by CLI and Desktop.
//!
//! There is no persistence layer. The SQLite repositories and the
//! filesystem artifact store this crate used to ship are gone: every store
//! the composition wires is the in-memory adapter defined in
//! `classveil-application`, so nothing survives the process that wrote it.

#![forbid(unsafe_code)]

pub mod bootstrap;
pub mod build_info;
pub mod error;
pub mod input;
pub mod logging;
pub mod runtime;

pub use bootstrap::{ApplicationBootstrap, ApplicationContext, BootstrapError, EphemeralContext};
pub use build_info::{BuildInfo, build_info, channel_for_version};
pub use error::InfrastructureError;
pub use input::{LocalInputAdapter, sha256_hex};
pub use logging::{LoggingConfig, LoggingInitError, init_logging};
pub use runtime::{PipelineRuntime, RuntimeError, TaskRuntime};
