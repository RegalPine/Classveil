#![no_main]

//! Frame transition fuzz target (JRX-M2-010 FZ-001/006): instruction
//! semantic query plus evaluation against constructed frames must never
//! panic, and failures must leave the input frame untouched.

use classveil_engine::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::evaluator::Evaluator;
use classveil_engine::semantic::frame::context::MethodContext;
use classveil_engine::semantic::frame::state::initialize_frame;
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::instruction::registry::semantic_definition;
use classveil_engine::semantic::stack::StackValue;
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::types::VerificationType;
use libfuzzer_sys::fuzz_target;

const FIXTURE: &[u8] = include_bytes!("../../tests/corpus/m2/synthetic/ds008_lifecycle.class");

fuzz_target!(|data: &[u8]| {
    let parsed = match ClassParser::parse(FIXTURE, &ParseOptions::default()) {
        Ok(parsed) => parsed,
        Err(_) => return,
    };
    let class = &parsed.class_file;
    let method = &class.methods[0];
    let input = match adapt_method(class, method) {
        Ok(input) => input,
        Err(_) => return,
    };
    let context = match MethodContext::build(&input) {
        Ok(context) => context,
        Err(_) => return,
    };
    let hierarchy = BuiltinHierarchy::with_class_file(class);
    let evaluator = Evaluator::new(&context, &hierarchy, &class.constant_pool, &input.code.exception_table);
    let base = match initialize_frame(&context) {
        Ok(frame) => frame,
        Err(_) => return,
    };
    for chunk in data.chunks(2) {
        let opcode = chunk[0];
        let Some(definition) = semantic_definition(opcode) else {
            continue;
        };
        let mut frame = base.clone();
        let _ = frame.stack.push(StackValue::new(VerificationType::Integer));
        if chunk.get(1).copied().unwrap_or(0) % 2 == 0 {
            let _ = frame.stack.push(StackValue::new(VerificationType::object("java/lang/String")));
        }
        let instruction = RawInstruction {
            offset: 0,
            opcode,
            mnemonic: definition.mnemonic,
            length: 1,
            operand_bytes: Vec::new(),
            operands: InstructionOperands::None,
        };
        let before = frame.snapshot();
        let result = evaluator.evaluate(&instruction, &frame);
        if result.is_err() {
            assert_eq!(frame.snapshot(), before);
        }
    }
});