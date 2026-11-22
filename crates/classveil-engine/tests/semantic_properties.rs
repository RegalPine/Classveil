//! Semantic property tests (JRX-M2-010 §15.5, invariants A–E) and
//! mutation robustness over the M2 corpus.
//!
//! A: failed evaluation leaves the input frame untouched.
//! B: operand stack slot_count equals the sum of value slot widths.
//! C: frame snapshot round-trips exactly.
//! D: rebuilt StackMapTable offsets are strictly increasing.
//! E: validation is deterministic (equal reports on repeated runs).
//!
//! All sweeps are deterministic (no proptest dependency, frozen decision 9).

use std::path::PathBuf;

use VerificationType::{Double, Float, Integer, Long, Null};
use classveil_engine::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::SemanticLimits;
use classveil_engine::semantic::evaluator::Evaluator;
use classveil_engine::semantic::frame::context::MethodContext;
use classveil_engine::semantic::frame::state::{FrameState, initialize_frame};
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::instruction::registry::semantic_definition;
use classveil_engine::semantic::stack::{OperandStack, StackValue};
use classveil_engine::semantic::stackmap::rebuild_frames;
use classveil_engine::semantic::types::VerificationType;
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::validation::{SemanticOptions, SemanticValidator};

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m2")
        .canonicalize()
        .expect("m2 corpus missing; run scripts/test/build-corpus.sh")
}

