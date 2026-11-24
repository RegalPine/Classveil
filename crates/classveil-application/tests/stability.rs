//! Stability scenarios (JRX-TECH-017 §18, JRX-TECH-020 §11.3, M7-WF-02 ST-xxx).
//!
//! These drive the real `EnginePipeline` (M1–M4) over genuine corpus bytes with
//! in-memory input ports, so the *stability* properties the release gate cares
//! about are measured at the application boundary: large batches, oversized
//! methods, deep control flow, exception-bearing bytecode, cooperative
//! cancellation convergence, resource-limit degradation, long-run allocation
//! behaviour and registry hygiene.
//!
//! Crate placement: JRX-TECH-003 keeps `classveil-application` free of
//! `classveil-infrastructure` (Infrastructure depends on Application, so a
//! dev-dependency would be a cargo cycle). The three scenarios that need a real
//! archive reader, a SQLite handle or a real disk live in
//! `crates/classveil-infrastructure/tests/stability.rs` and continue the same
//! ST-xxx sequence (ST-001, ST-007, ST-008, ST-012).
//!
//! Every test takes `EXCLUSIVE` because the resident-size probe below reads this
//! process's own memory: serializing the tests in this binary keeps the
//! comparison between batches meaningful.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use classveil_application::InputSourceKind;
use classveil_application::artifact::{
    ArtifactApplicationService, ArtifactLifecycleRepository, ArtifactPublicationRepository,
    ArtifactReferenceCheck, ArtifactStorage, DefaultArtifactApplicationService,
    MemoryArtifactLifecycleRepository, MemoryArtifactPublicationRepository,
    MemoryArtifactReferenceCheck, MemoryArtifactStorage,
};
use classveil_application::cancellation::CancellationRegistry;
use classveil_application::common::{IdGenerator, InputId, TaskId, TaskStatus, Timestamp};
use classveil_application::dto::{DecompileOptions, InputSource};
use classveil_application::error::ApplicationError;
use classveil_application::input::{
    ArchiveSecurityLimits, DetectionConfidence, InputContentProviderPort, InputDetectionResult,
    InputEntry, InputEntryId, InputEntryStatus, InputManifest, InputScanOptions, InputScannerPort,
    SourceLocator,
};
use classveil_application::pipeline_engine::{CancellationToken, EnginePipeline};
use classveil_application::ports::{ClockPort, FixedClock, PipelineExecutionPort, PipelineJob};

// --- resident-size probe ----------------------------------------------------

/// Resident set of the current process in bytes, or `None` where no dependency
/// free probe exists. The workspace forbids `unsafe_code`, so a wrapping
/// global allocator (the usual exact live-byte probe) is not an option; asking
/// the OS for the same fact is, and it is the quantity §18.3 actually names.
/// Linux reads `statm`, macOS reads `ps`; anything else reports no sample.
fn resident_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
        let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
        Some(pages * 4096)
    }
    #[cfg(target_os = "macos")]
    {
        let pid = std::process::id().to_string();
        let output = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        text.trim().parse::<u64>().ok().map(|kib| kib * 1024)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// Serializes the tests in this binary so the resident-size probe is stable.
static EXCLUSIVE: Mutex<()> = Mutex::new(());

fn exclusive() -> MutexGuard<'static, ()> {
    EXCLUSIVE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

// --- in-memory input ports --------------------------------------------------

/// A deterministic multi-entry input adapter: entries are named, so a batch of
/// any size can be assembled without touching a real archive.
struct MemoryInput {
    entries: BTreeMap<String, Vec<u8>>,
    /// When set, `read_entry` fails for every entry after the first `n` reads,
    /// modelling a source that degrades mid-run.
    read_fail_after: Option<usize>,
    /// When set, `scan` itself fails, modelling an unreadable source.
    scan_fails: bool,
    /// Reads served so far, shared across clones of the adapter.
    reads: Arc<Mutex<usize>>,
}

impl MemoryInput {
    fn new(entries: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            entries,
            read_fail_after: None,
            scan_fails: false,
            reads: Arc::new(Mutex::new(0)),
        }
    }

    fn failing_after(mut self, reads: usize) -> Self {
        self.read_fail_after = Some(reads);
        self
    }

    fn with_failing_scan(mut self) -> Self {
        self.scan_fails = true;
        self
    }
}

