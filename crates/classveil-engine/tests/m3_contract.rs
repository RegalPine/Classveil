//! M3 contract tests (JRX-M2-010 §19.2, ten items).
//!
//! Verifies the frozen M2→M3 surface: stable semantic query, frame
//! create/clone, snapshot serialization, type relation query, single
//! merge, consumable stack effects, recognizable validation results,
//! preserved Unknown/Unsupported, and that M3 needs neither to re-parse
//! M1 bytecode nor to copy the M2 type system.

use classveil_engine::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::SemanticError;
use classveil_engine::semantic::effect::{StackInput, resolve_fixed};
use classveil_engine::semantic::evaluator::Evaluator;
use classveil_engine::semantic::frame::context::MethodContext;
use classveil_engine::semantic::frame::merge::{FrameMergeResult, merge_frames};
use classveil_engine::semantic::frame::state::{FrameState, initialize_frame};
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::instruction::registry::{ControlContract, semantic_definition};
use classveil_engine::semantic::stack::StackValue;
use classveil_engine::semantic::types::VerificationType;
use classveil_engine::semantic::types::compatibility::{CompatibilityResult, is_assignable};
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::validation::{
    SemanticOptions, SemanticValidator, ValidationStatus,
};

fn fixture() -> classveil_engine::classfile::ClassFile {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m2/synthetic/ds008_lifecycle.class");
    let bytes = std::fs::read(path).unwrap();
    ClassParser::parse(&bytes, &ParseOptions::default())
        .unwrap()
        .class_file
}

/// 1. Instruction semantics can be queried stably.
#[test]
fn item1_stable_semantic_query() {
    let a = semantic_definition(0x60).unwrap();
    let b = semantic_definition(0x60).unwrap();
    assert_eq!(a.mnemonic, "iadd");
    assert_eq!(a.control, ControlContract::FallThrough);
    assert_eq!(a, b);
    assert!(semantic_definition(0xCA).is_none()); // reserved opcode
}

/// 2. Frame state can be created and copied.
#[test]
fn item2_frame_create_and_clone() {
    let frame = FrameState::new(4, 4);
    let copy = frame.clone();
    assert_eq!(frame, copy);
}

/// 3. Frame snapshot serializes and round-trips.
#[test]
fn item3_snapshot_serialization() {
    let class = fixture();
    let input = adapt_method(&class, &class.methods[0]).unwrap();
    let context = MethodContext::build(&input).unwrap();
    let mut frame = initialize_frame(&context).unwrap();
    frame
        .stack
        .push(StackValue::new(VerificationType::Integer))
        .unwrap();
    let snapshot = frame.snapshot();
    // Serializable as the agreed M3 transport carrier (JSON object, both halves).
    let value = serde_json::to_value(&snapshot).unwrap();
    assert!(value.get("locals").is_some());
    assert!(value.get("stack").is_some());
    let text = serde_json::to_string(&snapshot).unwrap();
    let reparsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(reparsed, value);
    let rebuilt =
        FrameState::restore(&snapshot, context.code.max_locals, context.code.max_stack).unwrap();
    assert_eq!(rebuilt, frame);
}

/// 4. Type relations can be queried.
#[test]
fn item4_type_relation_query() {
    let hierarchy = BuiltinHierarchy::new();
    let string = VerificationType::object("java/lang/String");
    let object = VerificationType::object("java/lang/Object");
    assert_eq!(
        is_assignable(&string, &object, &hierarchy),
        CompatibilityResult::Compatible
    );
    assert_eq!(
        is_assignable(&object, &string, &hierarchy),
        CompatibilityResult::Incompatible
    );
    let unknown = VerificationType::object("com/example/Mystery");
    assert_eq!(
        is_assignable(&unknown, &string, &hierarchy),
        CompatibilityResult::Unknown
    );
}

/// 5. A single frame merge is executable.
#[test]
fn item5_single_frame_merge() {
    let hierarchy = BuiltinHierarchy::new();
    let mut left = FrameState::new(2, 2);
    left.locals.write(0, VerificationType::Integer).unwrap();
    let mut right = FrameState::new(2, 2);
    right.locals.write(0, VerificationType::Integer).unwrap();
    assert!(matches!(
        merge_frames(&left, &right, &hierarchy),
        FrameMergeResult::Merged(_)
    ));
    right.locals.write(0, VerificationType::Float).unwrap();
    assert_eq!(
        merge_frames(&left, &right, &hierarchy),
        FrameMergeResult::Incompatible
    );
}

/// 6. Stack effects are consumable by M3.
#[test]
fn item6_stack_effect_consumable() {
    let effect = resolve_fixed(0x60).unwrap(); // iadd
    assert_eq!(
        effect.inputs,
        vec![
            StackInput::Exact(VerificationType::Integer),
            StackInput::Exact(VerificationType::Integer)
        ]
    );
    assert_eq!(effect.outputs, vec![VerificationType::Integer]);
    assert_eq!(effect.slot_delta(), -1);
}

