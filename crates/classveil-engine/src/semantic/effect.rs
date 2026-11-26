//! Stack effect resolution (JRX-M2-006 §2–4).
//!
//! `ResolvedStackEffect` is the concrete input/output contract of one
//! instruction after resolution. Fixed rules are resolved here;
//! descriptor-driven rules (fields, invocations, arrays, ldc) are
//! resolved with the constant pool in the evaluator stage. The
//! evaluator consumes these same contracts, so resolution and state
//! transition cannot diverge (JRX-M2-010 §9.4).

use serde::Serialize;

use crate::classfile::constant_pool::{ConstantPool, ConstantPoolEntry, ConstantPoolIndex};
use crate::classfile::descriptor::{ReturnType, parse_field_descriptor, parse_method_descriptor};

use super::error::SemanticError;
use super::types::VerificationType;

/// One consumed stack value constraint (inputs listed bottom to top).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum StackInput {
    /// Exact primitive verification type.
    Exact(VerificationType),
    /// Any category 1 value.
    Category1,
    /// Any category 2 value.
    Category2,
    /// Initialized reference or null (uninitialized values excluded).
    Reference,
}

/// Concrete stack contract of one instruction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedStackEffect {
    /// Consumed values, bottom to top.
    pub inputs: Vec<StackInput>,
    /// Produced values, bottom to top.
    pub outputs: Vec<VerificationType>,
}

impl ResolvedStackEffect {
    /// Net slot delta of this effect.
    pub fn slot_delta(&self) -> i64 {
        let consumed: u32 = self
            .inputs
            .iter()
            .map(|input| match input {
                StackInput::Exact(value) => value.slot_width(),
                StackInput::Category1 | StackInput::Reference => 1,
                StackInput::Category2 => 2,
            })
            .sum();
        let produced: u32 = self.outputs.iter().map(VerificationType::slot_width).sum();
        i64::from(produced) - i64::from(consumed)
    }
}

use StackInput::{Exact, Reference};
use VerificationType::{Double, Float, Integer, Long, Null};

fn push_only(value: VerificationType) -> ResolvedStackEffect {
    ResolvedStackEffect {
        inputs: Vec::new(),
        outputs: vec![value],
    }
}

fn binary(value: VerificationType) -> ResolvedStackEffect {
    ResolvedStackEffect {
        inputs: vec![Exact(value.clone()), Exact(value.clone())],
        outputs: vec![value],
    }
}

fn unary(value: VerificationType) -> ResolvedStackEffect {
    ResolvedStackEffect {
        inputs: vec![Exact(value.clone())],
        outputs: vec![value],
    }
}

fn conversion(from: VerificationType, to: VerificationType) -> ResolvedStackEffect {
    ResolvedStackEffect {
        inputs: vec![Exact(from)],
        outputs: vec![to],
    }
}