impl InputScannerPort for MemoryInput {
    fn detect(&self, _source: &InputSource) -> Result<InputDetectionResult, ApplicationError> {
        Ok(InputDetectionResult {
            detected_kind: InputSourceKind::Directory,
            confidence: DetectionConfidence::High,
            warnings: Vec::new(),
        })
    }

    fn scan(
        &self,
        input_id: &InputId,
        _source: &InputSource,
        _options: &InputScanOptions,
    ) -> Result<InputManifest, ApplicationError> {
        if self.scan_fails {
            return Err(ApplicationError::PortFailed {
                operation: "input.scan".into(),
                source: Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "source is unreadable",
                )),
            });
        }
        let entries = self
            .entries
            .iter()
            .enumerate()
            .map(|(index, (name, bytes))| InputEntry {
                entry_id: InputEntryId(format!("{input_id}#{index}")),
                input_id: input_id.clone(),
                source_locator: SourceLocator::DirectoryFile {
                    root: PathBuf::from("/memory"),
                    relative_path: PathBuf::from(format!("{name}.class")),
                },
                binary_name: Some(name.clone()),
                content_size: bytes.len() as u64,
                content_hash: None,
                status: InputEntryStatus::Accepted,
            })
            .collect();
        let count = self.entries.len() as u64;
        Ok(InputManifest {
            input_id: input_id.clone(),
            source_hash: None,
            entries,
            archive_entries: Vec::new(),
            total_entries: count,
            class_entry_count: count,
            rejected_entries: 0,
            warnings: Vec::new(),
        })
    }
}

impl InputContentProviderPort for MemoryInput {
    fn read_entry(
        &self,
        locator: &SourceLocator,
        limits: &ArchiveSecurityLimits,
    ) -> Result<Vec<u8>, ApplicationError> {
        // Honour the size ceiling the way the real adapter does, so a tightened
        // limit really does degrade the run (ST-010).
        let served = {
            let mut reads = self.reads.lock().unwrap_or_else(|p| p.into_inner());
            *reads += 1;
            self.read_fail_after.is_none_or(|after| *reads <= after)
        };
        if !served {
            return Err(ApplicationError::PortFailed {
                operation: "input.read_entry".into(),
                source: Box::new(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "source stopped serving entries",
                )),
            });
        }
        let relative = match locator {
            SourceLocator::DirectoryFile { relative_path, .. } => relative_path.clone(),
            SourceLocator::StandaloneFile { path } => path.clone(),
            SourceLocator::ArchiveEntry { entry_name, .. } => PathBuf::from(entry_name),
        };
        let name = relative
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let bytes =
            self.entries
                .get(&name)
                .cloned()
                .ok_or_else(|| ApplicationError::PortFailed {
                    operation: "input.read_entry".into(),
                    source: Box::new(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("missing entry {name}"),
                    )),
                })?;
        if bytes.len() as u64 > limits.maximum_entry_uncompressed_size {
            return Err(ApplicationError::PortFailed {
                operation: "input.read_entry".into(),
                source: Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("{name} exceeds the entry size limit"),
                )),
            });
        }
        Ok(bytes)
    }
}

fn corpus_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus")
}

