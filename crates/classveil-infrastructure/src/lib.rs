//! Classveil Infrastructure
//!
//! Contains infrastructure adapters and external resource integrations.
//! Implements ports defined by Application and uses Platform for
//! operating-system capabilities (JRX-TECH-003). The public `bootstrap`
//! module is the single composition entry used by CLI and Desktop.

#![forbid(unsafe_code)]

pub mod bootstrap;
pub mod build_info;
pub mod error;
pub mod logging;

pub use bootstrap::{ApplicationContext, BootstrapError};
pub use build_info::{BuildInfo, build_info};
pub use error::InfrastructureError;
pub use logging::{LoggingConfig, LoggingGuard, LoggingInitError, init_logging};
