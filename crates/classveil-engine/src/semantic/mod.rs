//! JVM Semantic Foundation (JRX-M2-001).
//!
//! Static semantic analysis of decoded bytecode: verification types,
//! operand stack / local variable / frame state models, instruction
//! semantics, stack effects, StackMapTable reconstruction and semantic
//! validation. Consumes the M1 public class model only; never re-parses
//! raw bytes, never executes target code, and never silently repairs M1
//! structural errors (JRX-M2-001 §4.3, §16).

pub mod diagnostics;
pub mod effect;
pub mod error;
pub mod evaluator;
pub mod frame;
pub mod input;
pub mod instruction;
pub mod limits;
pub mod locals;
pub mod stack;
pub mod stackmap;
pub mod types;
pub mod validation;

pub use diagnostics::{SemanticDiagnosticContext, codes};
pub use error::SemanticError;
pub use input::{InputRejection, SemanticMethodInput, adapt_method, code_attribute, method_label};
pub use limits::{SemanticBudget, SemanticLimits};
