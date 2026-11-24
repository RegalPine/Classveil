//! Per-stage timing probe (JRX-TECH-017 §18.4, M7-WF-02).
//!
//! §18.4 forbids recording only the total decompile latency, so this probe
//! drives every core engine stage through its own public entry point — exactly
//! the way the 22 fuzz targets do — and prints one JSON record per stage with
//! the sample count plus min / median / p95 / max microseconds. `scripts/test/
//! perf-report.sh` aggregates those records into
//! `docs/engineering/m7-performance-baseline.md`.
//!
//! `--repeat N` re-runs the whole per-class stage sequence N times, so every
//! stage — `total.class` included — accumulates N comparable samples.
//!
//! Not part of the delivery and never linked from a product target: it is a
//! measurement tool, so it duplicates the stage plumbing on purpose rather
//! than adding timing hooks to the production orchestrators.
//!
//! Usage: `cargo run --release -p classveil-engine --example stage_timing --
//!     [--repeat N] <class-file-or-directory> ...`

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::dataflow::{BlockTransfer, Direction, Lattice, solve};
use classveil_engine::analysis::defuse::build_def_use;
use classveil_engine::analysis::dominance::{compute_dominance, compute_post_dominance};
use classveil_engine::analysis::lifting::lift_method;
use classveil_engine::analysis::limits::{AnalysisLimits, CancellationToken as AnalysisToken};
use classveil_engine::analysis::loop_::analyze_loops;
use classveil_engine::analysis::orchestration::{
    AnalysisOptions, MethodAnalysisResult, MethodAnalyzer,
};
use classveil_engine::analysis::ssa::to_ssa;
use classveil_engine::analysis::type_analysis::TypePropagator;
use classveil_engine::classfile::structure::method_flags;
use classveil_engine::classfile::{ClassFile, ClassParser, MethodInfo, ParseOptions};
use classveil_engine::recovery::adapter::{adapt_method_analysis, build_model};
use classveil_engine::recovery::control_flow::{ControlFlowRecoveryRequest, recover_control_flow};
use classveil_engine::recovery::exception::{ExceptionRecoveryRequest, recover_exceptions};
use classveil_engine::recovery::expression::{ExpressionRecoveryRequest, recover_expressions};
use classveil_engine::recovery::limits::{CancellationToken, RecoveryBudget, RecoveryLimits};
use classveil_engine::recovery::model::JavaTypeTable;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryRequestId, RecoveryScopeDescriptor,
    recover_method, recover_with_cancellation,
};
use classveil_engine::recovery::statement::{StatementRecoveryRequest, recover_statements};
use classveil_engine::recovery::variable::{VariableRecoveryRequest, recover_variables};
use classveil_engine::semantic::input::adapt_method;
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;
use classveil_engine::semantic::validation::{SemanticOptions, SemanticValidator};

/// A counting semilattice for the data-flow framework stage: the solver cost is
/// what is being measured, so the domain deliberately stays trivial.
#[derive(Clone, PartialEq, Debug)]
struct Count(u32);

impl Lattice for Count {
    fn bottom() -> Self {
        Count(0)
    }
    fn top() -> Self {
        Count(u32::MAX)
    }
    fn meet(&self, other: &Self) -> Self {
        Count(self.0.min(other.0))
    }
}

struct Counting;

impl BlockTransfer for Counting {
    type State = Count;
    fn direction() -> Direction {
        Direction::Forward
    }
    fn transfer(
        &self,
        _cfg: &classveil_engine::analysis::cfg::ControlFlowGraph,
        block: classveil_engine::analysis::cfg::BasicBlockId,
        input: &Count,
    ) -> Count {
        Count(input.0.saturating_add(1).saturating_add(block.0))
    }
}

/// Microsecond samples per stage name.
type Samples = BTreeMap<&'static str, Vec<u64>>;

fn record(samples: &mut Samples, stage: &'static str, started: Instant) {
    samples
        .entry(stage)
        .or_default()
        .push(started.elapsed().as_micros() as u64);
}

/// Times one invocation of `measure`, records the sample and returns its value.
///
/// JRX-TECH-017 §18.4 asks for a per-stage distribution. The repetition that
/// makes min / median / p95 / max meaningful comes from running the whole class
/// pass `--repeat` times in `main`, so every stage and `total.class` share one
/// basis instead of the total silently covering N passes while the stages report
/// one.
fn timed<T>(samples: &mut Samples, stage: &'static str, measure: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let value = measure();
    record(samples, stage, started);
    value
}

