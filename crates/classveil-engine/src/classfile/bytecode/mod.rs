//! Bytecode structure reading (JRX-M1-007).
//!
//! Raw instruction decoding only: opcode boundaries, operand structure,
//! switch alignment and wide prefixes. JVM operand stack semantics, type
//! inference and control flow belong to M2/M3.

pub mod decoder;
pub mod instruction;
pub mod opcode;

pub use decoder::{decode_class_bytecode, decode_code};
pub use instruction::{DecodedCode, InstructionBoundaryMap, InstructionOperands, RawInstruction};
pub use opcode::{OpcodeDefinition, opcode_definition};
