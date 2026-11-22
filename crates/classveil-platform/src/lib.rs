//! Classveil Platform Abstraction
//!
//! Provides operating-system-specific capabilities behind stable interfaces.
//! Platform carries no business logic and depends on no upper-layer crate
//! (JRX-TECH-003, WF-008).

#![forbid(unsafe_code)]

pub mod capability;
pub mod directories;
pub mod environment;
pub mod error;
pub mod filesystem;
pub mod identity;

pub use capability::{StorageCapabilities, detect_storage_capabilities};
pub use directories::{ApplicationDirectories, DisplayPath, SystemDirectories, ensure_directory};
pub use environment::{Environment, SystemEnvironment};
pub use error::PlatformError;
pub use filesystem::{FileSystem, LocalFileSystem, write_file_atomic};
pub use identity::{Architecture, OperatingSystem, PlatformInfo, current_platform};
