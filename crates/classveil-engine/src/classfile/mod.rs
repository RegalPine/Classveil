//! Java Class file processing (JRX-M1-001).
//!
//! Self-contained class file parsing subsystem of the core engine:
//! binary reading, header/version resolution, constant pool, class
//! structure, attributes, code/bytecode, structural validation and
//! diagnostics. Format parsing is strictly separated from JVM semantic
//! analysis (M2+). The engine never executes target code and treats every
//! input as untrusted.

pub mod attribute;
pub mod binary;
pub mod bytecode;
pub mod code;
pub mod constant_pool;
pub mod descriptor;
pub mod diagnostics;
pub mod error;
pub mod header;
pub mod limits;
pub mod parser;
pub mod structure;
pub mod validation;
pub mod version;

#[cfg(test)]
pub(crate) mod testutil;

pub use attribute::{AttributeInfo, AttributeKind, AttributeOwner, KnownAttribute};
pub use binary::ClassReader;
pub use bytecode::{DecodedCode, InstructionBoundaryMap, RawInstruction};
pub use code::{CodeAttribute, ExceptionHandler};
pub use constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
pub use descriptor::{FieldType, MethodDescriptor, ReturnType};
pub use diagnostics::{ClassDiagnostic, DiagnosticCollector, DiagnosticSeverity};
pub use error::ClassParseError;
pub use header::{ClassHeader, parse_header};
pub use limits::{AllocationBudget, ParseLimits};
pub use parser::{ClassParser, ParseOptions, ParseStatus, ParsedClass};
pub use structure::{ClassAccessFlags, ClassFile, FieldInfo, MethodInfo};
pub use validation::{ClassValidator, ValidationReport};
pub use version::{ClassFileVersion, VersionAssessment, VersionSupportStatus};
