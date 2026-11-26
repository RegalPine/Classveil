//! StackMapTable semantic reconstruction and comparison (JRX-M2-008).
//!
//! M1 supplies structural frames with raw `offset_delta` values. This
//! module computes cumulative offsets, expands every encoding variant
//! against the previous frame, maps structural verification types to
//! semantic ones (Object via the constant pool, Uninitialized only at a
//! real `new` site) and compares declared frames with derived frames by
//! assignability, never by equality. Version policy follows the frozen
//! M2 decision 4: major >= 51 requires frames, major 50 verifies a
//! present table, major <= 49 has no frame verification.

use serde::Serialize;

use crate::classfile::attribute::stackmap::{StackMapFrame, StackMapTableAttribute};
use crate::classfile::bytecode::instruction::{DecodedCode, InstructionOperands};
use crate::classfile::constant_pool::ConstantPool;
use crate::classfile::descriptor::parse_field_descriptor;

use super::error::SemanticError;
use super::frame::context::MethodContext;
use super::frame::state::{FrameSnapshot, FrameState};
use super::limits::SemanticLimits;
use super::locals::LocalVariableSlot;
use super::stack::StackValue;
use super::types::compatibility::{CompatibilityResult, is_assignable};
use super::types::{ClassHierarchy, ObjectType, UninitializedObject, VerificationType};

/// Original encoding variant, preserved for diagnostics and golden output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FrameEncoding {
    /// same_frame (tags 0–63).
    Same,
    /// same_locals_1_stack_item_frame (tags 64–127).
    SameLocals1StackItem,
    /// same_locals_1_stack_item_frame_extended (tag 247).
    SameLocals1StackItemExtended,
    /// chop_frame (tags 248–250).
    Chop,
    /// same_frame_extended (tag 251).
    SameExtended,
    /// append_frame (tags 252–254).
    Append,
    /// full_frame (tag 255).
    Full,
}

/// One fully reconstructed stack map frame (JRX-M2-008 §5).
///
/// `locals` is slot-expanded: a category 2 entry occupies two positions
/// (value followed by `Top`), matching the local variable slot model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedStackMapFrame {
    /// Cumulative code offset of the frame.
    pub offset: u32,
    /// Original encoding variant.
    pub encoding: FrameEncoding,
    /// Slot-expanded local variable types.
    pub locals: Vec<VerificationType>,
    /// Operand stack types, bottom to top.
    pub stack: Vec<VerificationType>,
}

/// StackMapTable version policy (frozen M2 decision 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackMapPolicy {
    /// major >= 51: a frame is required at every branch target.
    Required,
    /// major == 50: verify when a table is present; inference otherwise.
    Optional,
    /// major <= 49: no frame verification (legacy inference unsupported).
    Legacy,
}

/// Version policy for one class file major version.
pub fn policy_for_version(major: u16) -> StackMapPolicy {
    if major >= 51 {
        StackMapPolicy::Required
    } else if major == 50 {
        StackMapPolicy::Optional
    } else {
        StackMapPolicy::Legacy
    }
}

/// Branch-target offsets that lack a required declared frame.
///
/// Only meaningful under [`StackMapPolicy::Required`]; other policies
/// never demand frames (the validator records Incomplete/Unsupported).
pub fn missing_frame_offsets(
    policy: StackMapPolicy,
    frames: &[ResolvedStackMapFrame],
    required_offsets: &[u32],
) -> Vec<u32> {
    if policy != StackMapPolicy::Required {
        return Vec::new();
    }
    required_offsets
        .iter()
        .copied()
        .filter(|offset| !frames.iter().any(|frame| frame.offset == *offset))
        .collect()
}

/// Initial implicit locals of the first frame (JVMS 4.7.1.6): `this`
/// plus parameters, slot-expanded with `Top` for category 2 values.
fn initial_locals(context: &MethodContext) -> Vec<VerificationType> {
    let mut locals = Vec::new();
    if !context.is_static() {
        let this_type =
            if context.is_constructor() && context.class_context.class_name != "java/lang/Object" {
                VerificationType::UninitializedThis
            } else {
                VerificationType::object(context.class_context.class_name.clone())
            };
        locals.push(this_type);
    }
    for parameter in context.parameter_types() {
        if parameter.is_category2() {
            locals.push(parameter);
            locals.push(VerificationType::Top);
        } else {
            locals.push(parameter);
        }
    }
    locals
}

