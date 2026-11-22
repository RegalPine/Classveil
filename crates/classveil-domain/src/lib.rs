//! Classveil Domain
//!
//! Contains domain concepts, invariants and domain-level abstractions.
//! This crate must not depend on any other Classveil crate, infrastructure
//! implementations or operating-system APIs (JRX-TECH-003).

#![forbid(unsafe_code)]

pub mod error;

pub use error::DomainError;
