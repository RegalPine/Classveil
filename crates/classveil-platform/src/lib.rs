//! Classveil Platform Abstraction
//!
//! Provides operating-system-specific capabilities behind stable interfaces.
//! Platform carries no business logic and depends on no upper-layer crate
//! (JRX-TECH-003, WF-008).

#![forbid(unsafe_code)]

pub mod error;

pub use error::PlatformError;