/// Maps one structural verification_type_info to its semantic type.
fn convert_type(
    structural: &crate::classfile::attribute::stackmap::VerificationType,
    pool: &ConstantPool,
    decoded: &DecodedCode,
) -> Result<VerificationType, SemanticError> {
    use crate::classfile::attribute::stackmap::VerificationType as Structural;
    Ok(match structural {
        Structural::Top => VerificationType::Top,
        Structural::Integer => VerificationType::Integer,
        Structural::Float => VerificationType::Float,
        Structural::Double => VerificationType::Double,
        Structural::Long => VerificationType::Long,
        Structural::Null => VerificationType::Null,
        Structural::UninitializedThis => VerificationType::UninitializedThis,
        Structural::Object { cpool_index } => {
            let name =
                pool.class_name(*cpool_index)
                    .ok_or_else(|| SemanticError::StackMapType {
                        detail: format!("Object class index {} does not resolve", cpool_index.0),
                    })?;
            if name.starts_with('[') {
                let field =
                    parse_field_descriptor(name).map_err(|error| SemanticError::StackMapType {
                        detail: format!("array descriptor {name:?} invalid: {error}"),
                    })?;
                VerificationType::from_field_type(&field)
            } else {
                VerificationType::object(name)
            }
        }
        Structural::Uninitialized { offset } => {
            let offset = u32::from(*offset);
            let instruction = decoded
                .boundaries
                .instruction_index_at(offset)
                .map(|index| &decoded.instructions[index])
                .filter(|instruction| instruction.opcode == 0xBB)
                .ok_or_else(|| SemanticError::StackMapType {
                    detail: format!("Uninitialized offset {offset} does not point to a new"),
                })?;
            let allocated_type = match &instruction.operands {
                InstructionOperands::Type(index) => pool
                    .class_name(*index)
                    .map(ObjectType::class)
                    .ok_or_else(|| SemanticError::StackMapType {
                        detail: format!("new class index {} does not resolve", index.0),
                    })?,
                _ => {
                    return Err(SemanticError::StackMapType {
                        detail: format!("new at {offset} without type operand"),
                    });
                }
            };
            VerificationType::Uninitialized(UninitializedObject {
                allocation_site: offset,
                allocated_type,
            })
        }
    })
}

/// Converts a structural type list, expanding category 2 locals into
/// value + Top slot pairs. Stack lists never expand (one value each).
fn convert_locals(
    types: &[crate::classfile::attribute::stackmap::VerificationType],
    pool: &ConstantPool,
    decoded: &DecodedCode,
) -> Result<Vec<VerificationType>, SemanticError> {
    let mut locals = Vec::new();
    for structural in types {
        let value = convert_type(structural, pool, decoded)?;
        if value.is_category2() {
            locals.push(value);
            locals.push(VerificationType::Top);
        } else {
            locals.push(value);
        }
    }
    Ok(locals)
}

fn convert_stack(
    types: &[crate::classfile::attribute::stackmap::VerificationType],
    pool: &ConstantPool,
    decoded: &DecodedCode,
) -> Result<Vec<VerificationType>, SemanticError> {
    let mut stack = Vec::new();
    for structural in types {
        let value = convert_type(structural, pool, decoded)?;
        if value == VerificationType::Top {
            return Err(SemanticError::StackMapType {
                detail: "Top is not a legal operand stack entry".to_string(),
            });
        }
        stack.push(value);
    }
    Ok(stack)
}

/// Checks slot-expanded locals for category 2 pair consistency.
fn check_local_pairs(locals: &[VerificationType]) -> Result<(), SemanticError> {
    for (index, value) in locals.iter().enumerate() {
        if value.is_category2() && locals.get(index + 1) != Some(&VerificationType::Top) {
            return Err(SemanticError::StackMapStructure {
                detail: format!("category 2 local at slot {index} without its second slot"),
            });
        }
    }
    Ok(())
}

fn check_capacities(
    locals: &[VerificationType],
    stack: &[VerificationType],
    context: &MethodContext,
) -> Result<(), SemanticError> {
    if locals.len() > usize::from(context.code.max_locals) {
        return Err(SemanticError::StackMapStructure {
            detail: format!(
                "frame needs {} local slots, max_locals is {}",
                locals.len(),
                context.code.max_locals
            ),
        });
    }
    let stack_slots: u32 = stack.iter().map(VerificationType::slot_width).sum();
    if stack_slots > u32::from(context.code.max_stack) {
        return Err(SemanticError::StackMapStructure {
            detail: format!(
                "frame needs {stack_slots} stack slots, max_stack is {}",
                context.code.max_stack
            ),
        });
    }
    Ok(())
}

