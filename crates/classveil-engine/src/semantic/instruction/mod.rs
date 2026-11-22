//! Instruction semantic model (JRX-M2-002).
//!
//! Semantic definitions are separate from the M1 raw instruction model:
//! M1 owns encoding/offsets/operands, M2 owns type contracts, control
//! and exception categories. The registry is the single query source.

pub mod registry;

pub use registry::{
    ControlContract, ExceptionContract, InstructionCategory, InstructionSemanticDefinition,
    LocalAccessKind, OperandKind, StackRule, VersionContract, semantic_definition,
};