fn read_class(relative: &str) -> Vec<u8> {
    let path = corpus_root().join(relative);
    std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// Assembles a pipeline over the given in-memory entries.
fn pipeline(
    input: Arc<MemoryInput>,
    limits: ArchiveSecurityLimits,
) -> (EnginePipeline, CancellationRegistry) {
    let scanner: Arc<dyn InputScannerPort> = Arc::clone(&input) as Arc<dyn InputScannerPort>;
    let content: Arc<dyn InputContentProviderPort> = input as Arc<dyn InputContentProviderPort>;
    let storage: Arc<dyn ArtifactStorage> = Arc::new(MemoryArtifactStorage::default());
    let service: Arc<dyn ArtifactApplicationService> =
        Arc::new(DefaultArtifactApplicationService::new(
            Arc::new(MemoryArtifactLifecycleRepository::default())
                as Arc<dyn ArtifactLifecycleRepository>,
            Arc::new(MemoryArtifactPublicationRepository::default())
                as Arc<dyn ArtifactPublicationRepository>,
            storage,
            Arc::new(MemoryArtifactReferenceCheck::default()) as Arc<dyn ArtifactReferenceCheck>,
            Arc::new(IdGenerator::new()),
            Arc::new(FixedClock::new(Timestamp::from_unix_millis(0))) as Arc<dyn ClockPort>,
        ));
    let registry = CancellationRegistry::new();
    let pipeline =
        EnginePipeline::new(scanner, content, service, registry.clone()).with_limits(limits);
    (pipeline, registry)
}

fn job(task: &str) -> PipelineJob {
    PipelineJob {
        task_id: TaskId::from(task),
        input_path: PathBuf::from("/memory"),
        options: DecompileOptions::default(),
    }
}

/// `count` entries built from the real corpus classes, cycled so every entry is
/// genuine bytecode while names stay unique (the scanner keys by name).
fn batch(count: usize) -> BTreeMap<String, Vec<u8>> {
    const SEEDS: [&str; 8] = [
        "m3/java8/TryCatchBasic.class",
        "m3/java8/LoopFor.class",
        "m3/java8/LoopWhile.class",
        "m3/java8/LoopNested.class",
        "m3/java8/RecursiveFib.class",
        "m3/java8/SwitchForms.class",
        "java8/Arrays.class",
        "synthetic/wide_insns.class",
    ];
    let mut entries = BTreeMap::new();
    for index in 0..count {
        let bytes = read_class(SEEDS[index % SEEDS.len()]);
        entries.insert(format!("Cls{index:04}"), bytes);
    }
    entries
}

// ST-002: mass batch processing. 160 real class entries flow through M1–M4 in
// one task; every class must yield its own unit and the aggregate counters must
// agree with the per-class results (§18.3 batch throughput, §11.2 isolation).
#[test]
fn st_002_mass_class_batch_flows_through_the_pipeline() {
    let _guard = exclusive();
    let entries = batch(160);
    let (pipeline, _registry) = pipeline(Arc::new(MemoryInput::new(entries)), Default::default());

    let started = Instant::now();
    let outcome = pipeline
        .execute(job("st-002"))
        .expect("160-entry batch runs");
    let elapsed = started.elapsed();

    assert_eq!(outcome.class_count, 160, "every entry was processed");
    assert_eq!(
        outcome.compilation_units.len(),
        160,
        "one unit per class, none dropped"
    );
    assert_eq!(
        outcome.successful_class_count + outcome.partial_class_count + outcome.failed_class_count,
        outcome.class_count,
        "the class buckets are exhaustive"
    );
    assert_eq!(
        outcome.total_units,
        Some(outcome.class_count),
        "progress units track the class count"
    );
    // Latency must scale, not explode: >2 s/class means the batch path lost its
    // linearity, which is exactly what §18.3 wants a baseline for.
    assert!(
        elapsed < Duration::from_secs(320),
        "160 classes took {elapsed:?}, far beyond the linear envelope"
    );
    println!("ST-002 160 classes in {elapsed:?}");
}

// ST-003: oversized method (the JVMS 65 535-byte Code limit). The fixture holds
// four methods of ~48 000 instructions each. This is a stress case, so it lives
// behind `--ignored` and runs in the nightly `performance` job (M7-WF-02 CI); it
// asserts convergence and a retained result rather than a wall-clock target.
#[test]
#[ignore = "stress: multi-minute oversized-method run, driven by the nightly performance job"]
fn st_003_oversized_method_converges() {
    let _guard = exclusive();
    let mut entries = BTreeMap::new();
    entries.insert(
        "HugeMethod".to_string(),
        read_class("stability/HugeMethod.class"),
    );
    let (pipeline, _registry) = pipeline(Arc::new(MemoryInput::new(entries)), Default::default());

    let started = Instant::now();
    let outcome = pipeline
        .execute(job("st-003"))
        .expect("oversized method runs to completion");
    let elapsed = started.elapsed();

    assert_eq!(outcome.class_count, 1, "the class was processed");
    assert!(
        !outcome.compilation_units.is_empty(),
        "a 48 k-instruction method still yields source, it is not refused"
    );
    assert_ne!(
        outcome.status,
        TaskStatus::Failed,
        "the legal-but-extreme class must not hard-fail the task"
    );
    // Generous ceiling: this is a hang guard for the nightly job, not a latency
    // target (the observed run is minutes, and §18.5 forbids asserting absolute
    // numbers across machines).
    assert!(
        elapsed < Duration::from_secs(3_600),
        "oversized method took {elapsed:?}"
    );
    println!(
        "ST-003 HugeMethod in {elapsed:?}, status {:?}, {} bytes of source",
        outcome.status,
        outcome.compilation_units[0].source.len()
    );
}

// ST-004: deeply nested control flow. The fixture carries 24 nesting levels in
// 208 instructions; the stability requirement is that the recursors neither blow
// the stack nor hang. How much of that nesting actually reaches the source is an
// M4 fidelity question, measured here and registered as GAP-15.
#[test]
fn st_004_deep_nested_control_flow_recovers() {
    let _guard = exclusive();
    let mut entries = BTreeMap::new();
    entries.insert(
        "DeepNested".to_string(),
        read_class("stability/DeepNested.class"),
    );
    let (pipeline, _registry) = pipeline(Arc::new(MemoryInput::new(entries)), Default::default());

    let started = Instant::now();
    let outcome = pipeline.execute(job("st-004")).expect("deep nesting runs");
    let elapsed = started.elapsed();

    assert_eq!(outcome.class_count, 1);
    assert_eq!(
        outcome.failed_class_count, 0,
        "nesting depth is not a failure"
    );
    let unit = &outcome.compilation_units[0];
    assert!(
        unit.source.contains("if")
            && (unit.source.contains("for") || unit.source.contains("while")),
        "branches and loops are recovered"
    );
    assert!(
        elapsed < Duration::from_secs(30),
        "208 instructions with 24 nesting levels took {elapsed:?}"
    );
    // Nesting depth visible in the emitted indentation (4 spaces per level).
    let max_indent = unit
        .source
        .lines()
        .map(|line| line.chars().take_while(|c| *c == ' ').count())
        .max()
        .unwrap_or(0);
    assert!(
        max_indent >= 4,
        "at least one control region is materialized, widest line has {max_indent} spaces"
    );
    println!(
        "ST-004 DeepNested in {elapsed:?}: recovered indent {max_indent} spaces = {} levels of 24",
        max_indent / 4
    );
}

// ST-005: exception-bearing bytecode. Four real catch/finally shapes run as one
// batch. The stability contract here is that they neither hang nor panic, every
// class still yields source, and the degraded fidelity is *announced* (Partial +
// findings) instead of being reported as a clean run — JRX-M4-012 §3.7 No False
// Pass. Whether a `try` construct reaches the generated source is an M4 fidelity
// question, measured here and registered as `m7-test-inventory.md` GAP-15.
#[test]
fn st_005_exception_bytecode_recovers_per_class() {
    let _guard = exclusive();
    let mut entries = BTreeMap::new();
    for relative in [
        "m3/java8/TryCatchBasic.class",
        "m3/java8/TryCatchMulti.class",
        "m3/java8/TryFinallyNested.class",
        "synthetic/exception_table.class",
    ] {
        let name = Path::new(relative)
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        entries.insert(name, read_class(relative));
    }
    let (pipeline, _registry) = pipeline(Arc::new(MemoryInput::new(entries)), Default::default());

    let started = Instant::now();
    let outcome = pipeline
        .execute(job("st-005"))
        .expect("exception batch runs");
    let elapsed = started.elapsed();

    assert_eq!(outcome.class_count, 4, "all four shapes were processed");
    assert_eq!(
        outcome.failed_class_count, 0,
        "an exception table is not a failure"
    );
    assert_eq!(
        outcome.compilation_units.len(),
        4,
        "every exception-bearing class still yields source"
    );
    assert!(
        elapsed < Duration::from_secs(30),
        "exception handling converged in {elapsed:?}"
    );
    // The degradation must be visible, not silent: these fixtures recover their
    // statements but not a structured `try`, so they are Partial and carry the
    // findings that say so (§18.3 stability with honest quality signalling).
    assert_ne!(
        outcome.status,
        TaskStatus::Completed,
        "a run whose exception structure was not recovered must not claim Complete"
    );
    assert!(
        !outcome.diagnostics.is_empty(),
        "the degraded methods are reported, not dropped"
    );
    let with_try = outcome
        .compilation_units
        .iter()
        .filter(|unit| unit.source.contains("try"))
        .count();
    let placeholders = outcome
        .compilation_units
        .iter()
        .filter(|unit| unit.source.contains("classveil: unknown"))
        .count();
    println!(
        "ST-005 {elapsed:?}: {with_try}/4 units contain a try construct, {placeholders}/4 carry placeholders"
    );
}

// ST-006: cancellation mid-run converges inside the budget. A long batch is
// cancelled while it is in flight; the run must stop cooperatively (§12.2),
// report Cancelled rather than Failed, publish nothing further and converge well
// before any plausible outer timeout.
#[test]
fn st_006_cancellation_mid_run_converges_in_budget() {
    let _guard = exclusive();
    let entries = batch(2000);
    let (pipeline, _registry) = pipeline(Arc::new(MemoryInput::new(entries)), Default::default());

    // A token the caller owns, so the signal is deterministic rather than racing
    // the run's own registration (§12.2 cooperative cancellation).
    let token = CancellationToken::new();
    let signalled = token.clone();
    let at = Arc::new(Mutex::new(None::<Instant>));
    let at_writer = Arc::clone(&at);
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        signalled.cancel();
        *at_writer.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now());
    });

    let worker = std::thread::spawn(move || pipeline.execute_with_token(job("st-006"), token));
    let outcome = worker
        .join()
        .expect("run converges")
        .expect("no error on cancel");
    canceller.join().expect("canceller returns");

    let signalled_at = at
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .expect("the signal was sent");
    let convergence = signalled_at.elapsed();

    assert_eq!(
        outcome.status,
        TaskStatus::Cancelled,
        "cancellation is never reported as a failure (§12.2)"
    );
    assert_eq!(
        outcome.metrics.cancellation_count, 1,
        "the cancellation was observed by the pipeline"
    );
    assert!(
        convergence < Duration::from_secs(5),
        "the run stopped {convergence:?} after the signal, outside the budget"
    );
    assert!(
        (outcome.class_count as usize) < 2000,
        "the batch stopped early, it did not run to the end ({} classes)",
        outcome.class_count
    );
    assert!(
        outcome.compilation_units.len() < 2000,
        "nothing was published after the signal"
    );
    println!(
        "ST-006 converged {convergence:?} after cancelling on {} classes",
        outcome.class_count
    );
}