/// Rebuilds every declared frame into fully expanded semantic form
/// (JRX-M2-008 §4–6). Offsets accumulate as `previous + delta + 1`
/// (first frame: `delta`); every offset must be an instruction boundary
/// inside the code array.
pub fn rebuild_frames(
    table: &StackMapTableAttribute,
    context: &MethodContext,
    pool: &ConstantPool,
    decoded: &DecodedCode,
    limits: &SemanticLimits,
) -> Result<Vec<ResolvedStackMapFrame>, SemanticError> {
    if u64::try_from(table.frames.len()).unwrap_or(u64::MAX)
        > u64::from(limits.max_frames_per_method)
    {
        return Err(SemanticError::ResourceLimitExceeded {
            resource: "stack map frames per method".to_string(),
        });
    }
    let mut resolved = Vec::with_capacity(table.frames.len());
    let mut previous_locals = initial_locals(context);
    let mut previous_offset: Option<u32> = None;
    for frame in &table.frames {
        let (delta, encoding) = match frame {
            StackMapFrame::Same { offset_delta } => (u32::from(*offset_delta), FrameEncoding::Same),
            StackMapFrame::SameLocals1StackItem { offset_delta, .. } => (
                u32::from(*offset_delta),
                FrameEncoding::SameLocals1StackItem,
            ),
            StackMapFrame::SameLocals1StackItemExtended { offset_delta, .. } => (
                u32::from(*offset_delta),
                FrameEncoding::SameLocals1StackItemExtended,
            ),
            StackMapFrame::Chop { offset_delta, .. } => {
                (u32::from(*offset_delta), FrameEncoding::Chop)
            }
            StackMapFrame::SameExtended { offset_delta } => {
                (u32::from(*offset_delta), FrameEncoding::SameExtended)
            }
            StackMapFrame::Append { offset_delta, .. } => {
                (u32::from(*offset_delta), FrameEncoding::Append)
            }
            StackMapFrame::Full { offset_delta, .. } => {
                (u32::from(*offset_delta), FrameEncoding::Full)
            }
        };
        let offset = match previous_offset {
            None => delta,
            Some(previous) => previous
                .checked_add(delta)
                .and_then(|sum| sum.checked_add(1))
                .ok_or_else(|| SemanticError::StackMapOffset {
                    detail: format!("offset delta {delta} overflows after {previous}"),
                })?,
        };
        if offset >= context.code.code_length || !decoded.boundaries.is_boundary(offset) {
            return Err(SemanticError::StackMapOffset {
                detail: format!("frame offset {offset} is not an instruction boundary in code"),
            });
        }
        let (locals, stack) = match frame {
            StackMapFrame::Same { .. } | StackMapFrame::SameExtended { .. } => {
                (previous_locals.clone(), Vec::new())
            }
            StackMapFrame::SameLocals1StackItem { stack: item, .. }
            | StackMapFrame::SameLocals1StackItemExtended { stack: item, .. } => (
                previous_locals.clone(),
                convert_stack(std::slice::from_ref(item), pool, decoded)?,
            ),
            StackMapFrame::Chop { k, .. } => {
                // JVMS 4.7.4: chop removes the last k *logical* locals, not k
                // slots. `previous_locals` is slot-expanded (a category 2 value
                // is followed by its Top second slot), so a long/double counts
                // as one local but two entries. Cutting `len - k` entries left
                // the category 2 value without its second slot (`lstore_2`
                // then `chop 1`), which check_local_pairs rejects and the whole
                // method loses its body. Walk from the end counting logical
                // locals so a pair is removed together.
                let mut end = previous_locals.len();
                let mut removed = 0u8;
                while removed < *k && end > 0 {
                    if end >= 2
                        && previous_locals[end - 1] == VerificationType::Top
                        && previous_locals[end - 2].is_category2()
                    {
                        end -= 2;
                    } else {
                        end -= 1;
                    }
                    removed += 1;
                }
                if removed < *k {
                    return Err(SemanticError::StackMapStructure {
                        detail: format!(
                            "chop removes {k} locals but previous frame has {}",
                            previous_locals.len()
                        ),
                    });
                }
                let locals = previous_locals[..end].to_vec();
                check_local_pairs(&locals)?;
                (locals, Vec::new())
            }
            StackMapFrame::Append {
                locals: appended, ..
            } => {
                let mut locals = previous_locals.clone();
                locals.extend(convert_locals(appended, pool, decoded)?);
                (locals, Vec::new())
            }
            StackMapFrame::Full {
                locals: declared_locals,
                stack: declared_stack,
                ..
            } => (
                convert_locals(declared_locals, pool, decoded)?,
                convert_stack(declared_stack, pool, decoded)?,
            ),
        };
        check_local_pairs(&locals)?;
        check_capacities(&locals, &stack, context)?;
        previous_locals = locals.clone();
        previous_offset = Some(offset);
        resolved.push(ResolvedStackMapFrame {
            offset,
            encoding,
            locals,
            stack,
        });
    }
    Ok(resolved)
}

