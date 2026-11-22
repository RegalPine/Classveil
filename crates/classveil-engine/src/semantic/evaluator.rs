//! Semantic evaluator (JRX-M2-001 §10, JRX-M2-006 §4, JRX-M2-007 §7).
//!
//! Applies instruction semantics to an abstract frame: input type
//! checks, stack effects, local effects, control successors and
//! exception edges. Never executes target code; every transition works
//! on a copy so failures leave the input frame untouched (invariant A).
//! Descriptor-driven instructions are resolved in the next stage.

use crate::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use crate::classfile::code::ExceptionHandler;
use crate::classfile::constant_pool::ConstantPool;

use super::effect::{check_input, resolve_fixed};
use super::error::SemanticError;
use super::frame::context::{MethodContext, MethodReturnType};
use super::frame::state::{
    ExceptionalFrameState, FrameState, NormalSuccessorState, build_exceptional_frame,
};
use super::instruction::registry::{ControlContract, ExceptionContract, semantic_definition};
use super::stack::StackOperation;
use super::types::compatibility::{CompatibilityResult, is_assignable};
use super::types::{ClassHierarchy, VerificationType};

/// Outcome of evaluating one instruction (JRX-M2-007 §7.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionResult {
    /// Frame at the next instruction, when control falls through.
    pub fall_through: Option<FrameState>,
    /// Branch/switch target frames.
    pub branch_successors: Vec<NormalSuccessorState>,
    /// Exception handler entry frames for this instruction.
    pub exceptional: Vec<ExceptionalFrameState>,
}

/// Local variable instruction family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LocalClass {
    Int,
    Long,
    Float,
    Double,
    Ref,
}

/// Static evaluator bound to one method context.
pub struct Evaluator<'a> {
    context: &'a MethodContext,
    hierarchy: &'a dyn ClassHierarchy,
    pool: &'a ConstantPool,
    exception_table: &'a [ExceptionHandler],
}

impl<'a> Evaluator<'a> {
    /// Binds the evaluator to method metadata.
    pub fn new(
        context: &'a MethodContext,
        hierarchy: &'a dyn ClassHierarchy,
        pool: &'a ConstantPool,
        exception_table: &'a [ExceptionHandler],
    ) -> Self {
        Self {
            context,
            hierarchy,
            pool,
            exception_table,
        }
    }

