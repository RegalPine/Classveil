//! M2 semantic performance baseline (JRX-M2-010 §16, PERF-001..010).
//!
//! Ignored by default; run explicitly in release mode:
//!
//! ```text
//! cargo test --release -p classveil-engine --test semantic_perf -- --ignored
//! ```
//!
//! Deterministic `std::time::Instant` timing (no external bench crates,
//! frozen M2 decision 9). Writes the environment-annotated baseline to
//! `docs/engineering/m2-performance-baseline.md`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use classveil_engine::classfile::bytecode::instruction::{InstructionOperands, RawInstruction};
use classveil_engine::classfile::{ClassParser, ParseOptions};
use classveil_engine::semantic::SemanticLimits;
use classveil_engine::semantic::effect::resolve_fixed;
use classveil_engine::semantic::evaluator::Evaluator;
use classveil_engine::semantic::frame::context::MethodContext;
use classveil_engine::semantic::frame::state::initialize_frame;
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::instruction::registry::semantic_definition;
use classveil_engine::semantic::stack::{OperandStack, StackOperation, StackValue};
use classveil_engine::semantic::stackmap::{compare_frame, rebuild_frames};
use classveil_engine::semantic::types::VerificationType;
use classveil_engine::semantic::types::compatibility::is_assignable;
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::validation::{SemanticOptions, SemanticValidator};

const ITERATIONS: usize = 200;
const WARMUP: usize = 20;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn corpus_m2() -> PathBuf {
    workspace_root().join("tests/corpus/m2")
}