/// Materializes a resolved frame as a snapshot (JRX-M2-008 §7).
///
/// `Top` locals become unusable slots; category 2 pairs become value +
/// SecondSlot. Slots beyond the declared locals stay uninitialized.
pub fn to_frame_snapshot(
    frame: &ResolvedStackMapFrame,
    context: &MethodContext,
) -> Result<FrameSnapshot, SemanticError> {
    let mut state = FrameState::new(context.code.max_locals, context.code.max_stack);
    let mut slot: u16 = 0;
    let mut index = 0usize;
    while index < frame.locals.len() {
        let value = &frame.locals[index];
        if value.is_category2() {
            // write() installs the SecondSlot itself; skip the expanded
            // Top entry that represents the same second slot.
            state.locals.write(slot, value.clone())?;
            slot += 2;
            index += 2;
        } else if *value == VerificationType::Top {
            state.locals.set_slot_raw(slot, LocalVariableSlot::Unusable);
            slot += 1;
            index += 1;
        } else {
            state.locals.write(slot, value.clone())?;
            slot += 1;
            index += 1;
        }
    }
    for value in &frame.stack {
        state.stack.push(StackValue::new(value.clone()))?;
    }
    Ok(state.snapshot())
}

/// Compatibility of a declared frame with a derived frame
/// (JRX-M2-008 §8): assignability, not equality.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameCompatibility {
    /// Every declared entry accepts the derived state.
    Compatible,
    /// At least one entry provably rejects the derived state.
    Incompatible,
    /// No provable rejection, but hierarchy metadata is missing.
    Unknown,
}

/// Compares one declared frame against the derived state at its offset.
///
/// Locals compare slot by slot up to the declared length (trailing
/// derived slots are the omitted tail); the stack must match in value
/// count and slot width. Uninitialized identities must agree exactly.
pub fn compare_frame(
    declared: &ResolvedStackMapFrame,
    derived: &FrameState,
    hierarchy: &dyn ClassHierarchy,
) -> FrameCompatibility {
    let mut unknown = false;
    let derived_slots = derived.locals.slots();
    if declared.locals.len() > derived_slots.len() {
        return FrameCompatibility::Incompatible;
    }
    let mut slot = 0usize;
    while slot < declared.locals.len() {
        let expected = &declared.locals[slot];
        if *expected == VerificationType::Top {
            // Top accepts any derived slot state.
            slot += 1;
            continue;
        }
        let found = match &derived_slots[slot] {
            LocalVariableSlot::Value(value) => value,
            _ => return FrameCompatibility::Incompatible,
        };
        if expected.is_category2() {
            if derived_slots.get(slot + 1) != Some(&LocalVariableSlot::SecondSlot) {
                return FrameCompatibility::Incompatible;
            }
            slot += 1;
        }
        match compare_value(found, expected, hierarchy) {
            CompatibilityResult::Compatible => {}
            CompatibilityResult::Incompatible => return FrameCompatibility::Incompatible,
            CompatibilityResult::Unknown => unknown = true,
        }
        slot += 1;
    }
    let derived_stack = derived.stack.values();
    if declared.stack.len() != derived_stack.len() {
        return FrameCompatibility::Incompatible;
    }
    for (expected, found) in declared.stack.iter().zip(derived_stack) {
        if expected.slot_width() != found.value_type.slot_width() {
            return FrameCompatibility::Incompatible;
        }
        match compare_value(&found.value_type, expected, hierarchy) {
            CompatibilityResult::Compatible => {}
            CompatibilityResult::Incompatible => return FrameCompatibility::Incompatible,
            CompatibilityResult::Unknown => unknown = true,
        }
    }
    if unknown {
        FrameCompatibility::Unknown
    } else {
        FrameCompatibility::Compatible
    }
}