fn percentile(sorted: &[u64], numerator: u64, denominator: u64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() as u64 - 1) * numerator / denominator) as usize;
    sorted[index]
}

fn emit(source: &str, stage: &str, mut samples: Vec<u64>) {
    samples.sort_unstable();
    let total: u64 = samples.iter().sum();
    println!(
        "{{\"source\":\"{source}\",\"stage\":\"{stage}\",\"samples\":{},\"total_us\":{total},\"min_us\":{},\"median_us\":{},\"p95_us\":{},\"max_us\":{}}}",
        samples.len(),
        samples.first().copied().unwrap_or_default(),
        percentile(&samples, 1, 2),
        percentile(&samples, 95, 100),
        samples.last().copied().unwrap_or_default(),
    );
}

fn collect_inputs(paths: &[String]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for path in paths {
        let path = PathBuf::from(path);
        if path.is_dir() {
            walk(&path, &mut files);
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "class") {
            out.push(path);
        }
    }
}

/// Times the M1–M3 analysis stages for one method, returning whether it was
/// analysable (a skipped method contributes no samples).
fn time_analysis_stages(
    samples: &mut Samples,
    class_file: &ClassFile,
    method: &MethodInfo,
    limits: &AnalysisLimits,
    token: &AnalysisToken,
) -> bool {
    let Ok(input) = timed(samples, "m2.adapt_method", || {
        adapt_method(class_file, method)
    }) else {
        return false;
    };

    timed(samples, "m2.semantic_validate", || {
        SemanticValidator::validate_method(class_file, method, &SemanticOptions::default())
    });

    let built = timed(samples, "m3.build_cfg", || build_cfg(&input, limits));
    let Some(cfg) = built.result else {
        return false;
    };

    let Ok(dom) = timed(samples, "m3.compute_dominance", || compute_dominance(&cfg)) else {
        return false;
    };

    timed(samples, "m3.compute_post_dominance", || {
        compute_post_dominance(&cfg)
    });
    timed(samples, "m3.analyze_loops", || {
        analyze_loops(&cfg, &dom.dominators)
    });

    let lifted = timed(samples, "m3.lift_method", || {
        lift_method(&input, &cfg, limits)
    });
    let Some(ir) = lifted.result else {
        return true;
    };

    let ssa_outcome = timed(samples, "m3.to_ssa", || to_ssa(&ir, &dom.dominators));
    let Some(ssa) = ssa_outcome.result else {
        return true;
    };

    let _ = timed(samples, "m3.build_def_use", || build_def_use(&ssa));
    timed(samples, "m3.dataflow_solve", || {
        solve(&cfg, &Counting, limits, token)
    });
    timed(samples, "m3.type_propagate", || {
        let hierarchy = BuiltinHierarchy::new();
        TypePropagator::propagate(&cfg, &ssa, &hierarchy, limits, token)
    });
    true
}

/// Times the M4 recovery stages for one method.
fn time_recovery_stages(
    samples: &mut Samples,
    class_file: &ClassFile,
    method: &MethodInfo,
    analysis: &MethodAnalysisResult,
    method_id: &classveil_engine::recovery::model::identity::JavaMethodId,
    limits: &RecoveryLimits,
    token: &CancellationToken,
) {
    let input = timed(samples, "m4.adapt_method_analysis", || {
        adapt_method_analysis(class_file, method, analysis)
    });
    if !input.body_allowed() {
        return;
    }
    // Every repetition starts from a fresh type table and budget, so the samples
    // measure the stage itself instead of a progressively exhausted budget.
    let expressions = timed(samples, "m4.recover_expressions", || {
        recover_expressions(ExpressionRecoveryRequest {
            input: &input,
            types: &mut JavaTypeTable::default(),
            options: Default::default(),
            limits: *limits,
            budget: &mut RecoveryBudget::new(u64::from(u32::MAX)),
            cancellation: token.clone(),
        })
    });
    let Some(expression_result) = expressions.result else {
        return;
    };
    let Some(graph) = expression_result.graph else {
        return;
    };

    let statements = timed(samples, "m4.recover_statements", || {
        recover_statements(StatementRecoveryRequest {
            input: &input,
            graph: &graph,
            options: Default::default(),
            limits: *limits,
            budget: &mut RecoveryBudget::new(u64::from(u32::MAX)),
            cancellation: token.clone(),
        })
    });
    let Some(statements) = statements.result else {
        return;
    };

    timed(samples, "m4.recover_control_flow", || {
        recover_control_flow(ControlFlowRecoveryRequest {
            input: &input,
            statements: &statements,
            graph: &graph,
            options: Default::default(),
            limits: *limits,
            budget: &mut RecoveryBudget::new(u64::from(u32::MAX)),
            cancellation: token.clone(),
        })
    });
    timed(samples, "m4.recover_exceptions", || {
        recover_exceptions(ExceptionRecoveryRequest {
            input: &input,
            statements: &statements,
            graph: &graph,
            options: Default::default(),
            limits: *limits,
            budget: &mut RecoveryBudget::new(u64::from(u32::MAX)),
            cancellation: token.clone(),
        })
    });
    timed(samples, "m4.recover_variables", || {
        recover_variables(VariableRecoveryRequest {
            input: &input,
            statements: &statements,
            graph: &graph,
            options: Default::default(),
            limits: *limits,
            budget: &mut RecoveryBudget::new(u64::from(u32::MAX)),
            cancellation: token.clone(),
        })
    });

    // Aggregate per-method stage: the orchestrator's own entry point, so the
    // sub-stage samples above can be compared against it (§18.4 requires the
    // per-stage breakdown, not only a total, and the delta is the glue cost).
    timed(samples, "m4.recover_method", || {
        recover_method(
            &input,
            method_id,
            method.access_flags & method_flags::ABSTRACT != 0,
            method.access_flags & method_flags::NATIVE != 0,
            limits,
            &mut RecoveryBudget::new(u64::from(u32::MAX)),
            token,
        )
    });
}