fn percentile(sorted: &[Duration], pct: f64) -> Duration {
    let rank = ((pct / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn micros(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000_000.0
}

fn measure(mut f: impl FnMut()) -> (Duration, Duration) {
    for _ in 0..WARMUP {
        f();
    }
    let mut times = Vec::with_capacity(ITERATIONS);
    for _ in 0..ITERATIONS {
        let start = Instant::now();
        f();
        times.push(start.elapsed());
    }
    times.sort();
    (percentile(&times, 50.0), percentile(&times, 95.0))
}

fn command_output(program: &str, args: &[&str]) -> String {
    std::process::Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

fn fixture_class() -> classveil_engine::classfile::ClassFile {
    let bytes = std::fs::read(corpus_m2().join("synthetic/ds008_lifecycle.class")).unwrap();
    ClassParser::parse(&bytes, &ParseOptions::default())
        .unwrap()
        .class_file
}

#[test]
#[ignore = "performance baseline; run in release with --ignored"]
fn semantic_performance_baseline() {
    if cfg!(debug_assertions) {
        panic!("run in release: cargo test --release --test semantic_perf -- --ignored");
    }
    let class = fixture_class();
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
    let base = initialize_frame(&context).unwrap();
    let mut results: Vec<(&str, Duration, Duration)> = Vec::new();

    // PERF-001: single instruction semantic definition query.
    let (m, p) = measure(|| {
        std::hint::black_box(semantic_definition(0x60));
    });
    results.push(("PERF-001 instruction semantic query", m, p));

    // PERF-002: stack push/pop.
    let (m, p) = measure(|| {
        let mut stack = OperandStack::new(8);
        for _ in 0..4 {
            stack
                .push(StackValue::new(VerificationType::Integer))
                .unwrap();
        }
        for _ in 0..4 {
            stack.pop().unwrap();
        }
        std::hint::black_box(&stack);
    });
    results.push(("PERF-002 stack push/pop", m, p));

    // PERF-003: dup family operations.
    let (m, p) = measure(|| {
        let mut stack = OperandStack::new(8);
        stack
            .push(StackValue::new(VerificationType::Integer))
            .unwrap();
        stack.apply(StackOperation::Dup).unwrap();
        stack.apply(StackOperation::DupX1).unwrap();
        stack.apply(StackOperation::Swap).unwrap();
        std::hint::black_box(&stack);
    });
    results.push(("PERF-003 dup operations", m, p));

    // PERF-004: local load/store.
    let (m, p) = measure(|| {
        let mut frame = base.clone();
        frame.locals.write(0, VerificationType::Integer).unwrap();
        std::hint::black_box(frame.locals.read(0).unwrap());
    });
    results.push(("PERF-004 local load/store", m, p));

    // PERF-005: verification type comparison.
    let string = VerificationType::object("java/lang/String");
    let object = VerificationType::object("java/lang/Object");
    let (m, p) = measure(|| {
        std::hint::black_box(is_assignable(&string, &object, &hierarchy));
    });
    results.push(("PERF-005 verification type comparison", m, p));

    // PERF-006: stack effect resolution.
    let (m, p) = measure(|| {
        std::hint::black_box(resolve_fixed(0x60));
    });
    results.push(("PERF-006 stack effect resolution", m, p));

    // PERF-007: frame transition (evaluate iadd on a prepared frame).
    let iadd = RawInstruction {
        offset: 0,
        opcode: 0x60,
        mnemonic: "iadd",
        length: 1,
        operand_bytes: Vec::new(),
        operands: InstructionOperands::None,
    };
    let mut two_ints = base.clone();
    two_ints
        .stack
        .push(StackValue::new(VerificationType::Integer))
        .unwrap();
    two_ints
        .stack
        .push(StackValue::new(VerificationType::Integer))
        .unwrap();
    let (m, p) = measure(|| {
        let result = evaluator.evaluate(&iadd, &two_ints).unwrap();
        std::hint::black_box(&result);
    });
    results.push(("PERF-007 frame transition", m, p));

    // PERF-008: StackMapTable reconstruction (ds010, seven encodings).
    let sm_bytes = std::fs::read(corpus_m2().join("synthetic/ds010_stackmap.class")).unwrap();
    let sm_class = ClassParser::parse(&sm_bytes, &ParseOptions::default())
        .unwrap()
        .class_file;
    let sm_method = &sm_class.methods[0];
    let sm_input = adapt_method(&sm_class, sm_method).unwrap();
    let sm_context = MethodContext::build(&sm_input).unwrap();
    let sm_decoded = sm_input.code.bytecode.as_ref().unwrap();
    let sm_table = sm_input
        .code
        .attributes
        .iter()
        .find_map(|a| {
            if let classveil_engine::classfile::AttributeKind::Known(
                classveil_engine::classfile::KnownAttribute::StackMapTable(t),
            ) = &a.kind
            {
                Some(t)
            } else {
                None
            }
        })
        .unwrap();
    let (m, p) = measure(|| {
        let resolved = rebuild_frames(
            sm_table,
            &sm_context,
            &sm_class.constant_pool,
            sm_decoded,
            &SemanticLimits::default(),
        )
        .unwrap();
        std::hint::black_box(&resolved);
    });
    results.push(("PERF-008 StackMapTable reconstruction", m, p));

    // PERF-009: frame compatibility.
    let resolved = rebuild_frames(
        sm_table,
        &sm_context,
        &sm_class.constant_pool,
        sm_decoded,
        &SemanticLimits::default(),
    )
    .unwrap();
    let sm_frame = initialize_frame(&sm_context).unwrap();
    let declared = &resolved[0];
    let (m, p) = measure(|| {
        std::hint::black_box(compare_frame(declared, &sm_frame, &hierarchy));
    });
    results.push(("PERF-009 frame compatibility", m, p));

    // PERF-010: method semantic validation over the m2 corpus.
    let manifest_text = std::fs::read_to_string(corpus_m2().join("manifest.json")).unwrap();
    let samples: Vec<serde_json::Value> = serde_json::from_str(&manifest_text).unwrap();
    let models: Vec<_> = samples
        .iter()
        .filter_map(|s| {
            let path = s["path"].as_str()?;
            let bytes = std::fs::read(corpus_m2().join(path)).ok()?;
            ClassParser::parse(&bytes, &ParseOptions::default())
                .ok()
                .map(|p| p.class_file)
        })
        .collect();
    let (m, p) = measure(|| {
        for model in &models {
            std::hint::black_box(SemanticValidator::validate_class(
                model,
                &SemanticOptions::default(),
            ));
        }
    });
    results.push(("PERF-010 method semantic validation (corpus batch)", m, p));

    // Loose regression guard: single-instruction query stays sub-microsecond-ish.
    assert!(
        results[0].1 < Duration::from_millis(1),
        "semantic query regressed"
    );

    // Environment metadata + report.
    let cpu = if cfg!(target_os = "macos") {
        command_output("sysctl", &["-n", "machdep.cpu.brand_string"])
    } else {
        command_output(
            "sh",
            &["-c", "grep -m1 'model name' /proc/cpuinfo | cut -d: -f2"],
        )
    };
    let rustc = command_output("rustc", &["--version"]);
    let date = command_output("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]);

    let mut report = String::new();
    report.push_str("# M2 Semantic Performance Baseline\n\n");
    report.push_str(
        "Generated by `cargo test --release -p classveil-engine --test semantic_perf -- --ignored` \
         (`crates/classveil-engine/tests/semantic_perf.rs`). Timing harness: `std::time::Instant`, \
         no external bench dependencies (frozen M2 decision 9).\n\n",
    );
    report.push_str("## Environment\n\n| Item | Value |\n|---|---|\n");
    report.push_str(&format!("| Recorded (UTC) | {date} |\n"));
    report.push_str(&format!("| CPU | {cpu} |\n"));
    report.push_str(&format!(
        "| OS / arch | {} {} / {} |\n",
        std::env::consts::OS,
        command_output("sw_vers", &["-productVersion"]),
        std::env::consts::ARCH
    ));
    report.push_str(&format!("| rustc | {rustc} |\n"));
    report.push_str("| Profile | release (opt-level 3) |\n");
    report.push_str(&format!(
        "| Iterations | {ITERATIONS} ({WARMUP} warmup) |\n"
    ));
    report.push_str(&format!(
        "| Validation batch | {} m2 corpus classes |\n\n",
        models.len()
    ));
    report.push_str("## Results (PERF-001..010)\n\n");
    report.push_str("| Metric | Median | P95 |\n|---|---|---|\n");
    for (name, median, p95) in &results {
        report.push_str(&format!(
            "| {name} | {:.3} µs | {:.3} µs |\n",
            micros(*median),
            micros(*p95)
        ));
    }
    report.push_str(
        "\n## Notes\n\n\
         - Single-run local baseline (Apple silicon laptop); numbers are indicative, not \
         CI-enforced thresholds. The regression guard is deliberately loose.\n\
         - PERF-010 measures a full batch validation of the m2 corpus per iteration; \
         divide by the batch size for an approximate per-class figure.\n\
         - Re-run after any semantic hot-path change and commit the refreshed report.\n",
    );
    let dest = workspace_root().join("docs/engineering/m2-performance-baseline.md");
    std::fs::write(&dest, report).expect("write baseline report");
    println!("baseline written to {}", dest.display());
}