// ST-009: long-run stability. Eight sequential batches must not accumulate
// resident memory: after each batch the outcome is dropped, so a leak shows up as
// a monotonic climb between the early and the late steady state (§18.3 long run).
#[test]
fn st_009_long_run_does_not_accumulate_memory() {
    let _guard = exclusive();
    let entries = batch(24);
    let mut samples = Vec::new();
    let mut per_batch = Vec::new();

    for round in 0..8 {
        let (pipeline, _registry) = pipeline(
            Arc::new(MemoryInput::new(entries.clone())),
            Default::default(),
        );
        let started = Instant::now();
        let outcome = pipeline
            .execute(job(&format!("st-009-{round}")))
            .expect("batch runs");
        per_batch.push(started.elapsed());
        assert_eq!(
            outcome.class_count, 24,
            "round {round} processed every entry"
        );
        drop(outcome);
        // Sampled after the drop so only genuine residue remains; the process's
        // own baseline is cancelled out by comparing rounds with each other.
        samples.push(resident_bytes());
    }

    // Steady-state window: rounds 6..8 against rounds 1..3. A real leak grows the
    // later window by roughly one retained batch of results.
    let mean = |window: &[Option<u64>]| -> Option<u64> {
        let values: Vec<u64> = window.iter().copied().flatten().collect();
        (!values.is_empty()).then(|| values.iter().sum::<u64>() / values.len() as u64)
    };
    let (Some(early), Some(late)) = (mean(&samples[..3]), mean(&samples[5..])) else {
        eprintln!("ST-009 no resident-size probe on this platform, latency check only");
        let (first, last) = (per_batch[0], per_batch[7]);
        assert!(
            last < first.mul_f32(4.0) + Duration::from_millis(500),
            "batch latency drifted from {first:?} to {last:?}"
        );
        return;
    };
    let growth = late.saturating_sub(early);
    assert!(
        growth < 16 * 1024 * 1024,
        "resident size grew {growth} B across 8 identical batches: results are retained"
    );
    // Per-batch latency must not drift upward either (quadratic state growth).
    let (first, last) = (per_batch[0], per_batch[7]);
    assert!(
        last < first.mul_f32(4.0) + Duration::from_millis(500),
        "batch latency drifted from {first:?} to {last:?}"
    );
    println!("ST-009 8 batches, resident drift {growth} B, first {first:?} last {last:?}");
}