    /// Evaluates one decoded instruction against the input frame.
    pub fn evaluate(
        &self,
        instruction: &RawInstruction,
        frame: &FrameState,
    ) -> Result<TransitionResult, SemanticError> {
        let definition =
            semantic_definition(instruction.opcode).ok_or(SemanticError::UndefinedOpcode {
                opcode: instruction.opcode,
            })?;
        let major = self.context.class_context.version.major;
        if major < definition.version.minimum_major {
            return Err(SemanticError::VersionConstraint {
                detail: format!(
                    "{} requires major >= {}, class is {major}",
                    definition.mnemonic, definition.version.minimum_major
                ),
            });
        }
        if let Some(maximum) = definition.version.maximum_major
            && major > maximum
        {
            return Err(SemanticError::VersionConstraint {
                detail: format!(
                    "{} not allowed at major {major} (max {maximum})",
                    definition.mnemonic
                ),
            });
        }
        if definition.legacy_unsupported {
            return Err(SemanticError::Unsupported {
                feature: format!("legacy subroutine semantics ({})", definition.mnemonic),
            });
        }

        // Atomicity: all mutations happen on a copy.
        let mut next = frame.clone();
        let mut popped: Vec<VerificationType> = Vec::new();

        match instruction.opcode {
            // wide delegates to the modified instruction (M1 decoded it).
            0xC4 => self.evaluate_wide(instruction, &mut next)?,
            // Local loads.
            0x15..=0x2D => {
                let (class, index) = load_spec(instruction)?;
                let value = self.read_local(&next, class, index)?;
                next.stack.push(value.into())?;
            }
            // Local stores.
            0x36..=0x4E => {
                let (class, index) = store_spec(instruction)?;
                let value = self.pop_checked(&mut next, class, definition.mnemonic)?;
                next.locals.write(index, value)?;
            }
            // iinc.
            0x84 => {
                let index = match &instruction.operands {
                    InstructionOperands::Iinc { index, .. } => u16::from(*index),
                    _ => {
                        return Err(SemanticError::InvalidOperand {
                            detail: "iinc without Iinc operands".to_string(),
                        });
                    }
                };
                next.locals.increment(index)?;
            }
            // Stack permutations.
            0x57..=0x5F => {
                let operation = permutation_operation(instruction.opcode);
                next.stack.apply(operation)?;
            }
            _ => {
                if let Some(effect) = resolve_fixed(instruction.opcode) {
                    if next.stack.value_count() < effect.inputs.len() {
                        return Err(SemanticError::StackUnderflow {
                            needed: u32::try_from(effect.inputs.len()).unwrap_or(u32::MAX),
                            available: u32::try_from(next.stack.value_count()).unwrap_or(u32::MAX),
                        });
                    }
                    for constraint in effect.inputs.iter().rev() {
                        let value = next.stack.pop()?;
                        check_input(constraint, &value.value_type, definition.mnemonic)?;
                        popped.push(value.value_type);
                    }
                    for output in &effect.outputs {
                        next.stack.push(output.clone().into())?;
                    }
                } else {
                    // Descriptor-driven / object lifecycle / array / ldc
                    // semantics are resolved in the next M2 stage.
                    return Err(SemanticError::Unsupported {
                        feature: format!(
                            "{} semantics not yet resolved (descriptor-driven stage)",
                            definition.mnemonic
                        ),
                    });
                }
            }
        }

        let mut result = TransitionResult {
            fall_through: None,
            branch_successors: Vec::new(),
            exceptional: Vec::new(),
        };
        match definition.control {
            ControlContract::FallThrough => result.fall_through = Some(next),
            ControlContract::ConditionalBranch => {
                let target = self.single_target(instruction)?;
                result.fall_through = Some(next.clone());
                result.branch_successors.push(NormalSuccessorState {
                    target,
                    frame: next,
                });
            }
            ControlContract::UnconditionalBranch => {
                let target = self.single_target(instruction)?;
                result.branch_successors.push(NormalSuccessorState {
                    target,
                    frame: next,
                });
            }
            ControlContract::Switch => {
                for target in instruction.operands.branch_targets(instruction.offset) {
                    let target = self.check_target(target)?;
                    result.branch_successors.push(NormalSuccessorState {
                        target,
                        frame: next.clone(),
                    });
                }
            }
            ControlContract::Return => {
                self.check_return(instruction.opcode, &next, &popped)?;
            }
            ControlContract::Throw => {
                let thrown = popped.last().cloned().unwrap_or(VerificationType::Null);
                let throwable = VerificationType::object("java/lang/Throwable");
                match is_assignable(&thrown, &throwable, self.hierarchy) {
                    CompatibilityResult::Compatible => {}
                    CompatibilityResult::Incompatible => {
                        return Err(SemanticError::TypeMismatch {
                            expected: throwable.describe(),
                            found: thrown.describe(),
                        });
                    }
                    CompatibilityResult::Unknown => {
                        return Err(SemanticError::MetadataMissing {
                            detail: format!("throwable relation of {}", thrown.describe()),
                        });
                    }
                }
            }
            ControlContract::Subroutine => {
                return Err(SemanticError::Unsupported {
                    feature: "subroutine control".to_string(),
                });
            }
        }

        // Exception edges use the INPUT frame (JRX-M2-007 §10.2).
        if definition.exception != ExceptionContract::NoExceptionalTransfer {
            for handler in self.exception_table {
                let offset = instruction.offset;
                if u32::from(handler.start_pc) <= offset && offset < u32::from(handler.end_pc) {
                    let catch_name = handler
                        .catch_type
                        .and_then(|index| self.pool.class_name(index));
                    result
                        .exceptional
                        .push(build_exceptional_frame(frame, handler, offset, catch_name)?);
                }
            }
        }
        Ok(result)
    }