/// Resolves the fixed stack contract of an opcode, when it has one.
///
/// Returns `None` for instructions whose stack behavior needs operands,
/// descriptors, locals or permutation handling (loads/stores, dup
/// family, ldc, field/method access, arrays, wide, legacy).
pub fn resolve_fixed(opcode: u8) -> Option<ResolvedStackEffect> {
    let effect = match opcode {
        0x00 => ResolvedStackEffect {
            inputs: Vec::new(),
            outputs: Vec::new(),
        }, // nop
        0x01 => push_only(Null),
        0x02..=0x08 => push_only(Integer),
        0x09..=0x0A => push_only(Long),
        0x0B..=0x0D => push_only(Float),
        0x0E..=0x0F => push_only(Double),
        0x10 | 0x11 => push_only(Integer), // bipush/sipush
        // Arithmetic: binary same-type, shifts take an integer distance.
        0x60 | 0x64 | 0x68 | 0x6C | 0x70 | 0x7E | 0x80 | 0x82 => binary(Integer),
        0x61 | 0x65 | 0x69 | 0x6D | 0x71 | 0x7F | 0x81 | 0x83 => binary(Long),
        0x62 | 0x66 | 0x6A | 0x6E | 0x72 => binary(Float),
        0x63 | 0x67 | 0x6B | 0x6F | 0x73 => binary(Double),
        0x74 => unary(Integer),
        0x75 => unary(Long),
        0x76 => unary(Float),
        0x77 => unary(Double),
        0x78 | 0x7A | 0x7C => ResolvedStackEffect {
            inputs: vec![Exact(Integer), Exact(Integer)],
            outputs: vec![Integer],
        },
        0x79 | 0x7B | 0x7D => ResolvedStackEffect {
            inputs: vec![Exact(Long), Exact(Integer)],
            outputs: vec![Long],
        },
        // Conversions.
        0x85 => conversion(Integer, Long),
        0x86 => conversion(Integer, Float),
        0x87 => conversion(Integer, Double),
        0x88 => conversion(Long, Integer),
        0x89 => conversion(Long, Float),
        0x8A => conversion(Long, Double),
        0x8B => conversion(Float, Integer),
        0x8C => conversion(Float, Long),
        0x8D => conversion(Float, Double),
        0x8E => conversion(Double, Integer),
        0x8F => conversion(Double, Long),
        0x90 => conversion(Double, Float),
        0x91..=0x93 => conversion(Integer, Integer), // i2b/i2c/i2s
        // Comparisons.
        0x94 => ResolvedStackEffect {
            inputs: vec![Exact(Long), Exact(Long)],
            outputs: vec![Integer],
        },
        0x95 | 0x96 => ResolvedStackEffect {
            inputs: vec![Exact(Float), Exact(Float)],
            outputs: vec![Integer],
        },
        0x97 | 0x98 => ResolvedStackEffect {
            inputs: vec![Exact(Double), Exact(Double)],
            outputs: vec![Integer],
        },
        // Conditional branches consume but produce nothing.
        0x99..=0x9E => ResolvedStackEffect {
            inputs: vec![Exact(Integer)],
            outputs: Vec::new(),
        },
        0x9F..=0xA4 => ResolvedStackEffect {
            inputs: vec![Exact(Integer), Exact(Integer)],
            outputs: Vec::new(),
        },
        0xA5 | 0xA6 => ResolvedStackEffect {
            // if_acmpeq / if_acmpne compare two references (JVMS 6.5).
            inputs: vec![Reference, Reference],
            outputs: Vec::new(),
        },
        0xC6 | 0xC7 => ResolvedStackEffect {
            // ifnull / ifnonnull test a single reference against null.
            inputs: vec![Reference],
            outputs: Vec::new(),
        },
        0xAA | 0xAB => ResolvedStackEffect {
            inputs: vec![Exact(Integer)],
            outputs: Vec::new(),
        },
        // goto / goto_w transfer control without touching the stack.
        0xA7 | 0xC8 => ResolvedStackEffect {
            inputs: Vec::new(),
            outputs: Vec::new(),
        },
        // Returns.
        0xAC => ResolvedStackEffect {
            inputs: vec![Exact(Integer)],
            outputs: Vec::new(),
        },
        0xAD => ResolvedStackEffect {
            inputs: vec![Exact(Long)],
            outputs: Vec::new(),
        },
        0xAE => ResolvedStackEffect {
            inputs: vec![Exact(Float)],
            outputs: Vec::new(),
        },
        0xAF => ResolvedStackEffect {
            inputs: vec![Exact(Double)],
            outputs: Vec::new(),
        },
        0xB0 => ResolvedStackEffect {
            inputs: vec![Reference],
            outputs: Vec::new(),
        },
        0xB1 => ResolvedStackEffect {
            inputs: Vec::new(),
            outputs: Vec::new(),
        },
        // Monitors and athrow consume one reference.
        0xC2 | 0xC3 | 0xBF => ResolvedStackEffect {
            inputs: vec![Reference],
            outputs: Vec::new(),
        },
        // arraylength consumes an array reference, produces int.
        0xBE => ResolvedStackEffect {
            inputs: vec![Reference],
            outputs: vec![Integer],
        },
        // instanceof consumes a reference, produces int. The type check
        // itself is evaluated by `Evaluator::evaluate_type_check`, which
        // matches this opcode before the fixed-effect fallback; the entry
        // exists so the lifting stage can reuse the same declaration
        // instead of reporting the instruction as un-liftable.
        0xC1 => ResolvedStackEffect {
            inputs: vec![Reference],
            outputs: vec![Integer],
        },
        _ => return None,
    };
    Some(effect)
}