// ST-010: resource limits degrade instead of crashing. With an entry size limit
// no class can satisfy, every read fails; the run must isolate the failures and
// never panic (§18.3 resource exhaustion, JRX-M1-008 §13).
#[test]
fn st_010_tight_limits_degrade_without_panic() {
    let _guard = exclusive();
    let entries = batch(12);
    let limits = ArchiveSecurityLimits {
        maximum_entry_uncompressed_size: 16,
        ..Default::default()
    };
    let (pipeline, _registry) = pipeline(Arc::new(MemoryInput::new(entries)), limits);

    let outcome = pipeline
        .execute(job("st-010"))
        .expect("limited run returns");

    assert_eq!(outcome.class_count, 0, "no class could be read");
    assert_eq!(
        outcome.failed_class_count, 12,
        "every entry is recorded as a failure rather than vanishing"
    );
    assert_eq!(outcome.metrics.stage_failure_count, 12);
    // Each failed entry is carried as its own class result, so the batch reports
    // twelve isolated failures instead of one opaque error (§11.2).
    assert_eq!(outcome.pipeline_result.class_results.len(), 12);
    assert!(
        outcome
            .pipeline_result
            .class_results
            .iter()
            .all(|class| class.diagnostic_count == 1),
        "every isolated failure accounts for exactly one finding"
    );
    // Note: those per-entry findings are counted on the class result but never
    // translated into `outcome.diagnostics` — recorded as GAP-16.
    println!(
        "ST-010 12 entries rejected, {} findings surfaced at task level",
        outcome.diagnostics.len()
    );
}

