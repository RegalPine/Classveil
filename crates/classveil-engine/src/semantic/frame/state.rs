//! Frame state, initialization and exceptional frames (JRX-M2-007 §6, §10–11).
//!
//! The initial frame follows the method descriptor and access flags;
//! constructors start with `UninitializedThis` (except
//! `java/lang/Object.<init>`). Exception handler entries preserve the
//! INPUT locals of the throwing instruction and carry a stack with
//! exactly one exception reference — never the normal-path stack.

use serde::Serialize;

use crate::classfile::code::ExceptionHandler;

use super::super::error::SemanticError;
use super::super::locals::{LocalVariableSnapshot, LocalVariableState};
use super::super::stack::{OperandStack, OperandStackSnapshot, StackValue};
use super::super::types::VerificationType;
use super::context::MethodContext;

/// Abstract verification state at one instruction position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameState {
    /// Local variable slots.
    pub locals: LocalVariableState,
    /// Operand stack values.
    pub stack: OperandStack,
}

/// Complete immutable frame state (JRX-M2-007 §11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FrameSnapshot {
    /// Local variable snapshot.
    pub locals: LocalVariableSnapshot,
    /// Operand stack snapshot.
    pub stack: OperandStackSnapshot,
}

/// Normal control-flow successor state handed to propagation/M3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalSuccessorState {
    /// Target instruction offset.
    pub target: u32,
    /// Frame at the target position.
    pub frame: FrameState,
}

/// Exceptional successor state (JRX-M2-007 §10.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionalFrameState {
    /// Offset of the instruction that may throw.
    pub source_offset: u32,
    /// Handler entry offset.
    pub handler_offset: u32,
    /// Handler entry frame: input locals + single exception reference.
    pub frame: FrameState,
    /// Verification type of the exception reference.
    pub exception_type: VerificationType,
}

impl FrameState {
    /// An empty frame with the declared capacities.
    pub fn new(max_locals: u16, max_stack: u16) -> Self {
        Self {
            locals: LocalVariableState::new(max_locals),
            stack: OperandStack::new(max_stack),
        }
    }

    /// Captures the complete state.
    pub fn snapshot(&self) -> FrameSnapshot {
        FrameSnapshot {
            locals: self.locals.snapshot(),
            stack: self.stack.snapshot(),
        }
    }

    /// Restores a snapshot, revalidating both halves against the
    /// declared capacities (JRX-M2-007 §11.3).
    pub fn restore(
        snapshot: &FrameSnapshot,
        max_locals: u16,
        max_stack: u16,
    ) -> Result<Self, SemanticError> {
        Ok(Self {
            locals: LocalVariableState::from_snapshot(&snapshot.locals, max_locals)?,
            stack: OperandStack::from_snapshot(&snapshot.stack, max_stack)?,
        })
    }
}

/// Builds the method entry frame (JRX-M2-007 §6).
///
/// Parameter slots must fit `max_locals`; overflow is an explicit error,
/// never truncation or silent growth.
pub fn initialize_frame(context: &MethodContext) -> Result<FrameState, SemanticError> {
    let mut frame = FrameState::new(context.code.max_locals, context.code.max_stack);
    let mut slot: u16 = 0;
    if !context.is_static() {
        let this_type =
            if context.is_constructor() && context.class_context.class_name != "java/lang/Object" {
                VerificationType::UninitializedThis
            } else {
                VerificationType::object(context.class_context.class_name.clone())
            };
        frame.locals.write(slot, this_type)?;
        slot += 1;
    }
    for parameter in context.parameter_types() {
        let width = u16::try_from(parameter.slot_width()).unwrap_or(u16::MAX);
        // Explicit total-slot check for a clear diagnostic.
        if u32::from(slot) + u32::from(width) > u32::from(context.code.max_locals) {
            return Err(SemanticError::InvalidFrame {
                detail: format!(
                    "initial parameters need {} slots, max_locals is {}",
                    u32::from(slot) + u32::from(width),
                    context.code.max_locals
                ),
            });
        }
        frame.locals.write(slot, parameter)?;
        slot += width;
    }
    frame.locals.check_invariants()?;
    Ok(frame)
}

