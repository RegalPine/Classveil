//! Classveil Application Services
//!
//! Coordinates application use cases and execution workflows. Depends only
//! on the public APIs of Domain and Engine; external capabilities are
//! expressed as ports implemented by Infrastructure (JRX-TECH-003).

#![forbid(unsafe_code)]

pub mod bootstrap;
pub mod error;

pub use bootstrap::{
    ApplicationConfig, ApplicationLifecycle, ApplicationMode, ApplicationPaths, ApplicationState,
    BootstrapOptions, ConfigError, LogLevel, PathError, ShutdownPolicy,
};
pub use error::{ApplicationError, ErrorContext, UserFacingError};