/// One value comparison: uninitialized identities are exact, everything
/// else follows assignability (derived value into declared type).
fn compare_value(
    found: &VerificationType,
    expected: &VerificationType,
    hierarchy: &dyn ClassHierarchy,
) -> CompatibilityResult {
    match (found, expected) {
        (VerificationType::Uninitialized(a), VerificationType::Uninitialized(b)) => {
            if a == b {
                CompatibilityResult::Compatible
            } else {
                CompatibilityResult::Incompatible
            }
        }
        (VerificationType::UninitializedThis, VerificationType::UninitializedThis) => {
            CompatibilityResult::Compatible
        }
        (VerificationType::Uninitialized(_) | VerificationType::UninitializedThis, _)
        | (_, VerificationType::Uninitialized(_) | VerificationType::UninitializedThis) => {
            CompatibilityResult::Incompatible
        }
        _ => is_assignable(found, expected, hierarchy),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classfile::attribute::stackmap::VerificationType as Structural;
    use crate::classfile::parser::{ClassParser, ParseOptions};
    use crate::classfile::testutil::{ClassBuilder, code_payload};
    use crate::semantic::frame::state::initialize_frame;
    use crate::semantic::input::adapt_method;
    use crate::semantic::types::hierarchy::BuiltinHierarchy;
    use VerificationType::{Double, Float, Integer, Long, Null, Top};

    struct Fixture {
        context: MethodContext,
        class: crate::classfile::structure::ClassFile,
        hierarchy: BuiltinHierarchy,
    }

    /// Builds a fixture whose code contains a `new` at offset 0 when
    /// `with_new` is set; body is padded with nops to 32 bytes.
    fn fixture(
        flags: u16,
        descriptor: &str,
        max_stack: u16,
        max_locals: u16,
        with_new: bool,
    ) -> Fixture {
        let mut builder = ClassBuilder::minimal();
        let sb_class = builder.class("java/lang/StringBuilder");
        let mut body = Vec::new();
        if with_new {
            body.extend([0xBB, (sb_class >> 8) as u8, sb_class as u8]);
        }
        while body.len() < 31 {
            body.push(0x00);
        }
        body.push(0xB1);
        builder.method(
            flags,
            "m",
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
            class,
            hierarchy,
        }
    }

    fn decoded(fixture: &Fixture) -> &DecodedCode {
        fixture.context_decoded()
    }

    impl Fixture {
        fn context_decoded(&self) -> &DecodedCode {
            self.class.methods[0]
                .attributes
                .iter()
                .find_map(|attribute| {
                    if let crate::classfile::attribute::AttributeKind::Known(
                        crate::classfile::attribute::KnownAttribute::Code(code),
                    ) = &attribute.kind
                    {
                        code.bytecode.as_ref()
                    } else {
                        None
                    }
                })
                .unwrap()
        }
    }

    fn rebuild(
        fixture: &Fixture,
        frames: Vec<StackMapFrame>,
    ) -> Result<Vec<ResolvedStackMapFrame>, SemanticError> {
        rebuild_frames(
            &StackMapTableAttribute { frames },
            &fixture.context,
            &fixture.class.constant_pool,
            decoded(fixture),
            &SemanticLimits::default(),
        )
    }

    fn object_type(fixture: &Fixture, name: &str) -> Structural {
        // Finds or creates nothing: tests use classes already in the pool.
        let index = fixture
            .class
            .constant_pool
            .entries()
            .find_map(|(index, _)| {
                (fixture.class.constant_pool.class_name(index) == Some(name)).then_some(index)
            })
            .expect("class must exist in the fixture pool");
        Structural::Object { cpool_index: index }
    }

    #[test]
    fn all_seven_encodings_reconstruct() {
        let f = fixture(0x0009, "(I)V", 4, 4, false);
        let string = object_type(&f, "java/lang/Object");
        let frames = vec![
            StackMapFrame::Same { offset_delta: 2 },
            StackMapFrame::SameLocals1StackItem {
                offset_delta: 3,
                stack: Structural::Integer,
            },
            StackMapFrame::SameLocals1StackItemExtended {
                offset_delta: 4,
                stack: string.clone(),
            },
            StackMapFrame::Chop {
                offset_delta: 2,
                k: 1,
            },
            StackMapFrame::SameExtended { offset_delta: 3 },
            StackMapFrame::Append {
                offset_delta: 2,
                locals: vec![Structural::Float],
            },
            StackMapFrame::Full {
                offset_delta: 1,
                locals: vec![Structural::Long],
                stack: vec![Structural::Null],
            },
        ];
        let resolved = rebuild(&f, frames).unwrap();
        // Offsets: 2, 2+3+1=6, 6+4+1=11, 11+2+1=14, 14+3+1=18, 21, 23.
        let offsets: Vec<u32> = resolved.iter().map(|frame| frame.offset).collect();
        assert_eq!(offsets, vec![2, 6, 11, 14, 18, 21, 23]);
        let encodings: Vec<FrameEncoding> = resolved.iter().map(|frame| frame.encoding).collect();
        assert_eq!(
            encodings,
            vec![
                FrameEncoding::Same,
                FrameEncoding::SameLocals1StackItem,
                FrameEncoding::SameLocals1StackItemExtended,
                FrameEncoding::Chop,
                FrameEncoding::SameExtended,
                FrameEncoding::Append,
                FrameEncoding::Full,
            ]
        );
        // Initial implicit locals: int parameter at slot 0.
        assert_eq!(resolved[0].locals, vec![Integer]);
        assert!(resolved[0].stack.is_empty());
        assert_eq!(resolved[1].stack, vec![Integer]);
        assert_eq!(
            resolved[2].stack,
            vec![VerificationType::object("java/lang/Object")]
        );
        // chop k=1 removes the int local.
        assert!(resolved[3].locals.is_empty());
        // append adds a float after the (empty) chopped locals.
        assert_eq!(resolved[5].locals, vec![Float]);
        // full frame replaces everything; long expands to two slots.
        assert_eq!(resolved[6].locals, vec![Long, Top]);
        assert_eq!(resolved[6].stack, vec![Null]);
    }

    #[test]
    fn first_frame_offset_is_delta_without_plus_one() {
        let f = fixture(0x0009, "()V", 4, 0, false);
        let resolved = rebuild(&f, vec![StackMapFrame::Same { offset_delta: 0 }]).unwrap();
        assert_eq!(resolved[0].offset, 0);
    }

    #[test]
    fn offset_outside_code_or_off_boundary_is_rejected() {
        let f = fixture(0x0009, "()V", 4, 0, false);
        // Code length is 32; offset 40 is outside.
        let error = rebuild(&f, vec![StackMapFrame::Same { offset_delta: 40 }]).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACKMAP-001");
        // Offset 31 is the return instruction boundary; 30 is a nop too.
        // Build an off-boundary case with a two-byte instruction: sipush
        // at 0 makes offset 1 a non-boundary.
        let mut builder = ClassBuilder::minimal();
        let mut body = vec![0x11, 0x00, 0x01];
        while body.len() < 31 {
            body.push(0x00);
        }
        body.push(0xB1);
        builder.method(
            0x0009,
            "m",
            "()V",
            vec![("Code".to_string(), code_payload(4, 0, &body, &[], &[]))],
        );
        let class = ClassParser::parse(&builder.build(), &ParseOptions::default())
            .unwrap()
            .class_file;
        let input = adapt_method(&class, &class.methods[0]).unwrap();
        let context = MethodContext::build(&input).unwrap();
        let error = rebuild_frames(
            &StackMapTableAttribute {
                frames: vec![StackMapFrame::Same { offset_delta: 1 }],
            },
            &context,
            &class.constant_pool,
            input.code.bytecode.as_ref().unwrap(),
            &SemanticLimits::default(),
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACKMAP-001");
    }

    #[test]
    fn offset_overflow_is_rejected() {
        let f = fixture(0x0009, "()V", 4, 0, false);
        let frames = vec![
            StackMapFrame::SameExtended { offset_delta: 30 },
            StackMapFrame::SameExtended {
                offset_delta: u16::MAX,
            },
        ];
        let error = rebuild(&f, frames).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACKMAP-001");
    }

    #[test]
    fn uninitialized_must_point_at_new() {
        let f = fixture(0x0009, "()V", 4, 2, true);
        let frames = vec![StackMapFrame::Full {
            offset_delta: 3,
            locals: vec![Structural::Uninitialized { offset: 0 }],
            stack: vec![],
        }];
        let resolved = rebuild(&f, frames).unwrap();
        assert_eq!(
            resolved[0].locals[0],
            VerificationType::Uninitialized(UninitializedObject {
                allocation_site: 0,
                allocated_type: ObjectType::class("java/lang/StringBuilder"),
            })
        );
        // Offset 4 is a nop, not a new.
        let bad = vec![StackMapFrame::Full {
            offset_delta: 5,
            locals: vec![Structural::Uninitialized { offset: 4 }],
            stack: vec![],
        }];
        let error = rebuild(&f, bad).unwrap_err();
        assert_eq!(error.code(), "CV-SEM-STACKMAP-003");
    }

    #[test]
    fn invalid_cp_index_and_top_stack_entry_are_rejected() {
        let f = fixture(0x0009, "()V", 4, 0, false);
        let bad_object = vec![StackMapFrame::Full {
            offset_delta: 2,
            locals: vec![Structural::Object {
                cpool_index: crate::classfile::constant_pool::ConstantPoolIndex(60000),
            }],
            stack: vec![],
        }];
        assert_eq!(
            rebuild(&f, bad_object).unwrap_err().code(),
            "CV-SEM-STACKMAP-003"
        );
        let top_stack = vec![StackMapFrame::Full {
            offset_delta: 2,
            locals: vec![],
            stack: vec![Structural::Top],
        }];
        assert_eq!(
            rebuild(&f, top_stack).unwrap_err().code(),
            "CV-SEM-STACKMAP-003"
        );
    }

    #[test]
    fn chop_and_append_respect_structure_and_capacity() {
        let f = fixture(0x0009, "(J)V", 4, 4, false);
        // Initial locals: Long + Top (2 slots). Chop 3 exceeds them.
        let too_deep = vec![StackMapFrame::Chop {
            offset_delta: 2,
            k: 3,
        }];
        assert_eq!(
            rebuild(&f, too_deep).unwrap_err().code(),
            "CV-SEM-STACKMAP-002"
        );
        // Chop 1 removes the whole category 2 local: a long is one logical
        // local occupying two slots, so the value and its Top second slot are
        // removed together (JVMS 4.7.4), leaving empty locals - not a split pair.
        let remove_pair = vec![StackMapFrame::Chop {
            offset_delta: 2,
            k: 1,
        }];
        let rebuilt = rebuild(&f, remove_pair).unwrap();
        assert!(rebuilt[0].locals.is_empty());
        // Append beyond max_locals (4): long(2) + float + double(2) = 5.
        let overflow = vec![StackMapFrame::Append {
            offset_delta: 2,
            locals: vec![Structural::Float, Structural::Double],
        }];
        assert_eq!(
            rebuild(&f, overflow).unwrap_err().code(),
            "CV-SEM-STACKMAP-002"
        );
        // Stack beyond max_stack.
        let stack_overflow = vec![StackMapFrame::Full {
            offset_delta: 2,
            locals: vec![],
            stack: vec![Structural::Long, Structural::Long, Structural::Long],
        }];
        assert_eq!(
            rebuild(&f, stack_overflow).unwrap_err().code(),
            "CV-SEM-STACKMAP-002"
        );
    }

    #[test]
    fn snapshot_materializes_pairs_and_unusable_tops() {
        let f = fixture(0x0009, "()V", 4, 4, false);
        let frames = vec![StackMapFrame::Full {
            offset_delta: 2,
            locals: vec![Structural::Long, Structural::Top, Structural::Integer],
            stack: vec![Structural::Float],
        }];
        let resolved = rebuild(&f, frames).unwrap();
        let snapshot = to_frame_snapshot(&resolved[0], &f.context).unwrap();
        assert_eq!(snapshot.locals.slots[0], LocalVariableSlot::Value(Long));
        assert_eq!(snapshot.locals.slots[1], LocalVariableSlot::SecondSlot);
        assert_eq!(snapshot.locals.slots[2], LocalVariableSlot::Unusable);
        assert_eq!(snapshot.locals.slots[3], LocalVariableSlot::Value(Integer));
        assert_eq!(snapshot.stack.values, vec![StackValue::new(Float)]);
        let restored = FrameState::restore(&snapshot, 4, 4).unwrap();
        assert_eq!(restored.snapshot(), snapshot);
    }

    #[test]
    fn compare_uses_assignability_not_equality() {
        let f = fixture(0x0009, "()V", 4, 4, false);
        let declared = ResolvedStackMapFrame {
            offset: 2,
            encoding: FrameEncoding::Full,
            locals: vec![VerificationType::object("java/lang/Object")],
            stack: vec![VerificationType::object("java/lang/Object")],
        };
        let mut derived = initialize_frame(&f.context).unwrap();
        derived
            .locals
            .write(0, VerificationType::object("java/lang/String"))
            .unwrap();
        derived
            .stack
            .push(StackValue::new(VerificationType::object(
                "java/lang/String",
            )))
            .unwrap();
        assert_eq!(
            compare_frame(&declared, &derived, &f.hierarchy),
            FrameCompatibility::Compatible
        );
        // Primitive mismatch is provable incompatibility.
        let mut wrong = initialize_frame(&f.context).unwrap();
        wrong.locals.write(0, Integer).unwrap();
        wrong.stack.push(StackValue::new(Integer)).unwrap();
        assert_eq!(
            compare_frame(&declared, &wrong, &f.hierarchy),
            FrameCompatibility::Incompatible
        );
        // Unknown class relation yields Unknown, never Incompatible.
        let mut mystery = initialize_frame(&f.context).unwrap();
        mystery
            .locals
            .write(0, VerificationType::object("com/example/Mystery"))
            .unwrap();
        mystery
            .stack
            .push(StackValue::new(VerificationType::object(
                "com/example/Mystery",
            )))
            .unwrap();
        let unknown_declared = ResolvedStackMapFrame {
            locals: vec![VerificationType::object("com/example/Other")],
            stack: vec![VerificationType::object("com/example/Other")],
            ..declared.clone()
        };
        assert_eq!(
            compare_frame(&unknown_declared, &mystery, &f.hierarchy),
            FrameCompatibility::Unknown
        );
        // Stack count mismatch is incompatible.
        let empty_stack = ResolvedStackMapFrame {
            stack: vec![],
            ..declared.clone()
        };
        assert_eq!(
            compare_frame(&empty_stack, &derived, &f.hierarchy),
            FrameCompatibility::Incompatible
        );
        // Top accepts any local state.
        let top_declared = ResolvedStackMapFrame {
            locals: vec![Top],
            stack: vec![],
            ..declared.clone()
        };
        let mut any = initialize_frame(&f.context).unwrap();
        any.locals.write(0, Double).unwrap();
        assert_eq!(
            compare_frame(&top_declared, &any, &f.hierarchy),
            FrameCompatibility::Compatible
        );
    }

    #[test]
    fn compare_requires_uninitialized_identity() {
        let f = fixture(0x0009, "()V", 4, 4, true);
        let identity = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 0,
            allocated_type: ObjectType::class("java/lang/StringBuilder"),
        });
        let declared = ResolvedStackMapFrame {
            offset: 3,
            encoding: FrameEncoding::Full,
            locals: vec![identity.clone()],
            stack: vec![],
        };
        let mut derived = initialize_frame(&f.context).unwrap();
        derived.locals.write(0, identity).unwrap();
        assert_eq!(
            compare_frame(&declared, &derived, &f.hierarchy),
            FrameCompatibility::Compatible
        );
        // A different allocation site never matches.
        let other_site = VerificationType::Uninitialized(UninitializedObject {
            allocation_site: 9,
            allocated_type: ObjectType::class("java/lang/StringBuilder"),
        });
        let mut other = initialize_frame(&f.context).unwrap();
        other.locals.write(0, other_site).unwrap();
        assert_eq!(
            compare_frame(&declared, &other, &f.hierarchy),
            FrameCompatibility::Incompatible
        );
        // An initialized object does not match an uninitialized entry.
        let mut initialized = initialize_frame(&f.context).unwrap();
        initialized
            .locals
            .write(0, VerificationType::object("java/lang/StringBuilder"))
            .unwrap();
        assert_eq!(
            compare_frame(&declared, &initialized, &f.hierarchy),
            FrameCompatibility::Incompatible
        );
    }

    #[test]
    fn version_policy_and_missing_frames() {
        assert_eq!(policy_for_version(52), StackMapPolicy::Required);
        assert_eq!(policy_for_version(51), StackMapPolicy::Required);
        assert_eq!(policy_for_version(50), StackMapPolicy::Optional);
        assert_eq!(policy_for_version(49), StackMapPolicy::Legacy);
        let frames = vec![ResolvedStackMapFrame {
            offset: 5,
            encoding: FrameEncoding::Same,
            locals: vec![],
            stack: vec![],
        }];
        assert_eq!(
            missing_frame_offsets(StackMapPolicy::Required, &frames, &[5, 9, 12]),
            vec![9, 12]
        );
        assert!(missing_frame_offsets(StackMapPolicy::Optional, &frames, &[9]).is_empty());
        assert!(missing_frame_offsets(StackMapPolicy::Legacy, &frames, &[9]).is_empty());
    }

    #[test]
    fn frame_budget_is_enforced() {
        let f = fixture(0x0009, "()V", 4, 0, false);
        let limits = SemanticLimits {
            max_frames_per_method: 1,
            ..SemanticLimits::default()
        };
        let table = StackMapTableAttribute {
            frames: vec![
                StackMapFrame::Same { offset_delta: 1 },
                StackMapFrame::Same { offset_delta: 1 },
            ],
        };
        let error = rebuild_frames(
            &table,
            &f.context,
            &f.class.constant_pool,
            decoded(&f),
            &limits,
        )
        .unwrap_err();
        assert_eq!(error.code(), "CV-SEM-ENG-002");
    }
}
