//! Performance baseline harness (JRX-M1-009 §16, DEL-M1-014).
//!
//! Ignored by default; run explicitly in release mode:
//!
//! ```text
//! cargo test --release -p classveil-engine --test perf_baseline -- --ignored
//! ```
//!
//! Measures parse/validate latency (median, P95), corpus throughput and
//! large-class stability, then writes the environment-annotated baseline to
//! `docs/engineering/m1-performance-baseline.md`. No external bench crates:
//! deterministic timing with `std::time::Instant` per the frozen M1 plan.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use classveil_engine::classfile::validation::ClassValidator;
use classveil_engine::classfile::{ClassParser, ParseOptions};
use serde::Deserialize;

const ITERATIONS: usize = 30;
const WARMUP: usize = 5;
const LARGE_METHODS: usize = 500;
const LARGE_FILLERS: usize = 4000;
const LARGE_REPEATS: usize = 20;

#[derive(Deserialize)]
struct Sample {
    path: String,
    expected: String,
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn valid_samples() -> Vec<(String, Vec<u8>)> {
    let root = workspace_root().join("tests/corpus");
    let text = std::fs::read_to_string(root.join("manifest.json")).expect("manifest.json");
    let samples: Vec<Sample> = serde_json::from_str(&text).expect("manifest parse");
    samples
        .iter()
        .filter(|s| s.expected != "error")
        .map(|s| {
            let bytes = std::fs::read(root.join(&s.path)).expect("sample unreadable");
            (s.path.clone(), bytes)
        })
        .collect()
}

fn percentile(sorted: &[Duration], pct: f64) -> Duration {
    let rank = ((pct / 100.0) * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn micros(d: Duration) -> f64 {
    d.as_secs_f64() * 1_000_000.0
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

/// Builds a syntactically valid Java 8 class with many methods and a large
/// constant pool, entirely from owned bytes (no test-internal builders).
fn build_large_class(methods: usize, fillers: usize) -> Vec<u8> {
    fn u2(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_be_bytes());
    }
    fn u4(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_be_bytes());
    }
    fn utf8(out: &mut Vec<u8>, text: &str) {
        out.push(1);
        u2(out, text.len() as u16);
        out.extend_from_slice(text.as_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
    u2(&mut out, 0); // minor
    u2(&mut out, 52); // major: Java 8

    // Constant pool layout (1-based):
    // 1 "PerfLarge", 2 "java/lang/Object", 3 Class#1, 4 Class#2,
    // 5 "()V", 6 "Code", 7.. method names, then filler Utf8 entries.
    let count = 6 + methods + fillers + 1;
    u2(&mut out, count as u16);
    utf8(&mut out, "PerfLarge");
    utf8(&mut out, "java/lang/Object");
    out.push(7);
    u2(&mut out, 1);
    out.push(7);
    u2(&mut out, 2);
    utf8(&mut out, "()V");
    utf8(&mut out, "Code");
    for i in 0..methods {
        utf8(&mut out, &format!("m{i:04}"));
    }
    for i in 0..fillers {
        utf8(&mut out, &format!("f{i:05}"));
    }

    u2(&mut out, 0x0021); // public super
    u2(&mut out, 3); // this_class
    u2(&mut out, 4); // super_class
    u2(&mut out, 0); // interfaces
    u2(&mut out, 0); // fields
    u2(&mut out, methods as u16);
    for i in 0..methods {
        u2(&mut out, 0x0001); // public
        u2(&mut out, (7 + i) as u16); // name
        u2(&mut out, 5); // descriptor ()V
        u2(&mut out, 1); // one attribute: Code
        u2(&mut out, 6); // "Code"
        u4(&mut out, 13); // attribute length
        u2(&mut out, 1); // max_stack
        u2(&mut out, 1); // max_locals
        u4(&mut out, 1); // code_length
        out.push(0xB1); // return
        u2(&mut out, 0); // exception_table_length
        u2(&mut out, 0); // code attributes_count
    }
    u2(&mut out, 0); // class attributes
    out
}

#[test]
#[ignore = "performance baseline; run in release with --ignored"]
fn performance_baseline() {
    if cfg!(debug_assertions) {
        panic!(
            "run the baseline in release mode: cargo test --release --test perf_baseline -- --ignored"
        );
    }
    let samples = valid_samples();
    assert!(samples.len() >= 40, "corpus unexpectedly small");
    let options = ParseOptions::default();

    // --- Parse latency over the whole valid corpus ---
    for (path, bytes) in samples.iter().take(WARMUP) {
        let _ = ClassParser::parse(bytes, &options).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    let mut parse_times = Vec::new();
    let mut per_sample = Vec::new();
    let mut total_bytes = 0u64;
    let mut total_parse = Duration::ZERO;
    for (path, bytes) in &samples {
        let mut sample_times = Vec::new();
        for _ in 0..ITERATIONS {
            let start = Instant::now();
            let parsed =
                ClassParser::parse(bytes, &options).unwrap_or_else(|e| panic!("{path}: {e}"));
            let elapsed = start.elapsed();
            std::hint::black_box(&parsed);
            sample_times.push(elapsed);
            parse_times.push(elapsed);
            total_bytes += bytes.len() as u64;
            total_parse += elapsed;
        }
        sample_times.sort();
        per_sample.push((
            path.clone(),
            bytes.len(),
            percentile(&sample_times, 50.0),
            percentile(&sample_times, 95.0),
        ));
    }
    parse_times.sort();
    let parse_median = percentile(&parse_times, 50.0);
    let parse_p95 = percentile(&parse_times, 95.0);
    let throughput_mb_s = total_bytes as f64 / total_parse.as_secs_f64() / (1024.0 * 1024.0);

    // --- Validate latency (model already parsed) ---
    let models: Vec<_> = samples
        .iter()
        .map(|(path, bytes)| {
            (
                path.clone(),
                ClassParser::parse(bytes, &options)
                    .unwrap_or_else(|e| panic!("{path}: {e}"))
                    .class_file,
            )
        })
        .collect();
    let mut validate_times = Vec::new();
    for (_, model) in &models {
        for _ in 0..WARMUP {
            std::hint::black_box(ClassValidator::validate(model));
        }
        for _ in 0..ITERATIONS {
            let start = Instant::now();
            let report = ClassValidator::validate(model);
            let elapsed = start.elapsed();
            std::hint::black_box(&report);
            validate_times.push(elapsed);
        }
    }
    validate_times.sort();
    let validate_median = percentile(&validate_times, 50.0);
    let validate_p95 = percentile(&validate_times, 95.0);

    // --- Large-class stability: repeated parses stay correct and bounded ---
    let large = build_large_class(LARGE_METHODS, LARGE_FILLERS);
    let mut large_times = Vec::new();
    let mut reference: Option<usize> = None;
    for _ in 0..LARGE_REPEATS {
        let start = Instant::now();
        let parsed = ClassParser::parse(&large, &options).expect("large class must parse");
        let elapsed = start.elapsed();
        assert!(
            !parsed.diagnostics.iter().any(|d| d.is_error()),
            "large class produced errors: {:?}",
            parsed.diagnostics
        );
        assert_eq!(parsed.class_file.methods.len(), LARGE_METHODS);
        let fingerprint = parsed.diagnostics.len();
        match reference {
            None => reference = Some(fingerprint),
            Some(expected) => assert_eq!(fingerprint, expected, "unstable diagnostics"),
        }
        std::hint::black_box(&parsed);
        large_times.push(elapsed);
    }
    large_times.sort();
    let large_median = percentile(&large_times, 50.0);
    let large_p95 = percentile(&large_times, 95.0);

    // Loose sanity bounds: catch pathological regressions, not noise.
    assert!(
        parse_median < Duration::from_millis(50),
        "parse median regressed"
    );
    assert!(
        large_median < Duration::from_millis(500),
        "large parse regressed"
    );

    // --- Environment metadata + report ---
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
    per_sample.sort_by_key(|s| std::cmp::Reverse(s.2));

    let mut report = String::new();
    report.push_str("# M1 Performance Baseline\n\n");
    report.push_str(
        "Generated by `cargo test --release -p classveil-engine --test perf_baseline -- --ignored` \
         (`crates/classveil-engine/tests/perf_baseline.rs`). Timing harness: `std::time::Instant`, \
         no external bench dependencies (frozen M1 plan decision 5).\n\n",
    );
    report.push_str("## Environment\n\n");
    report.push_str("| Item | Value |\n|---|---|\n");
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
        "| Corpus samples | {} valid (of manifest) |\n",
        samples.len()
    ));
    report.push_str(&format!(
        "| Iterations | {ITERATIONS} per sample ({WARMUP} warmup), {LARGE_REPEATS} large-class repeats |\n\n"
    ));
    report.push_str("## Results\n\n");
    report.push_str("| Metric | Median | P95 |\n|---|---|---|\n");
    report.push_str(&format!(
        "| Parse latency (full pipeline incl. validation) | {:.1} µs | {:.1} µs |\n",
        micros(parse_median),
        micros(parse_p95)
    ));
    report.push_str(&format!(
        "| Validate latency (model only) | {:.1} µs | {:.1} µs |\n",
        micros(validate_median),
        micros(validate_p95)
    ));
    report.push_str(&format!(
        "| Large class parse ({} KiB, {LARGE_METHODS} methods, {} CP entries) | {:.1} µs | {:.1} µs |\n",
        large.len() / 1024,
        6 + LARGE_METHODS + LARGE_FILLERS,
        micros(large_median),
        micros(large_p95)
    ));
    report.push_str(&format!(
        "\nCorpus throughput: **{throughput_mb_s:.1} MiB/s** \
         ({total_bytes} bytes over {} timed parses).\n\n",
        parse_times.len()
    ));
    report.push_str("## Slowest samples (median parse)\n\n");
    report.push_str("| Sample | Size (bytes) | Median | P95 |\n|---|---|---|---|\n");
    for (path, size, median, p95) in per_sample.iter().take(5) {
        report.push_str(&format!(
            "| {path} | {size} | {:.1} µs | {:.1} µs |\n",
            micros(*median),
            micros(*p95)
        ));
    }
    report.push_str(
        "\n## Notes\n\n\
         - Single-run local baseline (Apple silicon laptop); numbers are indicative, \
         not CI-enforced thresholds. Regression guards in the test are deliberately loose \
         (parse median < 50 ms, large-class median < 500 ms).\n\
         - Large-class stability: 20 repeated parses of a synthetic 500-method class all \
         succeeded with identical diagnostic fingerprints.\n\
         - Re-run after any parser hot-path change and commit the refreshed report.\n",
    );
    let dest = workspace_root().join("docs/engineering/m1-performance-baseline.md");
    std::fs::write(&dest, report).expect("write baseline report");
    println!("baseline written to {}", dest.display());
}
