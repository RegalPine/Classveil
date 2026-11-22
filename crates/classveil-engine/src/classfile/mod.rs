//! Java Class file processing (JRX-M1-001).
//!
//! Self-contained class file parsing subsystem of the core engine:
//! binary reading, header/version resolution, constant pool, class
//! structure, attributes, code/bytecode, structural validation and
//! diagnostics. Format parsing is strictly separated from JVM semantic
//! analysis (M2+). The engine never executes target code and treats every
//! input as untrusted.

pub mod binary;
pub mod diagnostics;
pub mod error;
pub mod limits;

pub use binary::ClassReader;
pub use diagnostics::{ClassDiagnostic, DiagnosticCollector, DiagnosticSeverity};
pub use error::ClassParseError;
pub use limits::{AllocationBudget, ParseLimits};
