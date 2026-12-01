//! One-shot decompilation: a path in, sources on disk, no store involved.
//!
//! The desktop and CLI normally drive the pipeline through the Task Runtime, which
//! needs an owning project, a registered input, a task row, a published structured
//! result and artifact lifecycle rows — five service-level concepts a user must
//! understand before seeing one decompiled file. For the ordinary "decompile this
//! jar into that directory" job none of them is the point, so this module runs the
//! *same* [`EnginePipeline`] against in-memory artifact ports and returns the
//! recovered sources directly.
//!
//! What this deliberately does not do:
//! - it does not weaken the service path. `DecompileService::submit_decompile` and
//!   every service behind it are untouched, so a run that must stay cancellable or
//!   queryable for the rest of the session still goes through them;
//! - it does not skip any engine work. The recovery orchestrator, member-class
//!   grouping, roll-up rules and honesty invariants (JRX-M4-012 §3.7) are the ones the
//!   pipeline adapter already enforces;
//! - it does not write anything anywhere except the export directory the caller names.
//!   The ephemeral artifact service is the in-memory one, so no content-addressed
//!   object and no metadata row is created.

use std::path::Path;
use std::sync::Arc;

use crate::artifact::{
    ArtifactApplicationService, DefaultArtifactApplicationService,
    MemoryArtifactLifecycleRepository, MemoryArtifactPublicationRepository,
    MemoryArtifactReferenceCheck, MemoryArtifactStorage,
};
use crate::cancellation::CancellationRegistry;
use crate::common::{IdGenerator, InputId, TaskId, TaskStatus, Timestamp};
use crate::dto::DecompileOptions;
use crate::error::ApplicationError;
use crate::input::{InputContentProviderPort, InputManifest, InputScanOptions, InputScannerPort};
use crate::pipeline::PipelineExecutionMetrics;
use crate::pipeline_engine::{CancellationToken, EnginePipeline, classify_source};
use crate::ports::{PipelineDiagnostic, PipelineJob, SystemClock};
use crate::source_export::{SourceExport, SourceItem, package_of_source, write_source_tree};

/// One recovered compilation unit, carried as text so no storage round-trip is
/// needed to read it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveredSource {
    /// The file name the engine proposed.
    pub file_name: String,
    /// The package the source declares for itself; empty for the default package.
    pub package: String,
    /// Per-unit outcome, on the same vocabulary as every other status here.
    pub status: TaskStatus,
    /// The generated Java text.
    pub source: String,
}

/// The outcome of a one-shot run.
#[derive(Debug, Clone, PartialEq)]
pub struct OneshotReport {
    /// The rolled-up run status, produced by the pipeline's own roll-up rules.
    pub status: TaskStatus,
    /// Total classes the engine reported.
    pub class_count: u64,
    /// Completely recovered classes.
    pub successful_class_count: u64,
    /// Partially recovered classes.
    pub partial_class_count: u64,
    /// Failed classes.
    pub failed_class_count: u64,
    /// Every generated unit, in the pipeline's deterministic order.
    pub units: Vec<RecoveredSource>,
    /// Engine findings observed during the run, in report order.
    pub diagnostics: Vec<PipelineDiagnostic>,
    /// Execution metrics (§17.2).
    pub metrics: PipelineExecutionMetrics,
}

impl OneshotReport {
    /// Total generated units, whatever their per-unit status.
    #[must_use]
    pub fn unit_count(&self) -> usize {
        self.units.len()
    }

    /// Writes every unit under `dir`, one folder per package segment.
    ///
    /// The sources are already in memory, so this needs no artifact service at all —
    /// which is exactly why the CLI export cannot be truncated by a page boundary or
    /// lose a file to an unreadable metadata row.
    pub fn export(&self, dir: &Path) -> SourceExport {
        write_source_tree(
            dir,
            self.units.iter().map(|unit| SourceItem {
                name: unit.file_name.as_str(),
                content: unit.source.as_bytes(),
            }),
        )
    }
}

/// A pipeline runner that resolves, decompiles and inspects a local path without a
/// database, a task runtime or an artifact store.
pub struct OneshotDecompiler {
    pipeline: EnginePipeline,
    scanner: Arc<dyn InputScannerPort>,
    content: Arc<dyn InputContentProviderPort>,
}

impl OneshotDecompiler {
    /// Assembles the runner from the two input ports Infrastructure supplies.
    ///
    /// The artifact service is the in-memory one purely so the pipeline adapter's
    /// publication step succeeds without touching disk; nothing reads those artifacts
    /// back, because the report carries the sources themselves.
    pub fn new(
        scanner: Arc<dyn InputScannerPort>,
        content: Arc<dyn InputContentProviderPort>,
    ) -> Self {
        let artifacts: Arc<dyn ArtifactApplicationService> =
            Arc::new(DefaultArtifactApplicationService::new(
                Arc::new(MemoryArtifactLifecycleRepository::default()),
                Arc::new(MemoryArtifactPublicationRepository::default()),
                Arc::new(MemoryArtifactStorage::default()),
                Arc::new(MemoryArtifactReferenceCheck::default()),
                Arc::new(IdGenerator::new()),
                Arc::new(SystemClock),
            ));
        Self {
            pipeline: EnginePipeline::new(
                Arc::clone(&scanner),
                Arc::clone(&content),
                artifacts,
                CancellationRegistry::new(),
            ),
            scanner,
            content,
        }
    }