/// Checks one popped value against its input constraint.
pub fn check_input(
    constraint: &StackInput,
    value: &VerificationType,
    mnemonic: &str,
) -> Result<(), SemanticError> {
    let ok = match constraint {
        StackInput::Exact(expected) => value == expected,
        StackInput::Category1 => value.slot_width() == 1 && value.is_stack_value(),
        StackInput::Category2 => value.slot_width() == 2,
        StackInput::Reference => value.is_reference(),
    };
    if ok {
        Ok(())
    } else {
        Err(SemanticError::StackTypeMismatch {
            expected: format!("{constraint:?}"),
            found: format!("{} ({mnemonic})", value.describe()),
        })
    }
}

/// Resolved field access facts (JRX-M2-006 §4.4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FieldAccess {
    /// Declaring class internal name from the Fieldref.
    pub owner: String,
    /// Field name.
    pub name: String,
    /// Field verification type from the descriptor.
    pub value_type: VerificationType,
    /// Field type descriptor exactly as the constant pool records it.
    ///
    /// `value_type` cannot carry this: the verifier collapses `boolean`,
    /// `byte`, `char` and `short` into `int` (JVMS 2.3.6), while the descriptor
    /// keeps `Z` distinct from `I` (JVMS 4.3.2). Recovery needs that distinction
    /// to tell `if (flag)` from `if (count == 0)` (JRX-M4-003 §8.3).
    pub descriptor: String,
}

/// Resolved invocation facts (JRX-M2-006 §4.4).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MethodInvocation {
    /// Declaring class/interface; `None` for invokedynamic call sites.
    pub owner: Option<String>,
    /// Method name (`<init>` included).
    pub name: String,
    /// Parameter verification types in declaration order.
    pub parameters: Vec<VerificationType>,
    /// Return verification type; `None` for void.
    pub return_type: Option<VerificationType>,
    /// Descriptor text exactly as the constant pool records it.
    ///
    /// `parameters` cannot carry this: the verifier category of `char`, `byte`,
    /// `short` and `boolean` is `int` (JVMS 2.3.6, 2.11.1), so a resolved call
    /// site cannot tell `append(C)` from `append(I)`. Source recovery needs the
    /// distinction to write a character literal instead of the number 39
    /// (JRX-M4-003 §8.9).
    pub descriptor: String,
}

fn unresolved(index: ConstantPoolIndex, what: &str) -> SemanticError {
    SemanticError::InvalidOperand {
        detail: format!("constant pool index {} does not resolve to {what}", index.0),
    }
}

fn bad_descriptor(text: &str, error: impl std::fmt::Display) -> SemanticError {
    SemanticError::InvalidOperand {
        detail: format!("descriptor {text:?} invalid: {error}"),
    }
}

fn name_and_type(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
) -> Result<(String, String), SemanticError> {
    let Some(ConstantPoolEntry::NameAndType {
        name_index,
        descriptor_index,
    }) = pool.get(index)
    else {
        return Err(unresolved(index, "NameAndType"));
    };
    let name = pool
        .utf8(*name_index)
        .ok_or_else(|| unresolved(*name_index, "Utf8 name"))?
        .to_string();
    let descriptor = pool
        .utf8(*descriptor_index)
        .ok_or_else(|| unresolved(*descriptor_index, "Utf8 descriptor"))?
        .to_string();
    Ok((name, descriptor))
}

/// Resolves a Fieldref into owner/name/type (get/put static/field).
pub fn resolve_field(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
) -> Result<FieldAccess, SemanticError> {
    let Some(ConstantPoolEntry::Fieldref {
        class_index,
        name_and_type_index,
    }) = pool.get(index)
    else {
        return Err(unresolved(index, "Fieldref"));
    };
    let owner = pool
        .class_name(*class_index)
        .ok_or_else(|| unresolved(*class_index, "Class"))?
        .to_string();
    let (name, descriptor) = name_and_type(pool, *name_and_type_index)?;
    let field = parse_field_descriptor(&descriptor).map_err(|e| bad_descriptor(&descriptor, e))?;
    Ok(FieldAccess {
        owner,
        name,
        value_type: VerificationType::from_field_type(&field),
        descriptor,
    })
}