fn parsed(path: &str) -> classveil_engine::classfile::ClassFile {
    let bytes = std::fs::read(corpus_root().join(path)).unwrap();
    ClassParser::parse(&bytes, &ParseOptions::default())
        .unwrap()
        .class_file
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

/// Invariant A: every failed evaluation preserves the input frame.
#[test]
fn invariant_a_failure_is_atomic() {
    let class = parsed("synthetic/ds008_lifecycle.class");
    let method = &class.methods[0];
    let input = adapt_method(&class, method).unwrap();
    let context = MethodContext::build(&input).unwrap();
    let hierarchy = BuiltinHierarchy::with_class_file(&class);
    let evaluator = Evaluator::new(
        &context,
        &hierarchy,
        &class.constant_pool,
        &input.code.exception_table,
    );

    // A collection of frames and instructions that must fail.
    let mut frames = Vec::new();
    let empty = initialize_frame(&context).unwrap();
    frames.push(empty.clone());
    let mut with_long = empty.clone();
    with_long.stack.push(StackValue::new(Long)).unwrap();
    frames.push(with_long);
    let mut with_int = empty.clone();
    with_int.stack.push(StackValue::new(Integer)).unwrap();
    frames.push(with_int);

    let invalid = [
        instruction(0, 0x60, InstructionOperands::None), // iadd needs two ints
        instruction(0, 0x59, InstructionOperands::None), // dup on Long / empty
        instruction(0, 0x5C, InstructionOperands::None), // dup2 category rules
        instruction(0, 0xAC, InstructionOperands::None), // ireturn wrong type
        instruction(0, 0x2E, InstructionOperands::None), // iaload underflow
        instruction(0, 0xB1, InstructionOperands::None), // return with non-empty stack
    ];
    let mut checked = 0;
    for frame in &frames {
        let before = frame.snapshot();
        for inst in &invalid {
            let candidate = frame.clone();
            let result = evaluator.evaluate(inst, &candidate);
            if result.is_err() {
                assert_eq!(candidate.snapshot(), before, "frame mutated on failure");
                checked += 1;
            }
        }
    }
    assert!(checked >= 10, "too few atomicity checks: {checked}");
}

/// Invariant B: slot_count equals the sum of value slot widths.
#[test]
fn invariant_b_slot_count_consistent() {
    let values = [
        Integer,
        Float,
        Long,
        Double,
        Null,
        VerificationType::object("java/lang/String"),
    ];
    // Exhaustive sequences up to length 3 over the value alphabet.
    let mut sequences: Vec<Vec<VerificationType>> = vec![vec![]];
    for _ in 0..3 {
        let mut next = Vec::new();
        for seq in &sequences {
            for value in &values {
                let mut extended = seq.clone();
                extended.push(value.clone());
                next.push(extended);
            }
        }
        sequences.extend(next);
    }
    let mut checked = 0;
    for seq in &sequences {
        let slots: u32 = seq.iter().map(VerificationType::slot_width).sum();
        if slots > 16 {
            continue;
        }
        let mut stack = OperandStack::new(16);
        for value in seq {
            stack.push(StackValue::new(value.clone())).unwrap();
        }
        assert_eq!(stack.slot_count(), slots);
        assert_eq!(stack.value_count(), seq.len());
        checked += 1;
    }
    assert!(checked > 200, "slot sweep too small: {checked}");
}

/// Invariant C: snapshot round-trips exactly for varied frames.
#[test]
fn invariant_c_snapshot_round_trip() {
    let class = parsed("synthetic/ds003_locals.class");
    let method = &class.methods[0];
    let input = adapt_method(&class, method).unwrap();
    let context = MethodContext::build(&input).unwrap();
    let base = initialize_frame(&context).unwrap();
    let values = [Integer, Float, Long, Double, Null];
    let mut checked = 0;
    for stack_len in 0..=3 {
        for local_value in &values {
            let mut frame = base.clone();
            frame.locals.write(0, local_value.clone()).unwrap();
            for value in values.iter().take(stack_len) {
                frame.stack.push(StackValue::new(value.clone())).unwrap();
            }
            let snapshot = frame.snapshot();
            let restored =
                FrameState::restore(&snapshot, context.code.max_locals, context.code.max_stack)
                    .unwrap();
            assert_eq!(restored, frame);
            checked += 1;
        }
    }
    assert!(checked >= 20, "round-trip sweep too small: {checked}");
}

/// Invariant D: rebuilt StackMapTable offsets are strictly increasing.
#[test]
fn invariant_d_stackmap_offsets_monotonic() {
    let class = parsed("synthetic/ds010_stackmap.class");
    let mut methods_checked = 0;
    for method in &class.methods {
        let input = match adapt_method(&class, method) {
            Ok(input) => input,
            Err(_) => continue,
        };
        let context = MethodContext::build(&input).unwrap();
        let decoded = input.code.bytecode.as_ref().unwrap();
        let table = input.code.attributes.iter().find_map(|attribute| {
            if let classveil_engine::classfile::AttributeKind::Known(
                classveil_engine::classfile::KnownAttribute::StackMapTable(table),
            ) = &attribute.kind
            {
                Some(table)
            } else {
                None
            }
        });
        let Some(table) = table else { continue };
        let resolved = rebuild_frames(
            table,
            &context,
            &class.constant_pool,
            decoded,
            &SemanticLimits::default(),
        )
        .unwrap();
        for pair in resolved.windows(2) {
            assert!(
                pair[0].offset < pair[1].offset,
                "offsets not strictly increasing"
            );
        }
        methods_checked += 1;
    }
    assert!(
        methods_checked >= 7,
        "expected all seven encodings: {methods_checked}"
    );
}

/// Invariant E: validation is deterministic across repeated runs.
#[test]
fn invariant_e_validation_deterministic() {
    let root = corpus_root();
    let manifest_text = std::fs::read_to_string(root.join("manifest.json")).unwrap();
    let samples: Vec<serde_json::Value> = serde_json::from_str(&manifest_text).unwrap();
    let mut checked = 0;
    for sample in &samples {
        let path = sample["path"].as_str().unwrap();
        let bytes = std::fs::read(root.join(path)).unwrap();
        let Ok(parsed) = ClassParser::parse(&bytes, &ParseOptions::default()) else {
            continue;
        };
        let first =
            SemanticValidator::validate_class(&parsed.class_file, &SemanticOptions::default());
        let second =
            SemanticValidator::validate_class(&parsed.class_file, &SemanticOptions::default());
        assert_eq!(first, second, "non-deterministic validation for {path}");
        checked += 1;
    }
    assert!(checked >= 20, "determinism sweep too small: {checked}");
}

/// Mutation robustness: byte mutations and truncations of M2 samples
/// never panic the parser or the semantic validator.
#[test]
fn m2_mutations_never_panic() {
    let root = corpus_root();
    let representatives = [
        "synthetic/ds001_primitives.class",
        "synthetic/ds005_control.class",
        "synthetic/ds008_lifecycle.class",
        "synthetic/ds010_stackmap.class",
        "java8/SemanticCtor.class",
    ];
    let mut cases = 0usize;
    for path in representatives {
        let base = std::fs::read(root.join(path)).unwrap();
        for position in 0..base.len() {
            for replacement in [0x00u8, 0xFF, 0x80] {
                let mut bytes = base.clone();
                bytes[position] = replacement;
                if let Ok(parsed) = ClassParser::parse(&bytes, &ParseOptions::default()) {
                    let _ = SemanticValidator::validate_class(
                        &parsed.class_file,
                        &SemanticOptions::default(),
                    );
                }
                cases += 1;
            }
        }
        for length in 0..base.len() {
            if let Ok(parsed) = ClassParser::parse(&base[..length], &ParseOptions::default()) {
                let _ = SemanticValidator::validate_class(
                    &parsed.class_file,
                    &SemanticOptions::default(),
                );
            }
            cases += 1;
        }
    }
    assert!(cases > 2000, "mutation sweep too small: {cases}");
}