/// Builds the handler entry frame for one exception edge
/// (JRX-M2-007 §10.2–10.4). `catch_type_name` is the resolved catch
/// class; `None` (catch_type index 0) means `java/lang/Throwable`.
pub fn build_exceptional_frame(
    input: &FrameState,
    handler: &ExceptionHandler,
    source_offset: u32,
    catch_type_name: Option<&str>,
) -> Result<ExceptionalFrameState, SemanticError> {
    let exception_type = VerificationType::object(catch_type_name.unwrap_or("java/lang/Throwable"));
    let mut stack = OperandStack::new(input.stack.max_stack_slots());
    stack.push(StackValue::new(exception_type.clone()))?;
    Ok(ExceptionalFrameState {
        source_offset,
        handler_offset: u32::from(handler.handler_pc),
        frame: FrameState {
            locals: input.locals.clone(),
            stack,
        },
        exception_type,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::frame::context::MethodContext;
    use crate::semantic::input::adapt_method;
    use crate::semantic::locals::LocalVariableSlot;

    fn context_for(flags: u16, name: &str, descriptor: &str, max_locals: u16) -> MethodContext {
        let mut builder = ClassBuilder::minimal();
        builder.method(
            flags,
            name,
            descriptor,
            vec![(
                "Code".to_string(),
                code_payload(4, max_locals, &[0xB1], &[], &[]),
            )],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).unwrap();
        MethodContext::build(&input).unwrap()
    }

    #[test]
    fn static_initial_frame_places_parameters_from_zero() {
        let context = context_for(0x0009, "execute", "(JD)V", 8);
        let frame = initialize_frame(&context).unwrap();
        assert_eq!(
            frame.locals.slots()[0],
            LocalVariableSlot::Value(VerificationType::Long)
        );
        assert_eq!(frame.locals.slots()[1], LocalVariableSlot::SecondSlot);
        assert_eq!(
            frame.locals.slots()[2],
            LocalVariableSlot::Value(VerificationType::Double)
        );
        assert_eq!(frame.locals.slots()[3], LocalVariableSlot::SecondSlot);
        assert!(frame.stack.is_empty());
    }

    #[test]
    fn instance_initial_frame_has_this() {
        let context = context_for(0x0001, "m", "(I)V", 4);
        let frame = initialize_frame(&context).unwrap();
        assert_eq!(
            frame.locals.slots()[0],
            LocalVariableSlot::Value(VerificationType::object("Test"))
        );
        assert_eq!(
            frame.locals.slots()[1],
            LocalVariableSlot::Value(VerificationType::Integer)
        );
    }

    #[test]
    fn constructor_starts_with_uninitialized_this() {
        let context = context_for(0x0001, "<init>", "(I)V", 4);
        let frame = initialize_frame(&context).unwrap();
        assert_eq!(
            frame.locals.slots()[0],
            LocalVariableSlot::Value(VerificationType::UninitializedThis)
        );
        assert_eq!(
            frame.locals.slots()[1],
            LocalVariableSlot::Value(VerificationType::Integer)
        );
    }

    #[test]
    fn parameter_slots_must_fit_max_locals() {
        // this + int + long(2) + double(2) = 6 slots; max_locals 5 fails.
        let context = context_for(0x0001, "m", "(IJD)V", 5);
        let error = initialize_frame(&context).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-FRAME-001");
        let ok = context_for(0x0001, "m", "(IJD)V", 6);
        assert!(initialize_frame(&ok).is_ok());
        // Static without this fits one slot less.
        let static_ok = context_for(0x0009, "m", "(IJD)V", 5);
        assert!(initialize_frame(&static_ok).is_ok());
    }

    #[test]
    fn snapshot_round_trip_preserves_everything() {
        let context = context_for(0x0001, "<init>", "(JDLjava/lang/String;)V", 8);
        let mut frame = initialize_frame(&context).unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::Integer))
            .unwrap();
        let snapshot = frame.snapshot();
        let restored = FrameState::restore(&snapshot, 8, 4).unwrap();
        assert_eq!(restored, frame);
        // Wrong capacities are rejected.
        assert!(FrameState::restore(&snapshot, 7, 4).is_err());
        assert!(FrameState::restore(&snapshot, 8, 0).is_err());
    }

    #[test]
    fn exceptional_frame_keeps_input_locals_and_single_exception() {
        let context = context_for(0x0001, "m", "()V", 4);
        let mut input = initialize_frame(&context).unwrap();
        input
            .stack
            .push(StackValue::new(VerificationType::Integer))
            .unwrap();
        input
            .stack
            .push(StackValue::new(VerificationType::Long))
            .unwrap();
        let handler = ExceptionHandler {
            start_pc: 0,
            end_pc: 4,
            handler_pc: 4,
            catch_type: None,
        };
        let exceptional = build_exceptional_frame(&input, &handler, 2, None).unwrap();
        // Locals are the INPUT locals, not a post-instruction state.
        assert_eq!(exceptional.frame.locals, input.locals);
        // Stack holds exactly the exception reference, nothing else.
        assert_eq!(exceptional.frame.stack.value_count(), 1);
        assert_eq!(
            exceptional.exception_type,
            VerificationType::object("java/lang/Throwable")
        );
        assert_eq!(exceptional.source_offset, 2);
        assert_eq!(exceptional.handler_offset, 4);
        // Named catch type is used when present.
        let typed =
            build_exceptional_frame(&input, &handler, 2, Some("java/lang/RuntimeException"))
                .unwrap();
        assert_eq!(
            typed.exception_type,
            VerificationType::object("java/lang/RuntimeException")
        );
    }

    #[test]
    fn exceptional_frame_requires_stack_capacity() {
        let mut input = FrameState::new(1, 0);
        input.locals.write(0, VerificationType::Integer).unwrap();
        let handler = ExceptionHandler {
            start_pc: 0,
            end_pc: 1,
            handler_pc: 1,
            catch_type: None,
        };
        let error = build_exceptional_frame(&input, &handler, 0, None).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACK-002");
    }
}