fn invocation_from_descriptor(
    owner: Option<String>,
    name: String,
    descriptor: &str,
) -> Result<MethodInvocation, SemanticError> {
    let parsed = parse_method_descriptor(descriptor).map_err(|e| bad_descriptor(descriptor, e))?;
    let parameters = parsed
        .parameters
        .iter()
        .map(VerificationType::from_field_type)
        .collect();
    let return_type = match &parsed.return_type {
        ReturnType::Void => None,
        ReturnType::Field(field) => Some(VerificationType::from_field_type(field)),
    };
    Ok(MethodInvocation {
        owner,
        name,
        parameters,
        return_type,
        descriptor: descriptor.to_string(),
    })
}

/// Resolves a Methodref or InterfaceMethodref (JVMS 5.4.3.3/5.4.3.4).
pub fn resolve_method(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
) -> Result<MethodInvocation, SemanticError> {
    let (class_index, name_and_type_index) = match pool.get(index) {
        Some(ConstantPoolEntry::Methodref {
            class_index,
            name_and_type_index,
        })
        | Some(ConstantPoolEntry::InterfaceMethodref {
            class_index,
            name_and_type_index,
        }) => (*class_index, *name_and_type_index),
        _ => return Err(unresolved(index, "Methodref/InterfaceMethodref")),
    };
    let owner = pool
        .class_name(class_index)
        .ok_or_else(|| unresolved(class_index, "Class"))?
        .to_string();
    let (name, descriptor) = name_and_type(pool, name_and_type_index)?;
    invocation_from_descriptor(Some(owner), name, &descriptor)
}

/// Resolves an InvokeDynamic call site descriptor; the bootstrap method
/// is never executed (JRX-M2-006 §4.4).
pub fn resolve_dynamic_call(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
) -> Result<MethodInvocation, SemanticError> {
    let Some(ConstantPoolEntry::InvokeDynamic {
        name_and_type_index,
        ..
    }) = pool.get(index)
    else {
        return Err(unresolved(index, "InvokeDynamic"));
    };
    let (name, descriptor) = name_and_type(pool, *name_and_type_index)?;
    invocation_from_descriptor(None, name, &descriptor)
}

