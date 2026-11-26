//! Semantic evaluator (JRX-M2-001 §10, JRX-M2-006 §4, JRX-M2-007 §7).
//!
//! Applies instruction semantics to an abstract frame: input type
//! checks, stack effects, local effects, control successors and
//! exception edges. Never executes target code; every transition works
//! on a copy so failures leave the input frame untouched (invariant A).
//! Descriptor-driven instructions resolve through the constant pool;
//! object lifecycle follows JVMS 4.10.1.9 (new / invokespecial `<init>`).

use crate::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use crate::classfile::code::ExceptionHandler;
use crate::classfile::constant_pool::{ConstantPool, ConstantPoolIndex};
use crate::classfile::descriptor::parse_field_descriptor;

use super::effect::{
    MethodInvocation, check_input, resolve_dynamic_call, resolve_field, resolve_fixed,
    resolve_loadable, resolve_method,
};
use super::error::SemanticError;
use super::frame::context::{MethodContext, MethodReturnType};
use super::frame::state::{
    ExceptionalFrameState, FrameState, NormalSuccessorState, build_exceptional_frame,
};
use super::instruction::registry::{ControlContract, ExceptionContract, semantic_definition};
use super::locals::LocalVariableSlot;
use super::stack::StackOperation;
use super::types::compatibility::{CompatibilityResult, is_assignable};
use super::types::{ClassHierarchy, ObjectType, UninitializedObject, VerificationType};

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
            // Constant pool loads (ldc/ldc_w/ldc2_w, condy included).
            0x12..=0x14 => self.evaluate_ldc(instruction, &mut next)?,
            // Array element loads/stores.
            0x2E..=0x35 | 0x4F..=0x56 => self.evaluate_array_access(instruction, &mut next)?,
            0xBE => self.evaluate_arraylength(&mut next)?,
            // Field access (descriptor-driven).
            0xB2..=0xB5 => self.evaluate_field(instruction, &mut next)?,
            // Method invocation (descriptor-driven).
            0xB6..=0xBA => self.evaluate_invoke(instruction, &mut next)?,
            // Object creation and type checks.
            0xBB => self.evaluate_new(instruction, &mut next)?,
            0xBC | 0xBD | 0xC5 => self.evaluate_array_creation(instruction, &mut next)?,
            0xC0 | 0xC1 => self.evaluate_type_check(instruction, &mut next)?,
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
                    // Defensive: every standard opcode has a handler above.
                    return Err(SemanticError::Unsupported {
                        feature: format!("{} semantics", definition.mnemonic),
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

    fn evaluate_ldc(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        let index = cp_index(instruction)?;
        let major = self.context.class_context.version.major;
        let value = resolve_loadable(self.pool, index, major, instruction.opcode == 0x14)?;
        next.stack.push(value.into())?;
        Ok(())
    }

    fn evaluate_field(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        let field = resolve_field(self.pool, cp_index(instruction)?)?;
        match instruction.opcode {
            0xB2 => next.stack.push(field.value_type.into())?,
            0xB3 => {
                let value = next.stack.pop()?.value_type;
                self.check_assignable(&value, &field.value_type, "putstatic")?;
            }
            0xB4 => {
                let receiver = next.stack.pop()?.value_type;
                self.check_initialized_reference(&receiver, "getfield")?;
                self.check_receiver(&receiver, &field.owner, "getfield")?;
                next.stack.push(field.value_type.into())?;
            }
            _ => {
                let value = next.stack.pop()?.value_type;
                let receiver = next.stack.pop()?.value_type;
                if receiver == VerificationType::UninitializedThis {
                    // JVMS 4.10.1.9: before initialization, putfield on
                    // `this` is limited to fields of the current class.
                    if !self.context.is_constructor()
                        || field.owner != self.context.class_context.class_name
                    {
                        return Err(SemanticError::TypeMismatch {
                            expected: "initialized receiver or own field of uninitializedThis"
                                .to_string(),
                            found: format!("putfield {}.{}", field.owner, field.name),
                        });
                    }
                } else {
                    self.check_initialized_reference(&receiver, "putfield")?;
                    self.check_receiver(&receiver, &field.owner, "putfield")?;
                }
                self.check_assignable(&value, &field.value_type, "putfield")?;
            }
        }
        Ok(())
    }

    fn evaluate_invoke(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        let opcode = instruction.opcode;
        let mnemonic = instruction.mnemonic;
        let invocation = match opcode {
            0xB9 => {
                let InstructionOperands::InvokeInterface { index, count, zero } =
                    &instruction.operands
                else {
                    return Err(SemanticError::InvalidOperand {
                        detail: "invokeinterface without interface operands".to_string(),
                    });
                };
                if *zero != 0 {
                    return Err(SemanticError::InvalidOperand {
                        detail: "invokeinterface reserved byte must be zero".to_string(),
                    });
                }
                let invocation = resolve_method(self.pool, *index)?;
                let slots: u32 = invocation
                    .parameters
                    .iter()
                    .map(VerificationType::slot_width)
                    .sum::<u32>()
                    + 1;
                if u32::from(*count) != slots {
                    return Err(SemanticError::InvalidOperand {
                        detail: format!(
                            "invokeinterface count {count} does not match argument slots {slots}"
                        ),
                    });
                }
                invocation
            }
            0xBA => {
                let InstructionOperands::InvokeDynamic { index, zero } = &instruction.operands
                else {
                    return Err(SemanticError::InvalidOperand {
                        detail: "invokedynamic without dynamic operands".to_string(),
                    });
                };
                if *zero != 0 {
                    return Err(SemanticError::InvalidOperand {
                        detail: "invokedynamic reserved bytes must be zero".to_string(),
                    });
                }
                resolve_dynamic_call(self.pool, *index)?
            }
            _ => resolve_method(self.pool, cp_index(instruction)?)?,
        };
        // Arguments are popped top-down, checked against the descriptor.
        for parameter in invocation.parameters.iter().rev() {
            let value = next.stack.pop()?.value_type;
            self.check_assignable(&value, parameter, mnemonic)?;
        }
        if opcode != 0xB8 && opcode != 0xBA {
            let receiver = next.stack.pop()?.value_type;
            if opcode == 0xB7 {
                self.evaluate_special_receiver(next, &receiver, &invocation)?;
            } else {
                self.check_initialized_reference(&receiver, mnemonic)?;
                if let Some(owner) = &invocation.owner {
                    self.check_receiver(&receiver, owner, mnemonic)?;
                }
            }
        }
        if let Some(return_type) = &invocation.return_type {
            next.stack.push(return_type.clone().into())?;
        }
        Ok(())
    }

    /// invokespecial receiver rules, including constructor initialization
    /// (JVMS 4.10.1.9, JRX-M2-005 §6.4–6.5).
    fn evaluate_special_receiver(
        &self,
        next: &mut FrameState,
        receiver: &VerificationType,
        invocation: &MethodInvocation,
    ) -> Result<(), SemanticError> {
        let owner = invocation.owner.as_deref().unwrap_or_default();
        if invocation.name != "<init>" {
            self.check_initialized_reference(receiver, "invokespecial")?;
            return self.check_receiver(receiver, owner, "invokespecial");
        }
        match receiver {
            VerificationType::Uninitialized(uninitialized) => {
                let expected = ObjectType::class(owner);
                if uninitialized.allocated_type != expected {
                    return Err(SemanticError::TypeMismatch {
                        expected: format!("<init> of {}", expected.to_descriptor()),
                        found: receiver.describe(),
                    });
                }
                let identity = VerificationType::Uninitialized(uninitialized.clone());
                replace_all(next, &identity, &VerificationType::Object(expected));
                Ok(())
            }
            VerificationType::UninitializedThis => {
                // super()/this(): only the current class or its direct
                // superclass initializer may consume uninitializedThis.
                let current = &self.context.class_context.class_name;
                let super_class = self.context.class_context.super_class.as_deref();
                if owner != current && Some(owner) != super_class {
                    return Err(SemanticError::TypeMismatch {
                        expected: "current class or direct superclass <init>".to_string(),
                        found: format!("{owner}.<init>"),
                    });
                }
                replace_all(
                    next,
                    &VerificationType::UninitializedThis,
                    &VerificationType::object(current.clone()),
                );
                Ok(())
            }
            _ => Err(SemanticError::TypeMismatch {
                expected: "uninitialized receiver for <init>".to_string(),
                found: receiver.describe(),
            }),
        }
    }

    fn evaluate_new(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        let index = cp_index(instruction)?;
        let name = self
            .pool
            .class_name(index)
            .ok_or_else(|| SemanticError::InvalidOperand {
                detail: format!("new class index {} does not resolve", index.0),
            })?;
        if name.starts_with('[') {
            return Err(SemanticError::InvalidOperand {
                detail: "new requires a class type, not an array descriptor".to_string(),
            });
        }
        if self.hierarchy.is_interface(name) == Some(true) {
            return Err(SemanticError::TypeMismatch {
                expected: "instantiable class".to_string(),
                found: format!("interface {name}"),
            });
        }
        // Abstract classes outside the metadata index cannot be decided
        // here; the check is limited to known facts (open-world policy).
        next.stack.push(
            VerificationType::Uninitialized(UninitializedObject {
                allocation_site: instruction.offset,
                allocated_type: ObjectType::class(name),
            })
            .into(),
        )?;
        Ok(())
    }

    fn evaluate_array_creation(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        match instruction.opcode {
            0xBC => {
                self.pop_exact(next, &VerificationType::Integer, "newarray")?;
                let InstructionOperands::NewArray(atype) = &instruction.operands else {
                    return Err(SemanticError::InvalidOperand {
                        detail: "newarray without type code".to_string(),
                    });
                };
                let component = match atype {
                    4 | 5 | 8 | 9 | 10 => VerificationType::Integer,
                    6 => VerificationType::Float,
                    7 => VerificationType::Double,
                    11 => VerificationType::Long,
                    _ => {
                        return Err(SemanticError::InvalidOperand {
                            detail: format!("newarray type code {atype} invalid"),
                        });
                    }
                };
                let array = ObjectType::array(component)
                    .expect("primitive components are valid array components");
                next.stack.push(VerificationType::Object(array).into())?;
            }
            0xBD => {
                self.pop_exact(next, &VerificationType::Integer, "anewarray")?;
                let name = self.type_name(instruction)?;
                let component = reference_type_from_name(&name)?;
                let array = ObjectType::array(component)
                    .expect("reference components are valid array components");
                next.stack.push(VerificationType::Object(array).into())?;
            }
            _ => {
                let InstructionOperands::MultiANewArray { index, dimensions } =
                    &instruction.operands
                else {
                    return Err(SemanticError::InvalidOperand {
                        detail: "multianewarray without array operands".to_string(),
                    });
                };
                if *dimensions == 0 {
                    return Err(SemanticError::InvalidOperand {
                        detail: "multianewarray dimensions must be >= 1".to_string(),
                    });
                }
                let name =
                    self.pool
                        .class_name(*index)
                        .ok_or_else(|| SemanticError::InvalidOperand {
                            detail: format!(
                                "multianewarray class index {} does not resolve",
                                index.0
                            ),
                        })?;
                let full_dimensions = name.bytes().take_while(|byte| *byte == b'[').count();
                if full_dimensions == 0 || usize::from(*dimensions) > full_dimensions {
                    return Err(SemanticError::InvalidOperand {
                        detail: format!(
                            "multianewarray dimensions {dimensions} exceed array type {name}"
                        ),
                    });
                }
                for _ in 0..*dimensions {
                    self.pop_exact(next, &VerificationType::Integer, "multianewarray")?;
                }
                let depth = usize::from(*dimensions);
                let descriptor = format!("{}{}", "[".repeat(depth), &name[depth..]);
                let field = parse_field_descriptor(&descriptor).map_err(|error| {
                    SemanticError::InvalidOperand {
                        detail: format!("array descriptor {descriptor:?} invalid: {error}"),
                    }
                })?;
                next.stack
                    .push(VerificationType::from_field_type(&field).into())?;
            }
        }
        Ok(())
    }

    fn evaluate_array_access(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        let opcode = instruction.opcode;
        let mnemonic = instruction.mnemonic;
        let is_store = opcode >= 0x4F;
        let is_reference_element = opcode == 0x32 || opcode == 0x53;
        let primitive_component = match opcode {
            0x2F | 0x50 => VerificationType::Long,
            0x30 | 0x51 => VerificationType::Float,
            0x31 | 0x52 => VerificationType::Double,
            _ => VerificationType::Integer,
        };
        let stored = if is_store {
            Some(next.stack.pop()?.value_type)
        } else {
            None
        };
        self.pop_exact(next, &VerificationType::Integer, mnemonic)?;
        let arrayref = next.stack.pop()?.value_type;
        self.check_initialized_reference(&arrayref, mnemonic)?;
        let mut element_type = VerificationType::object("java/lang/Object");
        if let VerificationType::Object(object) = &arrayref {
            let Some(array) = object.as_array() else {
                return Err(SemanticError::StackTypeMismatch {
                    expected: format!("array ({mnemonic})"),
                    found: arrayref.describe(),
                });
            };
            let component = array.component.as_ref();
            if is_reference_element {
                if !matches!(component, VerificationType::Object(_)) {
                    return Err(SemanticError::StackTypeMismatch {
                        expected: format!("reference array ({mnemonic})"),
                        found: arrayref.describe(),
                    });
                }
                element_type = component.clone();
            } else if component != &primitive_component {
                return Err(SemanticError::StackTypeMismatch {
                    expected: format!("[{} ({mnemonic})", primitive_component.describe()),
                    found: arrayref.describe(),
                });
            } else {
                element_type = primitive_component.clone();
            }
        }
        if let Some(value) = stored {
            if is_reference_element {
                self.check_assignable(&value, &element_type, mnemonic)?;
            } else if value != primitive_component {
                return Err(SemanticError::StackTypeMismatch {
                    expected: primitive_component.describe(),
                    found: value.describe(),
                });
            }
        } else {
            next.stack.push(element_type.into())?;
        }
        Ok(())
    }

    fn evaluate_arraylength(&self, next: &mut FrameState) -> Result<(), SemanticError> {
        let arrayref = next.stack.pop()?.value_type;
        let ok = match &arrayref {
            VerificationType::Null => true,
            VerificationType::Object(object) => object.as_array().is_some(),
            _ => false,
        };
        if !ok {
            return Err(SemanticError::StackTypeMismatch {
                expected: "array (arraylength)".to_string(),
                found: arrayref.describe(),
            });
        }
        next.stack.push(VerificationType::Integer.into())?;
        Ok(())
    }

    fn evaluate_type_check(
        &self,
        instruction: &RawInstruction,
        next: &mut FrameState,
    ) -> Result<(), SemanticError> {
        let name = self.type_name(instruction)?;
        // The target must be a reference type; both class and array
        // descriptors are accepted (JVMS 6.5.checkcast/instanceof).
        let target = reference_type_from_name(&name)?;
        if instruction.opcode == 0xC0 {
            let top = next.stack.pop()?;
            self.check_initialized_reference(&top.value_type, "checkcast")?;
            // JVMS 4.10.1.9: checkcast refines the verification type of the
            // reference it leaves on the stack. A value that already satisfies
            // the target keeps its (more specific) type; otherwise the cast
            // asserts the target, so the stack top becomes the target. This is
            // what lets a generic `Map.get` (which returns Object) followed by
            // `checkcast [B` verify against an `areturn` of `[B`: without the
            // narrowing the return still sees Object and the method is rejected.
            let narrowed = match is_assignable(&top.value_type, &target, self.hierarchy) {
                CompatibilityResult::Compatible => top.value_type,
                _ => target,
            };
            next.stack.push(narrowed.into())?;
        } else {
            let value = next.stack.pop()?.value_type;
            self.check_initialized_reference(&value, "instanceof")?;
            next.stack.push(VerificationType::Integer.into())?;
        }
        Ok(())
    }

    fn type_name(&self, instruction: &RawInstruction) -> Result<String, SemanticError> {
        let index = cp_index(instruction)?;
        self.pool
            .class_name(index)
            .map(str::to_string)
            .ok_or_else(|| SemanticError::InvalidOperand {
                detail: format!("type index {} does not resolve", index.0),
            })
    }

    fn pop_exact(
        &self,
        next: &mut FrameState,
        expected: &VerificationType,
        mnemonic: &str,
    ) -> Result<(), SemanticError> {
        let value = next.stack.pop()?.value_type;
        if &value == expected {
            Ok(())
        } else {
            Err(SemanticError::StackTypeMismatch {
                expected: format!("{} ({mnemonic})", expected.describe()),
                found: value.describe(),
            })
        }
    }

    fn check_initialized_reference(
        &self,
        value: &VerificationType,
        mnemonic: &str,
    ) -> Result<(), SemanticError> {
        if value.is_reference() {
            Ok(())
        } else {
            Err(SemanticError::StackTypeMismatch {
                expected: format!("initialized reference ({mnemonic})"),
                found: value.describe(),
            })
        }
    }

    fn check_receiver(
        &self,
        receiver: &VerificationType,
        owner: &str,
        mnemonic: &str,
    ) -> Result<(), SemanticError> {
        let target = reference_type_from_name(owner)?;
        self.check_assignable(receiver, &target, mnemonic)
    }

    fn check_assignable(
        &self,
        source: &VerificationType,
        target: &VerificationType,
        mnemonic: &str,
    ) -> Result<(), SemanticError> {
        match is_assignable(source, target, self.hierarchy) {
            CompatibilityResult::Compatible => Ok(()),
            CompatibilityResult::Incompatible => Err(SemanticError::TypeMismatch {
                expected: format!("{} ({mnemonic})", target.describe()),
                found: source.describe(),
            }),
            CompatibilityResult::Unknown => Err(SemanticError::MetadataMissing {
                detail: format!(
                    "{mnemonic}: assignability {} -> {}",
                    source.describe(),
                    target.describe()
                ),
            }),
        }
    }
}

/// Extracts the constant pool index operand (ldc/field/invoke/type).
fn cp_index(instruction: &RawInstruction) -> Result<ConstantPoolIndex, SemanticError> {
    match &instruction.operands {
        InstructionOperands::ConstantPool(index) | InstructionOperands::Type(index) => Ok(*index),
        _ => Err(SemanticError::InvalidOperand {
            detail: format!("{} without constant pool operand", instruction.mnemonic),
        }),
    }
}

/// Class or array reference type from a CONSTANT_Class name.
fn reference_type_from_name(name: &str) -> Result<VerificationType, SemanticError> {
    if name.starts_with('[') {
        let field =
            parse_field_descriptor(name).map_err(|error| SemanticError::InvalidOperand {
                detail: format!("array descriptor {name:?} invalid: {error}"),
            })?;
        Ok(VerificationType::from_field_type(&field))
    } else {
        Ok(VerificationType::object(name))
    }
}

/// Replaces every occurrence of an uninitialized identity in locals and
/// stack after a successful initializer call (JRX-M2-005 §6.4–6.5).
/// Slot widths are unchanged: uninitialized references are category 1.
fn replace_all(
    frame: &mut FrameState,
    identity: &VerificationType,
    replacement: &VerificationType,
) {
    for value in frame.stack.values_mut() {
        if &value.value_type == identity {
            value.value_type = replacement.clone();
        }
    }
    let matches: Vec<u16> = frame
        .locals
        .slots()
        .iter()
        .enumerate()
        .filter_map(|(index, slot)| match slot {
            LocalVariableSlot::Value(value) if value == identity => u16::try_from(index).ok(),
            _ => None,
        })
        .collect();
    for index in matches {
        frame
            .locals
            .set_slot_raw(index, LocalVariableSlot::Value(replacement.clone()));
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
    use crate::classfile::testutil::{ClassBuilder, CpEntry, code_payload};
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
        fixture_with(flags, name, descriptor, max_stack, max_locals, |_| {})
    }

    fn fixture_with(
        flags: u16,
        name: &str,
        descriptor: &str,
        max_stack: u16,
        max_locals: u16,
        setup: impl FnOnce(&mut ClassBuilder),
    ) -> Fixture {
        // 31 nops + return: branch targets up to offset 31 stay in range.
        let mut body = vec![0x00; 31];
        body.push(0xB1);
        let mut builder = ClassBuilder::minimal();
        setup(&mut builder);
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

    // ---- M2-G: descriptor-driven semantics + object lifecycle ----

    #[test]
    fn ldc_family_maps_constant_pool_types() {
        let mut int_index = 0;
        let mut long_index = 0;
        let mut string_index = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            int_index = b.push(CpEntry::Integer(7));
            long_index = b.push(CpEntry::Long(9));
            let utf8 = b.utf8("hello");
            string_index = b.push(CpEntry::String(utf8));
        });
        let frame = initialize_frame(&f.context).unwrap();
        let ldc = instruction(
            0,
            0x12,
            InstructionOperands::ConstantPool(ConstantPoolIndex(int_index)),
        );
        let after = evaluate(&f, &ldc, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
        let ldc_string = instruction(
            0,
            0x13,
            InstructionOperands::ConstantPool(ConstantPoolIndex(string_index)),
        );
        let after = evaluate(&f, &ldc_string, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::object("java/lang/String")
        );
        let ldc2 = instruction(
            0,
            0x14,
            InstructionOperands::ConstantPool(ConstantPoolIndex(long_index)),
        );
        let after = evaluate(&f, &ldc2, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Long);
        assert_eq!(after.stack.slot_count(), 2);
        // ldc cannot load category 2; ldc2_w cannot load category 1.
        let bad_ldc = instruction(
            0,
            0x12,
            InstructionOperands::ConstantPool(ConstantPoolIndex(long_index)),
        );
        assert!(evaluate(&f, &bad_ldc, &frame, &[]).is_err());
        let bad_ldc2 = instruction(
            0,
            0x14,
            InstructionOperands::ConstantPool(ConstantPoolIndex(int_index)),
        );
        assert!(evaluate(&f, &bad_ldc2, &frame, &[]).is_err());
    }

    #[test]
    fn condy_requires_major_55() {
        fn add_condy(b: &mut ClassBuilder) -> u16 {
            let nat = b.name_and_type("value", "I");
            b.push(CpEntry::Dynamic(0, nat))
        }
        let mut condy_index = 0;
        let f55 = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            b.major = 55;
            condy_index = add_condy(b);
        });
        // M1 already gates Dynamic constants at parse time; the effect
        // resolver keeps its own version gate as a second line of defense.
        let error = super::super::effect::resolve_loadable(
            &f55.class.constant_pool,
            ConstantPoolIndex(condy_index),
            52,
            false,
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-SEM-INST-002");
        let frame55 = initialize_frame(&f55.context).unwrap();
        let ldc = instruction(
            0,
            0x13,
            InstructionOperands::ConstantPool(ConstantPoolIndex(condy_index)),
        );
        let after = evaluate(&f55, &ldc, &frame55, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
    }

    #[test]
    fn static_field_access_uses_descriptor() {
        let mut field_index = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            let nat = b.name_and_type("count", "J");
            field_index = b.push(CpEntry::Fieldref(b.this_class, nat));
        });
        let frame = initialize_frame(&f.context).unwrap();
        let getstatic = instruction(
            0,
            0xB2,
            InstructionOperands::ConstantPool(ConstantPoolIndex(field_index)),
        );
        let after = evaluate(&f, &getstatic, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Long);
        let putstatic = instruction(
            1,
            0xB3,
            InstructionOperands::ConstantPool(ConstantPoolIndex(field_index)),
        );
        assert!(evaluate(&f, &putstatic, &after, &[]).is_ok());
        // Wrong value type rejected.
        let mut wrong = initialize_frame(&f.context).unwrap();
        wrong.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &putstatic, &wrong, &[]).is_err());
    }

    #[test]
    fn instance_field_access_checks_receiver() {
        let mut field_index = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            let string = b.class("java/lang/String");
            let nat = b.name_and_type("value", "[C");
            field_index = b.push(CpEntry::Fieldref(string, nat));
        });
        let mut frame = initialize_frame(&f.context).unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        let getfield = instruction(
            0,
            0xB4,
            InstructionOperands::ConstantPool(ConstantPoolIndex(field_index)),
        );
        let after = evaluate(&f, &getfield, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::Object(ObjectType::array(VerificationType::Integer).unwrap())
        );
        // Wrong receiver class rejected; primitive receiver rejected.
        let mut wrong = initialize_frame(&f.context).unwrap();
        wrong
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/Integer",
            )))
            .unwrap();
        assert!(evaluate(&f, &getfield, &wrong, &[]).is_err());
        let mut primitive = initialize_frame(&f.context).unwrap();
        primitive.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &getfield, &primitive, &[]).is_err());
    }

    #[test]
    fn invokevirtual_checks_receiver_arguments_and_return() {
        let mut method_index = 0;
        let f = fixture_with(0x0009, "m", "()V", 8, 0, |b| {
            let sb = b.class("java/lang/StringBuilder");
            let nat = b.name_and_type("append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;");
            method_index = b.methodref(sb, nat);
        });
        let mut frame = initialize_frame(&f.context).unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/StringBuilder",
            )))
            .unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        let invoke = instruction(
            0,
            0xB6,
            InstructionOperands::ConstantPool(ConstantPoolIndex(method_index)),
        );
        let after = evaluate(&f, &invoke, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::object("java/lang/StringBuilder")
        );
        assert_eq!(after.stack.value_count(), 1);
        // Wrong argument type; failure leaves the input frame untouched.
        let mut wrong = initialize_frame(&f.context).unwrap();
        wrong
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/StringBuilder",
            )))
            .unwrap();
        wrong.stack.push(StackValue::new(Integer)).unwrap();
        let before = wrong.snapshot();
        assert!(evaluate(&f, &invoke, &wrong, &[]).is_err());
        assert_eq!(wrong.snapshot(), before);
        // Unknown receiver relation yields MetadataMissing, not Failed.
        let mut unknown = initialize_frame(&f.context).unwrap();
        unknown
            .stack
            .push(StackValue::new(VerificationType::object(
                "com/example/Mystery",
            )))
            .unwrap();
        unknown
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        let error = evaluate(&f, &invoke, &unknown, &[]).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-META-001");
        assert!(error.is_uncertainty());
    }

    #[test]
    fn invokeinterface_validates_count_and_zero() {
        let mut method_index = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            let list = b.class("java/util/List");
            let nat = b.name_and_type("size", "()I");
            method_index = b.push(CpEntry::InterfaceMethodref(list, nat));
        });
        let mut frame = initialize_frame(&f.context).unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/util/ArrayList",
            )))
            .unwrap();
        let invoke = instruction(
            0,
            0xB9,
            InstructionOperands::InvokeInterface {
                index: ConstantPoolIndex(method_index),
                count: 1,
                zero: 0,
            },
        );
        let after = evaluate(&f, &invoke, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
        let bad_count = instruction(
            0,
            0xB9,
            InstructionOperands::InvokeInterface {
                index: ConstantPoolIndex(method_index),
                count: 2,
                zero: 0,
            },
        );
        assert!(evaluate(&f, &bad_count, &frame, &[]).is_err());
        let bad_zero = instruction(
            0,
            0xB9,
            InstructionOperands::InvokeInterface {
                index: ConstantPoolIndex(method_index),
                count: 1,
                zero: 1,
            },
        );
        assert!(evaluate(&f, &bad_zero, &frame, &[]).is_err());
    }

    #[test]
    fn invokedynamic_uses_call_site_descriptor_without_receiver() {
        let mut call_site = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            let nat = b.name_and_type("apply", "(I)Ljava/lang/String;");
            call_site = b.push(CpEntry::InvokeDynamic(0, nat));
        });
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let invoke = instruction(
            0,
            0xBA,
            InstructionOperands::InvokeDynamic {
                index: ConstantPoolIndex(call_site),
                zero: 0,
            },
        );
        let after = evaluate(&f, &invoke, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::object("java/lang/String")
        );
    }

    #[test]
    fn new_and_init_replace_all_aliases() {
        let mut sb_class = 0;
        let mut init_ref = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 2, |b| {
            sb_class = b.class("java/lang/StringBuilder");
            let nat = b.name_and_type("<init>", "()V");
            init_ref = b.methodref(sb_class, nat);
        });
        let frame = initialize_frame(&f.context).unwrap();
        let new = instruction(
            0,
            0xBB,
            InstructionOperands::Type(ConstantPoolIndex(sb_class)),
        );
        let allocated = evaluate(&f, &new, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let identity = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 0,
            allocated_type: ObjectType::class("java/lang/StringBuilder"),
        });
        assert_eq!(allocated.stack.peek().unwrap().value_type, identity);
        // dup + astore_1 creates an alias in local 1.
        let dup = instruction(3, 0x59, InstructionOperands::None);
        let duplicated = evaluate(&f, &dup, &allocated, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let astore = instruction(4, 0x4C, InstructionOperands::None);
        let stored = evaluate(&f, &astore, &duplicated, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(stored.locals.read(1).unwrap(), &identity);
        let init = instruction(
            5,
            0xB7,
            InstructionOperands::ConstantPool(ConstantPoolIndex(init_ref)),
        );
        let initialized = evaluate(&f, &init, &stored, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert!(initialized.stack.is_empty());
        assert_eq!(
            initialized.locals.read(1).unwrap(),
            &VerificationType::object("java/lang/StringBuilder")
        );
        // <init> on an already initialized receiver is rejected.
        assert!(evaluate(&f, &init, &initialized, &[]).is_err());
        // new of an interface is rejected; array descriptors are rejected.
        let mut iface = 0;
        let fi = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            iface = b.class("java/lang/Runnable");
        });
        let frame_i = initialize_frame(&fi.context).unwrap();
        let new_iface = instruction(0, 0xBB, InstructionOperands::Type(ConstantPoolIndex(iface)));
        assert!(evaluate(&fi, &new_iface, &frame_i, &[]).is_err());
    }

    #[test]
    fn constructor_super_call_initializes_this() {
        let mut object_init = 0;
        let mut string_init = 0;
        let mut own_field = 0;
        let f = fixture_with(0x0001, "<init>", "()V", 4, 1, |b| {
            let object = b.class("java/lang/Object");
            let nat = b.name_and_type("<init>", "()V");
            object_init = b.methodref(object, nat);
            let string = b.class("java/lang/String");
            string_init = b.methodref(string, nat);
            let field_nat = b.name_and_type("x", "I");
            own_field = b.push(CpEntry::Fieldref(b.this_class, field_nat));
        });
        let frame = initialize_frame(&f.context).unwrap();
        assert_eq!(
            frame.locals.read(0).unwrap(),
            &VerificationType::UninitializedThis
        );
        // Own-field putfield on uninitializedThis is allowed.
        let mut with_value = frame.clone();
        with_value
            .stack
            .push(StackValue::new(VerificationType::UninitializedThis))
            .unwrap();
        with_value.stack.push(StackValue::new(Integer)).unwrap();
        let putfield = instruction(
            0,
            0xB5,
            InstructionOperands::ConstantPool(ConstantPoolIndex(own_field)),
        );
        assert!(evaluate(&f, &putfield, &with_value, &[]).is_ok());
        // super() call: aload_0 + invokespecial Object.<init>.
        let mut receiver = frame.clone();
        receiver
            .stack
            .push(StackValue::new(VerificationType::UninitializedThis))
            .unwrap();
        let super_init = instruction(
            1,
            0xB7,
            InstructionOperands::ConstantPool(ConstantPoolIndex(object_init)),
        );
        let initialized = evaluate(&f, &super_init, &receiver, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            initialized.locals.read(0).unwrap(),
            &VerificationType::object("Test")
        );
        // Unrelated class <init> on uninitializedThis is rejected.
        let bad_init = instruction(
            1,
            0xB7,
            InstructionOperands::ConstantPool(ConstantPoolIndex(string_init)),
        );
        assert!(evaluate(&f, &bad_init, &receiver, &[]).is_err());
    }

    #[test]
    fn array_creation_forms() {
        let mut string_class = 0;
        let mut matrix_class = 0;
        let f = fixture_with(0x0009, "m", "()V", 8, 0, |b| {
            string_class = b.class("java/lang/String");
            matrix_class = b.class("[[I");
        });
        let mut frame = initialize_frame(&f.context).unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let newarray = instruction(0, 0xBC, InstructionOperands::NewArray(10));
        let after = evaluate(&f, &newarray, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::Object(ObjectType::array(VerificationType::Integer).unwrap())
        );
        let bad_atype = instruction(0, 0xBC, InstructionOperands::NewArray(3));
        assert!(evaluate(&f, &bad_atype, &frame, &[]).is_err());
        let anewarray = instruction(
            0,
            0xBD,
            InstructionOperands::Type(ConstantPoolIndex(string_class)),
        );
        let after = evaluate(&f, &anewarray, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::Object(
                ObjectType::array(VerificationType::object("java/lang/String")).unwrap()
            )
        );
        // multianewarray [[I with 2 dimensions consumes two ints.
        let mut two_counts = initialize_frame(&f.context).unwrap();
        two_counts.stack.push(StackValue::new(Integer)).unwrap();
        two_counts.stack.push(StackValue::new(Integer)).unwrap();
        let multi = instruction(
            0,
            0xC5,
            InstructionOperands::MultiANewArray {
                index: ConstantPoolIndex(matrix_class),
                dimensions: 2,
            },
        );
        let after = evaluate(&f, &multi, &two_counts, &[])
            .unwrap()
            .fall_through
            .unwrap();
        let VerificationType::Object(array) = &after.stack.peek().unwrap().value_type else {
            panic!("multianewarray must push an array");
        };
        assert_eq!(array.dimensions(), 2);
        assert_eq!(array.to_descriptor(), "[[I");
        // Dimensions exceeding the declared array type are rejected.
        let too_many = instruction(
            0,
            0xC5,
            InstructionOperands::MultiANewArray {
                index: ConstantPoolIndex(matrix_class),
                dimensions: 3,
            },
        );
        assert!(evaluate(&f, &too_many, &two_counts, &[]).is_err());
    }

    #[test]
    fn array_element_access_checks_component_types() {
        let f = fixture(0x0009, "m", "()V", 8, 0);
        let int_array =
            VerificationType::Object(ObjectType::array(VerificationType::Integer).unwrap());
        let string_array = VerificationType::Object(
            ObjectType::array(VerificationType::object("java/lang/String")).unwrap(),
        );
        let mut frame = initialize_frame(&f.context).unwrap();
        frame
            .stack
            .push(StackValue::new(int_array.clone()))
            .unwrap();
        frame.stack.push(StackValue::new(Integer)).unwrap();
        let iaload = instruction(0, 0x2E, InstructionOperands::None);
        let after = evaluate(&f, &iaload, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
        // iaload on a reference array is rejected.
        let mut wrong = initialize_frame(&f.context).unwrap();
        wrong
            .stack
            .push(StackValue::new(string_array.clone()))
            .unwrap();
        wrong.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &iaload, &wrong, &[]).is_err());
        // aaload pushes the component reference type.
        let mut ref_frame = initialize_frame(&f.context).unwrap();
        ref_frame.stack.push(StackValue::new(string_array)).unwrap();
        ref_frame.stack.push(StackValue::new(Integer)).unwrap();
        let aaload = instruction(0, 0x32, InstructionOperands::None);
        let after = evaluate(&f, &aaload, &ref_frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::object("java/lang/String")
        );
        // aastore checks assignability into the component type.
        let mut store_frame = initialize_frame(&f.context).unwrap();
        store_frame
            .stack
            .push(StackValue::new(VerificationType::Object(
                ObjectType::array(VerificationType::object("java/lang/Object")).unwrap(),
            )))
            .unwrap();
        store_frame.stack.push(StackValue::new(Integer)).unwrap();
        store_frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        let aastore = instruction(0, 0x53, InstructionOperands::None);
        assert!(evaluate(&f, &aastore, &store_frame, &[]).is_ok());
        store_frame.stack.push(StackValue::new(Integer)).unwrap();
        assert!(evaluate(&f, &aastore, &store_frame, &[]).is_err());
        // arraylength requires an array, not an arbitrary reference.
        let mut length_frame = initialize_frame(&f.context).unwrap();
        length_frame.stack.push(StackValue::new(int_array)).unwrap();
        let arraylength = instruction(0, 0xBE, InstructionOperands::None);
        let after = evaluate(&f, &arraylength, &length_frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
        let mut object_frame = initialize_frame(&f.context).unwrap();
        object_frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        assert!(evaluate(&f, &arraylength, &object_frame, &[]).is_err());
    }

    #[test]
    fn checkcast_and_instanceof_require_initialized_references() {
        let mut string_class = 0;
        let f = fixture_with(0x0009, "m", "()V", 4, 0, |b| {
            string_class = b.class("java/lang/String");
        });
        let mut frame = initialize_frame(&f.context).unwrap();
        frame
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/Object",
            )))
            .unwrap();
        let checkcast = instruction(
            0,
            0xC0,
            InstructionOperands::Type(ConstantPoolIndex(string_class)),
        );
        let after = evaluate(&f, &checkcast, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        // checkcast narrows the verification type to the target: Object is
        // not assignable to String, so the cast asserts String (JVMS 4.10.1.9).
        assert_eq!(
            after.stack.peek().unwrap().value_type,
            VerificationType::object("java/lang/String")
        );
        let instanceof = instruction(
            0,
            0xC1,
            InstructionOperands::Type(ConstantPoolIndex(string_class)),
        );
        let after = evaluate(&f, &instanceof, &frame, &[])
            .unwrap()
            .fall_through
            .unwrap();
        assert_eq!(after.stack.peek().unwrap().value_type, Integer);
        // Uninitialized values are rejected by both.
        let mut uninit = initialize_frame(&f.context).unwrap();
        uninit
            .stack
            .push(StackValue::new(VerificationType::UninitializedThis))
            .unwrap();
        assert!(evaluate(&f, &checkcast, &uninit, &[]).is_err());
        assert!(evaluate(&f, &instanceof, &uninit, &[]).is_err());
    }
}