    fn evaluate_wide(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        match &instruction.operands {
            InstructionOperands::WideLocal {
                modified_opcode,
                index,
            } => match modified_opcode {
                0x15..=0x19 => {
                    let class = load_class(*modified_opcode).ok_or_else(|| {
                        SemanticError::InvalidOperand {
                            detail: "wide modifies a non-load opcode".to_string(),
                        }
                    })?;
                    let value = self.read_local(next, class, *index)?;
                    next.stack.push(value.into())?;
                    Ok(())
                }
                0x36..=0x3A => {
                    let class = store_class(*modified_opcode).ok_or_else(|| {
                        SemanticError::InvalidOperand {
                            detail: "wide modifies a non-store opcode".to_string(),
                        }
                    })?;
                    let value = self.pop_checked(next, class, "wide store")?;
                    next.locals.write(*index, value)?;
                    Ok(())
                }
                0xA9 => Err(SemanticError::Unsupported {
                    feature: "wide ret (legacy subroutine)".to_string(),
                }),
                _ => Err(SemanticError::InvalidOperand {
                    detail: format!("wide modifies unsupported opcode 0x{modified_opcode:02X}"),
                }),
            },
            InstructionOperands::WideIinc { index, .. } => {
                next.locals.increment(*index)?;
                Ok(())
            }
            _ => Err(SemanticError::InvalidOperand {
                detail: "wide without wide operands".to_string(),
            }),
        }
    }

    fn read_local(
        &self,
        frame: &FrameState,
        class: LocalClass,
        index: u16,
    ) -> Result<VerificationType, SemanticError> {
        match class {
            LocalClass::Int => {
                expect_local(frame.locals.read(index)?, &VerificationType::Integer, index)
            }
            LocalClass::Long => {
                let value = frame.locals.read_category2(index)?;
                expect_local(value, &VerificationType::Long, index)
            }
            LocalClass::Float => {
                expect_local(frame.locals.read(index)?, &VerificationType::Float, index)
            }
            LocalClass::Double => {
                let value = frame.locals.read_category2(index)?;
                expect_local(value, &VerificationType::Double, index)
            }
            LocalClass::Ref => {
                let value = frame.locals.read(index)?;
                if is_reference_like(value) {
                    Ok(value.clone())
                } else {
                    Err(SemanticError::LocalTypeMismatch {
                        index: u32::from(index),
                        expected: "reference".to_string(),
                        found: value.describe(),
                    })
                }
            }
        }
    }

    fn pop_checked(
        &self,
        frame: &mut FrameState,
        class: LocalClass,
        mnemonic: &str,
    ) -> Result<VerificationType, SemanticError> {
        let value = frame.stack.pop()?.value_type;
        let ok = match class {
            LocalClass::Int => value == VerificationType::Integer,
            LocalClass::Long => value == VerificationType::Long,
            LocalClass::Float => value == VerificationType::Float,
            LocalClass::Double => value == VerificationType::Double,
            LocalClass::Ref => is_reference_like(&value),
        };
        if ok {
            Ok(value)
        } else {
            Err(SemanticError::StackTypeMismatch {
                expected: format!("{class:?} ({mnemonic})"),
                found: value.describe(),
            })
        }
    }

    fn single_target(&self, instruction: &RawInstruction) -> Result<u32, SemanticError> {
        let targets = instruction.operands.branch_targets(instruction.offset);
        let target = targets
            .first()
            .copied()
            .ok_or_else(|| SemanticError::InvalidOperand {
                detail: format!("{} without branch operand", instruction.mnemonic),
            })?;
        self.check_target(target)
    }

    fn check_target(&self, target: i64) -> Result<u32, SemanticError> {
        if target < 0 || target >= i64::from(self.context.code.code_length) {
            return Err(SemanticError::InvalidOperand {
                detail: format!("branch target {target} outside code"),
            });
        }
        Ok(u32::try_from(target).unwrap_or(u32::MAX))
    }

