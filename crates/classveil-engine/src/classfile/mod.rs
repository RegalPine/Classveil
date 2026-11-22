//! Java Class file processing (JRX-M1-001).
//!
//! Self-contained class file parsing subsystem of the core engine:
//! binary reading, header/version resolution, constant pool, class
//! structure, attributes, code/bytecode, structural validation and
//! diagnostics. Format parsing is strictly separated from JVM semantic
//! analysis (M2+). The engine never executes target code and treats every
//! input as untrusted.

pub mod binary;
pub mod constant_pool;
pub mod diagnostics;
pub mod error;
pub mod header;
pub mod limits;
pub mod version;

pub use binary::ClassReader;
pub use constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
pub use diagnostics::{ClassDiagnostic, DiagnosticCollector, DiagnosticSeverity};
pub use error::ClassParseError;
pub use header::{ClassHeader, parse_header};
pub use limits::{AllocationBudget, ParseLimits};
pub use version::{ClassFileVersion, VersionAssessment, VersionSupportStatus};
