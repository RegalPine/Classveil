//! Frame state and method context (JRX-M2-007).
//!
//! Unified abstract frame: local variable state plus operand stack.
//! Snapshots are the interchange form for StackMapTable comparison,
//! propagation and M3 consumption; no parallel stack/local models exist.

pub mod context;
pub mod merge;
pub mod state;

pub use context::{ClassContext, CodeContext, MethodContext, MethodIdentity, MethodReturnType};
pub use merge::{FrameMergeResult, merge_frames};
pub use state::{
    ExceptionalFrameState, FrameSnapshot, FrameState, NormalSuccessorState,
    build_exceptional_frame, initialize_frame,
};