    fn check_return(
        &self,
        opcode: u8,
        next: &FrameState,
        popped: &[VerificationType],
    ) -> Result<(), SemanticError> {
        if !next.stack.is_empty() {
            return Err(SemanticError::InvalidFrame {
                detail: "operand stack must be empty at method return".to_string(),
            });
        }
        let declared = &self.context.return_type;
        let mismatch = |expected: &str, found: &str| SemanticError::TypeMismatch {
            expected: expected.to_string(),
            found: found.to_string(),
        };
        match opcode {
            0xB1 => {
                if *declared != MethodReturnType::Void {
                    return Err(mismatch("void return", "value return type"));
                }
            }
            0xAC..=0xAF => {
                let expected = match opcode {
                    0xAC => VerificationType::Integer,
                    0xAD => VerificationType::Long,
                    0xAE => VerificationType::Float,
                    _ => VerificationType::Double,
                };
                if *declared != MethodReturnType::Value(expected.clone()) {
                    return Err(mismatch(&expected.describe(), &format!("{declared:?}")));
                }
            }
            0xB0 => {
                let MethodReturnType::Value(target) = declared else {
                    return Err(mismatch("reference return type", "void/primitive"));
                };
                let returned = popped.last().cloned().unwrap_or(VerificationType::Null);
                match is_assignable(&returned, target, self.hierarchy) {
                    CompatibilityResult::Compatible => {}
                    CompatibilityResult::Incompatible => {
                        return Err(mismatch(&target.describe(), &returned.describe()));
                    }
                    CompatibilityResult::Unknown => {
                        return Err(SemanticError::MetadataMissing {
                            detail: format!(
                                "return compatibility {} -> {}",
                                returned.describe(),
                                target.describe()
                            ),
                        });
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn expect_local(
    value: &VerificationType,
    expected: &VerificationType,
    index: u16,
) -> Result<VerificationType, SemanticError> {
    if value == expected {
        Ok(value.clone())
    } else {
        Err(SemanticError::LocalTypeMismatch {
            index: u32::from(index),
            expected: expected.describe(),
            found: value.describe(),
        })
    }
}

/// References usable by aload/astore/monitors: initialized references,
/// null, uninitialized values and legacy return addresses.
fn is_reference_like(value: &VerificationType) -> bool {
    matches!(
        value,
        VerificationType::Object(_)
            | VerificationType::Null
            | VerificationType::Uninitialized(_)
            | VerificationType::UninitializedThis
            | VerificationType::ReturnAddress
    )
}

fn load_class(opcode: u8) -> Option<LocalClass> {
    match opcode {
        0x15 => Some(LocalClass::Int),
        0x16 => Some(LocalClass::Long),
        0x17 => Some(LocalClass::Float),
        0x18 => Some(LocalClass::Double),
        0x19 => Some(LocalClass::Ref),
        _ => None,
    }
}

fn store_class(opcode: u8) -> Option<LocalClass> {
    match opcode {
        0x36 => Some(LocalClass::Int),
        0x37 => Some(LocalClass::Long),
        0x38 => Some(LocalClass::Float),
        0x39 => Some(LocalClass::Double),
        0x3A => Some(LocalClass::Ref),
        _ => None,
    }
}

fn load_spec(instruction: &RawInstruction) -> Result<(LocalClass, u16), SemanticError> {
    let opcode = instruction.opcode;
    let class = match opcode {
        0x15 => LocalClass::Int,
        0x16 => LocalClass::Long,
        0x17 => LocalClass::Float,
        0x18 => LocalClass::Double,
        0x19 => LocalClass::Ref,
        0x1A..=0x1D => return Ok((LocalClass::Int, u16::from(opcode - 0x1A))),
        0x1E..=0x21 => return Ok((LocalClass::Long, u16::from(opcode - 0x1E))),
        0x22..=0x25 => return Ok((LocalClass::Float, u16::from(opcode - 0x22))),
        0x26..=0x29 => return Ok((LocalClass::Double, u16::from(opcode - 0x26))),
        0x2A..=0x2D => return Ok((LocalClass::Ref, u16::from(opcode - 0x2A))),
        _ => {
            return Err(SemanticError::InvalidOperand {
                detail: "not a load opcode".to_string(),
            });
        }
    };
    match &instruction.operands {
        InstructionOperands::Local(index) => Ok((class, u16::from(*index))),
        _ => Err(SemanticError::InvalidOperand {
            detail: format!("{} without local operand", instruction.mnemonic),
        }),
    }
}

fn store_spec(instruction: &RawInstruction) -> Result<(LocalClass, u16), SemanticError> {
    let opcode = instruction.opcode;
    let class = match opcode {
        0x36 => LocalClass::Int,
        0x37 => LocalClass::Long,
        0x38 => LocalClass::Float,
        0x39 => LocalClass::Double,
        0x3A => LocalClass::Ref,
        0x3B..=0x3E => return Ok((LocalClass::Int, u16::from(opcode - 0x3B))),
        0x3F..=0x42 => return Ok((LocalClass::Long, u16::from(opcode - 0x3F))),
        0x43..=0x46 => return Ok((LocalClass::Float, u16::from(opcode - 0x43))),
        0x47..=0x4A => return Ok((LocalClass::Double, u16::from(opcode - 0x47))),
        0x4B..=0x4E => return Ok((LocalClass::Ref, u16::from(opcode - 0x4B))),
        _ => {
            return Err(SemanticError::InvalidOperand {
                detail: "not a store opcode".to_string(),
            });
        }
    };
    match &instruction.operands {
        InstructionOperands::Local(index) => Ok((class, u16::from(*index))),
        _ => Err(SemanticError::InvalidOperand {
            detail: format!("{} without local operand", instruction.mnemonic),
        }),
    }
}

fn permutation_operation(opcode: u8) -> StackOperation {
    match opcode {
        0x57 => StackOperation::Pop,
        0x58 => StackOperation::Pop2,
        0x59 => StackOperation::Dup,
        0x5A => StackOperation::DupX1,
        0x5B => StackOperation::DupX2,
        0x5C => StackOperation::Dup2,
        0x5D => StackOperation::Dup2X1,
        0x5E => StackOperation::Dup2X2,
        _ => StackOperation::Swap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::frame::state::initialize_frame;
    use crate::semantic::input::adapt_method;
    use crate::semantic::stack::StackValue;
    use crate::semantic::types::hierarchy::BuiltinHierarchy;
    use VerificationType::{Double, Float, Integer, Long, Null};

    struct Fixture {
        context: MethodContext,
        hierarchy: BuiltinHierarchy,
        class: crate::classfile::structure::ClassFile,
    }

    fn fixture(
        flags: u16,
        name: &str,
        descriptor: &str,
        max_stack: u16,
        max_locals: u16,
    ) -> Fixture {
        // 31 nops + return: branch targets up to offset 31 stay in range.
        let mut body = vec![0x00; 31];
        body.push(0xB1);
        let mut builder = ClassBuilder::minimal();
        builder.method(
            flags,
            name,
            descriptor,
            vec![(
                "Code".to_string(),
                code_payload(max_stack, max_locals, &body, &[], &[]),
            )],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).unwrap();
        let context = MethodContext::build(&input).unwrap();
        let hierarchy = BuiltinHierarchy::with_class_file(&class);
        Fixture {
            context,
            hierarchy,
            class,
        }
    }

    fn instruction(offset: u32, opcode: u8, operands: InstructionOperands) -> RawInstruction {
        let definition = semantic_definition(opcode).unwrap();
        RawInstruction {
            offset,
            opcode,
            mnemonic: definition.mnemonic,
            length: 1,
            operand_bytes: Vec::new(),
            operands,
        }
    }

    fn evaluate(
        fixture: &Fixture,
        instruction: &RawInstruction,
        frame: &FrameState,
        handlers: &[ExceptionHandler],
    ) -> Result<TransitionResult, SemanticError> {
        Evaluator::new(
            &fixture.context,
            &fixture.hierarchy,
            &fixture.class.constant_pool,
            handlers,
        )
        .evaluate(instruction, frame)
    }

    #[test]
    fn constant_and_arithmetic_sequence() {
        let f = fixture(0x0009, "m", "()I", 4, 0);
        let frame = initialize_frame(&f.context).unwrap();
        let iconst = instruction(0, 0x04, InstructionOperands::None);
        let result = evaluate(&f, &iconst, &frame, &[]).unwrap();
        let frame1 = result.fall_through.unwrap();
        assert_eq!(frame1.stack.peek().unwrap().value_type, Integer);
        let iconst2 = instruction(1, 0x05, InstructionOperands::None);
        let frame2 = evaluate(&f, &iconst2, &frame1, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let iadd = instruction(2, 0x60, InstructionOperands::None);
        let frame3 = evaluate(&f, &iadd, &frame2, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(frame3.stack.value_count(), 1);
        assert_eq!(frame3.stack.peek().unwrap().value_type, Integer);
        // iadd with floats fails without touching the input.
        let mut bad = frame2.clone();
        bad.stack.clear();
        bad.stack.push(StackValue::new(Float)).unwrap();
        bad.stack.push(StackValue::new(Float)).unwrap();
        let before = bad.snapshot();
        assert!(evaluate(&f, &iadd, &bad, &[]).is_err());
        assert_eq!(bad.snapshot(), before);
    }

    #[test]
    fn loads_and_stores_check_types() {
        let f = fixture(0x0009, "m", "(I)V", 4, 4);
        let mut frame = initialize_frame(&f.context).unwrap();
        // iload_0 pushes Integer.
        let iload = instruction(0, 0x1A, InstructionOperands::None);
        let after = evaluate(&f, &iload, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
        // istore_1 pops it into slot 1.
        let istore = instruction(1, 0x3C, InstructionOperands::None);
        let stored = evaluate(&f, &istore, &after, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(stored.locals.read(1).unwrap(), &Integer);
        assert!(stored.stack.is_empty());
        // lload on an Integer slot fails.
        let lload = instruction(2, 0x1E, InstructionOperands::None);
        assert!(evaluate(&f, &lload, &stored, &[]).is_err());
        // astore accepts references.
        frame
            .locals
            .write(2, VerificationType::object("java/lang/String"))
            .unwrap();
        let aload = instruction(3, 0x2C, InstructionOperands::None);
        let loaded = evaluate(&f, &aload, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let astore = instruction(4, 0x4D, InstructionOperands::None);
        assert!(evaluate(&f, &astore, &loaded, &[]).is_ok());
        // astore rejects primitives.
        let mut int_frame = frame.clone();
        int_frame.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &astore, &int_frame, &[]).is_err());
    }

    #[test]
    fn wide_load_store_and_iinc() {
        let f = fixture(0x0009, "m", "()V", 4, 300);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.locals.write(299, Integer).unwrap();
        let wide_load = instruction(
            0,
            0xC4,
            InstructionOperands::WideLocal {
                modified_opcode: 0x15,
                index: 299,
            },
        );
        let loaded = evaluate(&f, &wide_load, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(loaded.stack.peek().unwrap().value_type, Integer);
        let wide_iinc = instruction(
            4,
            0xC4,
            InstructionOperands::WideIinc {
                index: 299,
                constant: 1,
            },
        );
        assert!(evaluate(&f, &wide_iinc, &loaded, &[]).is_ok());
        let wide_ret = instruction(
            8,
            0xC4,
            InstructionOperands::WideLocal {
                modified_opcode: 0xA9,
                index: 0,
            },
        );
        let error = evaluate(&f, &wide_ret, &frame, &[]).unwrap_err();
        assert!(error.is_uncertainty());
    }

    #[test]
    fn iinc_requires_integer_local() {
        let f = fixture(0x0009, "m", "()V", 4, 4);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.locals.write(0, Float).unwrap();
        let iinc = instruction(
            0,
            0x84,
            InstructionOperands::Iinc {
                index: 0,
                constant: 1,
            },
        );
        assert_eq!(
            evaluate(&f, &iinc, &frame, &[]).unwrap_err().code(),
            "CV-SEM-LOCAL-002"
        );
    }

    #[test]
    fn conditional_branch_has_two_successors() {
        let f = fixture(0x0009, "m", "()V", 4, 0);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let ifeq = instruction(0, 0x99, InstructionOperands::Branch(7));
        let result = evaluate(&f, &ifeq, &frame, &[]).unwrap();
        assert!(result.fall_through.is_some());
        assert_eq!(result.branch_successors.len(), 1);
        assert_eq!(result.branch_successors[0].target, 7);
        assert!(result.branch_successors[0].frame.stack.is_empty());
        // Out-of-range target rejected.
        let bad = instruction(0, 0x99, InstructionOperands::Branch(100));
        assert!(evaluate(&f, &bad, &frame, &[]).is_err());
    }

    #[test]
    fn goto_and_switch_have_no_fall_through() {
        let f = fixture(0x0009, "m", "()V", 4, 0);
        let frame = initialize_frame(&f.context).unwrap();
        let goto = instruction(0, 0xA7, InstructionOperands::Branch(5));
        let result = evaluate(&f, &goto, &frame, &[]).unwrap();
        assert!(result.fall_through.is_none());
        assert_eq!(result.branch_successors[0].target, 5);
        let mut switch_frame = frame.clone();
        switch_frame.stack.push(StackValue::new(Integer)).unwrap();
        let switch = instruction(
            0,
            0xAA,
            InstructionOperands::TableSwitch {
                default: 20,
                low: 0,
                high: 1,
                offsets: vec![10, 15],
            },
        );
        let result = evaluate(&f, &switch, &switch_frame, &[]).unwrap();
        assert!(result.fall_through.is_none());
        let targets: Vec<u32> = result.branch_successors.iter().map(|s| s.target).collect();
        assert_eq!(targets, vec![20, 10, 15]);
    }

    #[test]
    fn return_rules_enforce_descriptor_and_empty_stack() {
        let f = fixture(0x0009, "m", "()I", 4, 0);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let ireturn = instruction(0, 0xAC, InstructionOperands::None);
        assert!(evaluate(&f, &ireturn, &frame, &[]).is_ok());
        // Extra values below the return value are rejected.
        let mut extra = frame.clone();
        extra.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &ireturn, &extra, &[]).is_err());
        // Wrong return type.
        let void_f = fixture(0x0009, "m", "()V", 4, 0);
        assert!(evaluate(&void_f, &ireturn, &frame, &[]).is_err());
        // areturn assignability.
        let obj_f = fixture(0x0009, "m", "()Ljava/lang/Object;", 4, 0);
        let mut str_frame = initialize_frame(&obj_f.context).unwrap();
        str_frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        let areturn = instruction(0, 0xB0, InstructionOperands::None);
        assert!(evaluate(&obj_f, &areturn, &str_frame, &[]).is_ok());
        let str_f = fixture(0x0009, "m", "()Ljava/lang/String;", 4, 0);
        let mut obj_frame = initialize_frame(&str_f.context).unwrap();
        obj_frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/Object",
            )))
            .unwrap();
        assert!(evaluate(&str_f, &areturn, &obj_frame, &[]).is_err());
        // Null is assignable to any reference return.
        let mut null_frame = initialize_frame(&str_f.context).unwrap();
        null_frame.stack.push(StackValue::new(Null)).unwrap();
        assert!(evaluate(&str_f, &areturn, &null_frame, &[]).is_ok());
    }

    #[test]
    fn athrow_checks_throwable_and_builds_handler_edges() {
        let f = fixture(0x0009, "m", "()V", 4, 1);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/RuntimeException",
            )))
            .unwrap();
        let athrow = instruction(2, 0xBF, InstructionOperands::None);
        let handlers = vec![ExceptionHandler {
            start_pc: 0,
            end_pc: 4,
            handler_pc: 4,
            catch_type: None,
        }];
        let result = evaluate(&f, &athrow, &frame, &handlers).unwrap();
        assert!(result.fall_through.is_none());
        assert_eq!(result.exceptional.len(), 1);
        assert_eq!(result.exceptional[0].handler_offset, 4);
        // Integer cannot be thrown.
        let mut bad = frame.clone();
        bad.stack.clear();
        bad.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &athrow, &bad, &handlers).is_err());
    }

    #[test]
    fn exception_edges_use_input_frame_for_may_throw_instructions() {
        let f = fixture(0x0009, "m", "()V", 4, 1);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.locals.write(0, Integer).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let idiv = instruction(2, 0x6C, InstructionOperands::None);
        let handlers = vec![ExceptionHandler {
            start_pc: 0,
            end_pc: 8,
            handler_pc: 8,
            catch_type: None,
        }];
        let result = evaluate(&f, &idiv, &frame, &handlers).unwrap();
        assert_eq!(result.exceptional.len(), 1);
        let handler_frame = &result.exceptional[0].frame;
        // Handler locals equal the INPUT locals; stack has only the exception.
        assert_eq!(handler_frame.locals, frame.locals);
        assert_eq!(handler_frame.stack.value_count(), 1);
        assert_eq!(
            handler_frame.stack.peek().unwrap().value_type,
            VerificationType::object("java/lang/Throwable")
        );
        // Non-throwing instructions produce no exception edges.
        let iconst = instruction(2, 0x04, InstructionOperands::None);
        assert!(
            evaluate(&f, &iconst, &frame, &handlers)
                .unwrap()
                .exceptional
                .is_empty()
        );
    }

    #[test]
    fn version_and_legacy_gates() {
        let f = fixture(0x0009, "m", "()V", 4, 0);
        let frame = initialize_frame(&f.context).unwrap();
        // invokedynamic requires major >= 51; fixture is 52 so use jsr gate.
        let jsr = instruction(0, 0xA8, InstructionOperands::Branch(4));
        let error = evaluate(&f, &jsr, &frame, &[]).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-INST-002"); // major 52 > max 50
        let ret = instruction(0, 0xA9, InstructionOperands::Local(0));
        assert!(evaluate(&f, &ret, &frame, &[]).is_err());
        // Reserved opcode.
        let reserved = RawInstruction {
            offset: 0,
            opcode: 0xCA,
            mnemonic: "breakpoint",
            length: 1,
            operand_bytes: Vec::new(),
            operands: InstructionOperands::Reserved,
        };
        assert_eq!(
            evaluate(&f, &reserved, &frame, &[]).unwrap_err().code(),
            "CV-SEM-INST-003"
        );
    }

    #[test]
    fn monitor_requires_reference() {
        let f = fixture(0x0009, "m", "()V", 4, 0);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let enter = instruction(0, 0xC2, InstructionOperands::None);
        assert!(evaluate(&f, &enter, &frame, &[]).is_err());
        frame.stack.clear();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/Object",
            )))
            .unwrap();
        assert!(evaluate(&f, &enter, &frame, &[]).is_ok());
    }

    #[test]
    fn dup_family_via_evaluator() {
        let f = fixture(0x0009, "m", "()V", 8, 0);
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        frame.stack.push(StackValue::new(Float)).unwrap();
        let dup_x1 = instruction(0, 0x5A, InstructionOperands::None);
        let after = evaluate(&f, &dup_x1, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let types: Vec<VerificationType> = after
            .stack
            .values()
            .iter()
            .map(|v| v.value_type.clone())
            .collect();
        assert_eq!(types, vec![Float, Integer, Float]);
    }

    #[test]
    fn long_double_flow_through_arithmetic() {
        let f = fixture(0x0009, "m", "()D", 8, 0);
        let frame = initialize_frame(&f.context).unwrap();
        let dconst = instruction(0, 0x0E, InstructionOperands::None);
        let one = evaluate(&f, &dconst, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let two = evaluate(&f, &dconst, &one, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(two.stack.slot_count(), 4);
        let dadd = instruction(1, 0x63, InstructionOperands::None);
        let sum = evaluate(&f, &dadd, &two, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(sum.stack.value_count(), 1);
        assert_eq!(sum.stack.peek().unwrap().value_type, Double);
        let dreturn = instruction(2, 0xAF, InstructionOperands::None);
        assert!(evaluate(&f, &dreturn, &sum, &[]).is_ok());
        let lcmp_frame = {
            let mut lf = initialize_frame(&f.context).unwrap();
            lf.stack.push(StackValue::new(Long)).unwrap();
            lf.stack.push(StackValue::new(Long)).unwrap();
            lf
        };
        let lcmp = instruction(3, 0x94, InstructionOperands::None);
        let compared = evaluate(&f, &lcmp, &lcmp_frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(compared.stack.peek().unwrap().value_type, Integer);
    }
}