// ST-011: the cancellation registry must not grow. `execute` registers a token
// per task and unregisters it; 60 sequential tasks must leave it empty,
// otherwise a long-lived daemon leaks one entry per task (§14.2).
#[test]
fn st_011_cancellation_registry_does_not_grow() {
    let _guard = exclusive();
    let entries = batch(2);
    let (pipeline, registry) = pipeline(Arc::new(MemoryInput::new(entries)), Default::default());

    assert_eq!(registry.len(), 0, "an idle registry is empty");
    for round in 0..60 {
        let outcome = pipeline
            .execute(job(&format!("st-011-{round}")))
            .expect("tiny batch runs");
        assert_eq!(outcome.class_count, 2);
        assert_eq!(registry.len(), 0, "task {round} left its token registered");
    }
}

// ST-011b: the same hygiene property on the error path, which is where a leak is
// usually introduced — `execute` unregisters after `execute_with_token` whether
// it returned Ok or Err.
#[test]
fn st_011b_registry_is_clean_after_a_failing_run() {
    let _guard = exclusive();
    let mut entries = BTreeMap::new();
    entries.insert("LoopFor".to_string(), read_class("m3/java8/LoopFor.class"));
    let input = Arc::new(MemoryInput::new(entries).with_failing_scan());
    let (pipeline, registry) = pipeline(input, Default::default());

    let result = pipeline.execute(job("st-011b"));
    assert!(
        result.is_err(),
        "an unreadable source must surface as an error, not a false success"
    );
    assert_eq!(
        registry.len(),
        0,
        "the failed run still released its cancellation token"
    );
}

// ST-012a: per-class isolation under a degrading source. The manifest advertises
// eight entries but the provider only serves the first four, so the remaining
// classes fail individually while the earlier ones still produce source
// (§11.2 failure isolation).
#[test]
fn st_012a_partial_source_isolates_failures() {
    let _guard = exclusive();
    let input = Arc::new(MemoryInput::new(batch(8)).failing_after(4));
    let (pipeline, _registry) = pipeline(input, Default::default());

    let outcome = pipeline
        .execute(job("st-012a"))
        .expect("run with a missing tail returns");

    assert_eq!(
        outcome.class_count, 4,
        "class_count only counts classes that reached a result"
    );
    assert_eq!(
        outcome.compilation_units.len(),
        4,
        "one unit per readable class"
    );
    assert_eq!(
        outcome.failed_class_count, 4,
        "the unreadable half failed alone"
    );
    assert_ne!(
        outcome.status,
        TaskStatus::Failed,
        "a partial batch is not reported as a total failure"
    );
}
