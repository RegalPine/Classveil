//! Classveil Core Engine
//!
//! Provides the foundation for Java program analysis and source
//! reconstruction capabilities. The engine keeps an independent computation
//! boundary: no dependency on application, infrastructure, presentation or
//! platform crates (JRX-TECH-003).

#![forbid(unsafe_code)]

pub mod analysis;
pub mod classfile;
pub mod error;
pub mod recovery;
pub mod semantic;

pub use error::EngineError;