/// 7. Validation results are recognizable by M3.
#[test]
fn item7_validation_result_recognizable() {
    let class = fixture();
    let report = SemanticValidator::validate_class(&class, &SemanticOptions::default());
    assert_eq!(report.status, ValidationStatus::Passed);
    assert!(!report.methods.is_empty());
    assert_eq!(
        ValidationStatus::aggregate([ValidationStatus::Passed, ValidationStatus::Failed]),
        ValidationStatus::Failed
    );
}

/// 8. Unknown and Unsupported are never lost.
#[test]
fn item8_uncertainty_preserved() {
    assert!(
        SemanticError::Unsupported {
            feature: "jsr".into()
        }
        .is_uncertainty()
    );
    assert!(SemanticError::MetadataMissing { detail: "x".into() }.is_uncertainty());
    assert!(
        !SemanticError::StackUnderflow {
            needed: 1,
            available: 0
        }
        .is_uncertainty()
    );
    // Aggregation keeps Unsupported/Incomplete above Passed.
    assert_eq!(
        ValidationStatus::aggregate([ValidationStatus::Passed, ValidationStatus::Unsupported]),
        ValidationStatus::Unsupported
    );
    assert_eq!(
        ValidationStatus::aggregate([ValidationStatus::Passed, ValidationStatus::Incomplete]),
        ValidationStatus::Incomplete
    );
    // A legacy jsr class validates as Unsupported, not Passed/Failed.
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m2/synthetic/ds011_legacy.class");
    let bytes = std::fs::read(path).unwrap();
    let class = ClassParser::parse(&bytes, &ParseOptions::default())
        .unwrap()
        .class_file;
    let report = SemanticValidator::validate_class(&class, &SemanticOptions::default());
    assert_eq!(report.status, ValidationStatus::Unsupported);
}

/// 9. M3 need not re-parse M1 bytecode: evaluation consumes decoded
///    instructions directly.
#[test]
fn item9_no_bytecode_reparse() {
    let class = fixture();
    let input = adapt_method(&class, &class.methods[0]).unwrap();
    let context = MethodContext::build(&input).unwrap();
    let hierarchy = BuiltinHierarchy::with_class_file(&class);
    let evaluator = Evaluator::new(
        &context,
        &hierarchy,
        &class.constant_pool,
        &input.code.exception_table,
    );
    let decoded = input.code.bytecode.as_ref().unwrap();
    let frame = initialize_frame(&context).unwrap();
    // The first decoded instruction evaluates without touching raw bytes.
    let first = &decoded.instructions[0];
    let result = evaluator.evaluate(first, &frame);
    assert!(result.is_ok());
}

/// 10. M3 need not copy the M2 type system: VerificationType is a public,
///     reusable, serializable domain enum.
#[test]
fn item10_type_system_reusable() {
    let value = VerificationType::object("java/lang/String");
    let json = serde_json::to_value(&value).unwrap();
    let text = serde_json::to_string(&value).unwrap();
    let reparsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(reparsed, json);
    assert_eq!(VerificationType::Long.slot_width(), 2);
    assert_eq!(VerificationType::Integer.slot_width(), 1);
    // Constructible from M1 field types without reimplementation.
    let field = classveil_engine::classfile::descriptor::parse_field_descriptor("[I").unwrap();
    let mapped = VerificationType::from_field_type(&field);
    assert!(matches!(mapped, VerificationType::Object(_)));
}

/// Supplementary: a constructed instruction evaluates through the public
/// API (demonstrates M3 can drive transitions without private access).
#[test]
fn supplement_public_transition_drive() {
    let class = fixture();
    let input = adapt_method(&class, &class.methods[0]).unwrap();
    let context = MethodContext::build(&input).unwrap();
    let hierarchy = BuiltinHierarchy::with_class_file(&class);
    let evaluator = Evaluator::new(
        &context,
        &hierarchy,
        &class.constant_pool,
        &input.code.exception_table,
    );
    let mut frame = initialize_frame(&context).unwrap();
    frame
        .stack
        .push(StackValue::new(VerificationType::Integer))
        .unwrap();
    frame
        .stack
        .push(StackValue::new(VerificationType::Integer))
        .unwrap();
    let iadd = RawInstruction {
        offset: 0,
        opcode: 0x60,
        mnemonic: "iadd",
        length: 1,
        operand_bytes: Vec::new(),
        operands: InstructionOperands::None,
    };
    let result = evaluator.evaluate(&iadd, &frame).unwrap();
    let next = result.fall_through.unwrap();
    assert_eq!(next.stack.value_count(), 1);
}
