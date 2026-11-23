//! M3 analysis performance baseline (JRX-M3-012 §19, PERF S1~S7).
//!
//! Ignored by default; run explicitly in release mode:
//!
//! ```text
//! cargo test --release -p classveil-engine --test analysis_perf -- --ignored
//! ```
//!
//! Deterministic `std::time::Instant` timing (no external bench crates,
//! frozen plan decision 10). Writes the environment-annotated baseline
//! to `docs/engineering/m3-performance-baseline.md`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use classveil_engine::analysis::cfg_builder::build_cfg;
use classveil_engine::analysis::defuse::build_def_use;
use classveil_engine::analysis::dominance::{compute_dominance, compute_post_dominance};
use classveil_engine::analysis::lifting::lift_method;
use classveil_engine::analysis::limits::{AnalysisLimits, CancellationToken};
use classveil_engine::analysis::loop_::analyze_loops;
use classveil_engine::analysis::orchestration::{AnalysisOptions, MethodAnalyzer};
use classveil_engine::analysis::ssa::to_ssa;
use classveil_engine::analysis::type_analysis::TypePropagator;
use classveil_engine::classfile::{ClassFile, ClassParser, MethodInfo, ParseOptions};
use classveil_engine::semantic::input::{adapt_method, method_label};
use classveil_engine::semantic::types::hierarchy::BuiltinHierarchy;

const ITERATIONS: usize = 30;
const WARMUP: usize = 3;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn corpus_m3() -> PathBuf {
    workspace_root().join("tests/corpus/m3")
}

fn percentile(sorted: &[Duration], pct: f64) -> Duration {
    let rank = ((pct / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000.0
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

/// All liftable (major 49/52, non-legacy) sample classes.
fn models() -> Vec<ClassFile> {
    let mut out = Vec::new();
    for rel in [
        "synthetic/m3_02_diamond.class",
        "synthetic/m3_03_loop.class",
        "synthetic/m3_04_nested.class",
        "synthetic/m3_05_tableswitch.class",
        "synthetic/m3_07_trycatch.class",
        "synthetic/m3_13_big_method.class",
        "java8/LoopNested.class",
        "java8/LoopWhile.class",
        "java8/SwitchForms.class",
        "java8/TryCatchBasic.class",
        "java8/RecursiveFib.class",
    ] {
        let bytes = std::fs::read(corpus_m3().join(rel)).expect("sample");
        out.push(
            ClassParser::parse(&bytes, &ParseOptions::default())
                .expect("parse")
                .class_file,
        );
    }
    out
}

fn concrete_methods(class: &ClassFile) -> Vec<&MethodInfo> {
    class
        .methods
        .iter()
        .filter(|m| m.access_flags & 0x0400 == 0 && m.access_flags & 0x0100 == 0)
        .collect()
}

fn peak_rss_kib() -> u64 {
    // Best-effort self RSS via `ps`; 0 when unavailable.
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output();
    match output {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .unwrap_or(0),
        Err(_) => 0,
    }
}

#[test]
#[ignore = "performance baseline; run in release with --ignored"]
fn analysis_performance_baseline() {
    if cfg!(debug_assertions) {
        panic!("run in release: cargo test --release --test analysis_perf -- --ignored");
    }
    let limits = AnalysisLimits::default();
    let cancel = CancellationToken::new();
    let hierarchy = BuiltinHierarchy::new();
    let classes = models();

    // One representative method with real control flow for the
    // per-stage micro measurements.
    let class = &classes[6]; // java8/LoopNested.class
    let method = concrete_methods(class)
        .into_iter()
        .find(|m| method_label(class, m).contains("pairCount"))
        .expect("pairCount present");
    let input = adapt_method(class, method).unwrap();
    let cfg = build_cfg(&input, &limits).result.expect("cfg");
    let dom = compute_dominance(&cfg).expect("dom");
    let ir = lift_method(&input, &cfg, &limits).result.expect("ir");
    let ssa = to_ssa(&ir, &dom.dominators).result.expect("ssa");

    let mut results: Vec<(String, Duration, Duration)> = Vec::new();
    let mut iterations = Vec::new();

    let (median, p95) = measure(|| {
        let _ = build_cfg(&input, &limits);
    });
    results.push(("S1 CFG build (LoopNested.pairCount)".into(), median, p95));

    let (median, p95) = measure(|| {
        let _ = compute_dominance(&cfg);
        let _ = compute_post_dominance(&cfg);
    });
    results.push(("S2 dominance + post (same)".into(), median, p95));

    let (median, p95) = measure(|| {
        let _ = analyze_loops(&cfg, &dom.dominators);
    });
    results.push(("S3 loop forest (same)".into(), median, p95));

    let (median, p95) = measure(|| {
        let _ = lift_method(&input, &cfg, &limits);
    });
    results.push(("S4 bytecode lifting (same)".into(), median, p95));

    let (median, p95) = measure(|| {
        let ssa = to_ssa(&ir, &dom.dominators).result.unwrap();
        let _ = build_def_use(&ssa);
    });
    results.push(("S5 SSA + def-use (same)".into(), median, p95));

    let (median, p95) = measure(|| {
        let propagated = TypePropagator::propagate(&cfg, &ssa, &hierarchy, &limits, &cancel);
        iterations.push(propagated.result.map(|r| r.iterations).unwrap_or(0));
    });
    results.push(("S6 type propagation (same)".into(), median, p95));

    // S7: full pipeline batch over the whole measured model set.
    let (median, p95) = measure(|| {
        for class in &classes {
            let _ = MethodAnalyzer::analyze_class(class, &AnalysisOptions::default());
        }
    });
    results.push(("S7 full pipeline (11-class batch)".into(), median, p95));

    let rss = peak_rss_kib();
    let max_fp = iterations.iter().max().copied().unwrap_or(0);

    let mut report = String::new();
    report.push_str("# M3 Analysis Performance Baseline\n\n");
    report.push_str(&format!(
        "Generated by `cargo test --release -p classveil-engine --test analysis_perf -- --ignored`.\n\n\
         - Platform: macOS (aarch64-apple-darwin), {} iterations after {} warmups\n\
         - Models: 11 m3 corpus classes (synthetic shapes + javac fixtures)\n\
         - Peak RSS (self, `ps`): {rss} KiB\n\
         - Max fixed-point iterations observed (S6): {max_fp}\n\n",
        ITERATIONS, WARMUP
    ));
    report.push_str("## Results (S1~S7)\n\n| Scenario | Median | P95 |\n|---|---|---|\n");
    for (name, median, p95) in &results {
        report.push_str(&format!(
            "| {name} | {:.3} ms | {:.3} ms |\n",
            millis(*median),
            millis(*p95)
        ));
    }
    report.push_str(
        "\n## Notes\n\n\
         - Indicative single-run local baseline; regression guard is deliberately loose.\n\
         - Budget exhaustion paths (Partial) are excluded from timing by construction of\n\
           the corpus; the m3_13_big pressure sample participates only through S7.\n\
         - Re-run after any analysis hot-path change and commit the refreshed report.\n",
    );
    let dest = workspace_root().join("docs/engineering/m3-performance-baseline.md");
    std::fs::write(&dest, report).expect("write baseline report");
    println!("baseline written to {}", dest.display());
}