/// Resolves the verification type pushed by ldc/ldc_w/ldc2_w
/// (JVMS 6.5.ldc*); `category_2` must come from the opcode being `ldc2_w`
/// (0x14) and nothing else. Version gates: MethodHandle
/// and MethodType require major >= 51, Dynamic (condy) >= 55.
///
/// `ldc_w` is *not* the wide form of this restriction: its `w` describes the
/// constant pool index width, which the instruction decoder has already
/// consumed, and it loads the same non-category-2 constants `ldc` does. A class
/// large enough to hold a string past index 255 reaches `ldc_w` for it through
/// normal javac output, so treating the `w` as `ldc2_w` rejects every such
/// constant with "ldc2_w requires a Long/Double constant".
pub fn resolve_loadable(
    pool: &ConstantPool,
    index: ConstantPoolIndex,
    major: u16,
    category_2: bool,
) -> Result<VerificationType, SemanticError> {
    let entry = pool
        .get(index)
        .ok_or_else(|| unresolved(index, "loadable constant"))?;
    let require = |minimum: u16, what: &str| -> Result<(), SemanticError> {
        if major < minimum {
            return Err(SemanticError::VersionConstraint {
                detail: format!("{what} constant requires major >= {minimum}, class is {major}"),
            });
        }
        Ok(())
    };
    let value = match entry {
        ConstantPoolEntry::Integer { .. } => VerificationType::Integer,
        ConstantPoolEntry::Float { .. } => VerificationType::Float,
        ConstantPoolEntry::Long { .. } => VerificationType::Long,
        ConstantPoolEntry::Double { .. } => VerificationType::Double,
        ConstantPoolEntry::String { .. } => VerificationType::object("java/lang/String"),
        ConstantPoolEntry::Class { .. } => VerificationType::object("java/lang/Class"),
        ConstantPoolEntry::MethodHandle { .. } => {
            require(51, "MethodHandle")?;
            VerificationType::object("java/lang/invoke/MethodHandle")
        }
        ConstantPoolEntry::MethodType { .. } => {
            require(51, "MethodType")?;
            VerificationType::object("java/lang/invoke/MethodType")
        }
        ConstantPoolEntry::Dynamic {
            name_and_type_index,
            ..
        } => {
            require(55, "Dynamic")?;
            let (_, descriptor) = name_and_type(pool, *name_and_type_index)?;
            let field =
                parse_field_descriptor(&descriptor).map_err(|e| bad_descriptor(&descriptor, e))?;
            VerificationType::from_field_type(&field)
        }
        _ => return Err(unresolved(index, "loadable constant")),
    };
    if category_2 != value.is_category2() {
        return Err(SemanticError::InvalidOperand {
            detail: if category_2 {
                format!(
                    "ldc2_w requires a Long/Double constant, found {}",
                    value.describe()
                )
            } else {
                format!(
                    "ldc/ldc_w cannot load category 2 constant {}",
                    value.describe()
                )
            },
        });
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use StackInput::{Category1, Category2};

    #[test]
    fn constant_effects_push_one_value() {
        let effect = resolve_fixed(0x03).unwrap(); // iconst_0
        assert!(effect.inputs.is_empty());
        assert_eq!(effect.outputs, vec![Integer]);
        assert_eq!(effect.slot_delta(), 1);
        assert_eq!(resolve_fixed(0x09).unwrap().outputs, vec![Long]);
        assert_eq!(resolve_fixed(0x09).unwrap().slot_delta(), 2);
        assert_eq!(resolve_fixed(0x01).unwrap().outputs, vec![Null]);
    }

    #[test]
    fn arithmetic_effects_are_type_exact() {
        let iadd = resolve_fixed(0x60).unwrap();
        assert_eq!(iadd.inputs, vec![Exact(Integer), Exact(Integer)]);
        assert_eq!(iadd.outputs, vec![Integer]);
        assert_eq!(iadd.slot_delta(), -1);
        let ladd = resolve_fixed(0x61).unwrap();
        assert_eq!(ladd.slot_delta(), -2);
        // Shifts: long value + int distance.
        let lshl = resolve_fixed(0x79).unwrap();
        assert_eq!(lshl.inputs, vec![Exact(Long), Exact(Integer)]);
        assert_eq!(lshl.outputs, vec![Long]);
    }

    #[test]
    fn conversion_matrix() {
        for (opcode, from, to) in [
            (0x85, Integer, Long),
            (0x88, Long, Integer),
            (0x8B, Float, Integer),
            (0x90, Double, Float),
            (0x91, Integer, Integer),
        ] {
            let effect = resolve_fixed(opcode).unwrap();
            assert_eq!(effect.inputs, vec![Exact(from)]);
            assert_eq!(effect.outputs, vec![to]);
        }
    }

    #[test]
    fn branch_and_return_effects_consume_only() {
        assert_eq!(resolve_fixed(0x99).unwrap().inputs, vec![Exact(Integer)]);
        assert_eq!(resolve_fixed(0x9F).unwrap().inputs.len(), 2);
        assert_eq!(
            resolve_fixed(0xA5).unwrap().inputs,
            vec![Reference, Reference]
        );
        assert_eq!(resolve_fixed(0xC6).unwrap().inputs, vec![Reference]);
        assert_eq!(resolve_fixed(0xAA).unwrap().inputs, vec![Exact(Integer)]);
        assert_eq!(
            resolve_fixed(0xAC).unwrap().outputs,
            Vec::<VerificationType>::new()
        );
        assert!(resolve_fixed(0xB1).unwrap().inputs.is_empty());
    }

    #[test]
    fn operand_dependent_instructions_have_no_fixed_effect() {
        for opcode in [
            0x12, 0x15, 0x36, 0x59, 0x84, 0xB2, 0xB6, 0xBB, 0xC4, 0x2E, 0x32,
        ] {
            assert!(resolve_fixed(opcode).is_none(), "opcode 0x{opcode:02X}");
        }
    }

    #[test]
    fn input_constraints_check_categories_and_references() {
        assert!(check_input(&Exact(Integer), &Integer, "iadd").is_ok());
        assert!(check_input(&Exact(Integer), &Float, "iadd").is_err());
        assert!(check_input(&Category1, &Null, "pop").is_ok());
        assert!(check_input(&Category1, &Long, "pop").is_err());
        assert!(check_input(&Category2, &Double, "pop2").is_ok());
        assert!(check_input(&Reference, &Null, "athrow").is_ok());
        assert!(
            check_input(
                &Reference,
                &VerificationType::object("java/lang/String"),
                "athrow"
            )
            .is_ok()
        );
        assert!(check_input(&Reference, &Integer, "athrow").is_err());
        assert!(check_input(&Reference, &VerificationType::UninitializedThis, "athrow").is_err());
    }
}