    /// Runs the whole pipeline for `path` and returns the recovered sources.
    ///
    /// `task_id` only labels the engine's request ids; it is never persisted.
    ///
    /// # Errors
    ///
    /// Passes through any pipeline error. A hard input error (missing path,
    /// unreadable archive) surfaces here rather than as a partial report.
    pub fn decompile(
        &self,
        path: &Path,
        options: DecompileOptions,
        task_id: Option<&str>,
    ) -> Result<OneshotReport, ApplicationError> {
        self.decompile_with(path, options, task_id, CancellationToken::new())
    }

    /// Runs the pipeline under a caller-supplied token, so a bound on wall-clock
    /// time can stop the work cooperatively instead of abandoning a thread.
    ///
    /// The run then reports `Cancelled` with whatever units it finished before
    /// the token was set — never an empty success (§12.2).
    #[allow(clippy::missing_panics_doc)]
    pub fn decompile_with(
        &self,
        path: &Path,
        options: DecompileOptions,
        task_id: Option<&str>,
        token: CancellationToken,
    ) -> Result<OneshotReport, ApplicationError> {
        let task_id = TaskId::from(
            task_id
                .map(str::to_owned)
                .unwrap_or_else(|| format!("oneshot-{:x}", Timestamp::now().as_unix_millis()))
                .as_str(),
        );
        let job = PipelineJob {
            task_id: task_id.clone(),
            input_path: path.to_path_buf(),
            options,
        };
        // The token belongs to the caller: a fresh one means "run to completion",
        // and a cancelled one stops the run between classes. The registry is
        // skipped on purpose — there is no task row for anyone to signal against.
        let outcome = self.pipeline.execute_with_token(job, token)?;
        Ok(OneshotReport {
            status: outcome.status,
            class_count: outcome.class_count,
            successful_class_count: outcome.successful_class_count,
            partial_class_count: outcome.partial_class_count,
            failed_class_count: outcome.failed_class_count,
            units: outcome
                .compilation_units
                .iter()
                .map(|unit| RecoveredSource {
                    file_name: unit.file_name.clone(),
                    // The unit's own text is the authority, so the reported package
                    // and the export layout can never disagree.
                    package: package_of_source(&unit.source).unwrap_or_default(),
                    status: unit.status,
                    source: unit.source.clone(),
                })
                .collect(),
            diagnostics: outcome.diagnostics,
            metrics: outcome.metrics,
        })
    }

    /// Scans `path` into a manifest without registering an input or decompiling
    /// anything — the structure summary behind a one-shot `inspect`.
    pub fn scan(&self, path: &Path) -> Result<InputManifest, ApplicationError> {
        let source = classify_source(path);
        let input_id = InputId::from(format!("oneshot-{}", path.display()).as_str());
        self.scanner
            .scan(&input_id, &source, &InputScanOptions::default())
    }

    /// Reads one class entry's bytes, so a caller can parse or hash it without a
    /// registered input.
    pub fn read_entry(
        &self,
        manifest: &InputManifest,
        index: usize,
    ) -> Result<Vec<u8>, ApplicationError> {
        let entry = manifest
            .entries
            .get(index)
            .ok_or_else(|| ApplicationError::NotFound {
                entity: "input manifest entry",
                id: format!("#{index}"),
            })?;
        self.content.read_entry(
            &entry.source_locator,
            &crate::input::ArchiveSecurityLimits::default(),
        )
    }

    /// The path this runner would classify `path` as, exposed for reporting.
    #[must_use]
    pub fn kind_of(path: &Path) -> crate::dto::InputSource {
        classify_source(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::InputSource;

    #[test]
    fn exposes_the_same_source_classification_as_the_pipeline() {
        assert!(matches!(
            OneshotDecompiler::kind_of(Path::new("/x/A.class")),
            InputSource::ClassFile(_)
        ));
        assert!(matches!(
            OneshotDecompiler::kind_of(Path::new("/x/app.jar")),
            InputSource::Archive(_)
        ));
    }

    #[test]
    fn an_empty_report_exports_nothing_and_creates_no_file() {
        let root = std::env::temp_dir().join(format!("cv-oneshot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let report = OneshotReport {
            status: TaskStatus::Completed,
            class_count: 0,
            successful_class_count: 0,
            partial_class_count: 0,
            failed_class_count: 0,
            units: Vec::new(),
            diagnostics: Vec::new(),
            metrics: PipelineExecutionMetrics::default(),
        };
        let summary = report.export(&root);
        assert_eq!(summary.files, 0);
        assert!(summary.skipped.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