fn time_class(samples: &mut Samples, path: &Path, bytes: &[u8]) {
    let parsed = timed(samples, "m1.parse_class", || {
        ClassParser::parse(bytes, &ParseOptions::default())
    });
    let Ok(parsed) = parsed else { return };
    let class_file = &parsed.class_file;

    let limits = AnalysisLimits::default();
    let analysis_token = AnalysisToken::new();
    let analyses = timed(samples, "m3.analyze_class", || {
        MethodAnalyzer::analyze_class(class_file, &AnalysisOptions::default())
    });

    let model = timed(samples, "m4.build_model", || {
        build_model(class_file, &analyses.methods)
    });

    let recovery_limits = RecoveryLimits::default();
    let token = CancellationToken::new();
    for (index, method) in class_file.methods.iter().enumerate() {
        let Some(analysis) = analyses.methods.get(index) else {
            continue;
        };
        time_analysis_stages(samples, class_file, method, &limits, &analysis_token);
        let Some(declaration) = model.class.methods.get(index) else {
            continue;
        };
        time_recovery_stages(
            samples,
            class_file,
            method,
            analysis,
            &declaration.method_id,
            &recovery_limits,
            &token,
        );
    }

    let request = RecoveryRequest {
        request_id: RecoveryRequestId(
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ),
        inputs: vec![RecoveryInput::ClassBytes(bytes.to_vec())],
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    };
    timed(samples, "m4.recover_class", || {
        recover_method_chain(&request);
    });
}

/// The recovery entry point used for the aggregate stage.
fn recover_method_chain(request: &RecoveryRequest) {
    let _ = recover_with_cancellation(request, CancellationToken::new());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut repeat = 1usize;
    let mut inputs: Vec<String> = Vec::new();
    let mut cursor = 0usize;
    while cursor < args.len() {
        if args[cursor] == "--repeat" && cursor + 1 < args.len() {
            repeat = args[cursor + 1].parse().unwrap_or(1).max(1);
            cursor += 2;
        } else {
            inputs.push(args[cursor].clone());
            cursor += 1;
        }
    }
    if inputs.is_empty() {
        eprintln!("usage: stage_timing [--repeat N] <class-file-or-directory> ...");
        std::process::exit(2);
    }

    let files = collect_inputs(&inputs);
    let stdout = std::io::stdout();
    let mut lock = stdout.lock();
    let _ = lock.flush();
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else {
            eprintln!("skipping unreadable {}", path.display());
            continue;
        };
        let mut samples: Samples = BTreeMap::new();
        for _ in 0..repeat.max(1) {
            let started = Instant::now();
            time_class(&mut samples, path, &bytes);
            record(&mut samples, "total.class", started);
        }
        let source = path.to_string_lossy().replace('\\', "/");
        for (stage, values) in samples {
            // Silence sub-microsecond noise on stages that never ran.
            if values.is_empty() {
                continue;
            }
            emit(&source, stage, values);
        }
    }
}
