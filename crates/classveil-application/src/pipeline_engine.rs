//! Engine-backed pipeline adapter (JRX-M5-WF-104 §7, §8, §12, §15, §16).
//!
//! [`EnginePipeline`] is the concrete [`PipelineExecutionPort`] that drives the
//! frozen M1–M4 engine end to end: it resolves the input into class entries
//! (via the WF-103 scanner/content ports), runs the engine's synchronous
//! recovery orchestrator per class, publishes each generated compilation unit
//! as an artifact, and aggregates the per-class results into a
//! [`PipelineOutcome`].
//!
//! Placement: only `classveil-application` may depend on `classveil-engine`
//! (`scripts/architecture-check.py`), so this adapter lives here at the
//! Application/Infrastructure boundary (§2.1) — never in Infrastructure, which
//! cannot see the engine. It performs no analysis itself (§1.1): every compute
//! step is delegated to the engine, and this file only adapts parameters, maps
//! results and isolates failures (§7.7).
//!
//! Honesty invariants (JRX-M4-012 §3.7 No False Pass):
//! - an artifact write failure surfaces as an error, never a silent success;
//! - `Cancelled` is preserved and never reported as `Failed` (§10.4);
//! - `Partial`/`Unsupported` are never promoted to `Completed` (§10.4);
//! - a per-class failure is isolated and other classes still run (§11.2).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use classveil_engine::recovery::RecoveryStatus;
use classveil_engine::recovery::exception::JavaLanguageVersion;
// The engine owns the binary-name grammar; the pipeline reports a class's package
// through that same rule rather than re-deriving it and risking a second, divergent
// answer for the same name (§15.3).
use classveil_engine::recovery::model::declarations::split_binary_name;
// Re-exported so callers that may not depend on the engine directly
// (Infrastructure, CLI, Desktop — see scripts/architecture-check.py) can still
// name the token type required by `execute_with_token`.
pub use classveil_engine::recovery::limits::CancellationToken;
use classveil_engine::recovery::orchestration::{
    RecoveryInput, RecoveryOptions, RecoveryRequest, RecoveryRequestId, RecoveryScopeDescriptor,
    recover_with_cancellation,
};

use crate::artifact::{
    ArtifactApplicationService, ArtifactFormat, ArtifactRole, ArtifactType, CreateArtifactRequest,
    DisplayName,
};
use crate::cancellation::CancellationRegistry;
use crate::common::{InputId, TaskStatus};
use crate::diagnostics::DiagnosticSeverity;
use crate::dto::{DecompileOptions, InputSource};
use crate::error::ApplicationError;
use crate::input::{
    ArchiveSecurityLimits, InputContentProviderPort, InputScanOptions, InputScannerPort,
};
use crate::pipeline::{
    ClassPipelineResult, ClassPipelineStatus, MethodPipelineResult, PipelineExecutionMetrics,
    PipelineStatus, StageStatus, roll_up_pipeline_status,
};
use crate::ports::{
    PipelineCompilationUnit, PipelineDiagnostic, PipelineExecutionPort, PipelineJob,
    PipelineOutcome,
};

/// The engine-backed M1–M4 pipeline adapter.
pub struct EnginePipeline {
    scanner: Arc<dyn InputScannerPort>,
    content: Arc<dyn InputContentProviderPort>,
    artifacts: Arc<dyn ArtifactApplicationService>,
    cancellation: CancellationRegistry,
    limits: ArchiveSecurityLimits,
}

impl EnginePipeline {
    /// Assembles the adapter from its ports.
    pub fn new(
        scanner: Arc<dyn InputScannerPort>,
        content: Arc<dyn InputContentProviderPort>,
        artifacts: Arc<dyn ArtifactApplicationService>,
        cancellation: CancellationRegistry,
    ) -> Self {
        Self {
            scanner,
            content,
            artifacts,
            cancellation,
            limits: ArchiveSecurityLimits::default(),
        }
    }

    /// Overrides the archive security limits (tests, resource policy §13).
    pub fn with_limits(mut self, limits: ArchiveSecurityLimits) -> Self {
        self.limits = limits;
        self
    }
}

impl PipelineExecutionPort for EnginePipeline {
    fn execute(&self, job: PipelineJob) -> Result<PipelineOutcome, ApplicationError> {
        // Register a token so `TaskService::cancel_task` can reach this run
        // cooperatively (§14.2); always unregister so a finished task is not
        // left cancellable and the registry does not grow.
        let task_id = job.task_id.clone();
        let token = self.cancellation.register(&task_id);
        let result = self.execute_with_token(job, token);
        self.cancellation.unregister(&task_id);
        result
    }
}

impl EnginePipeline {
    /// Runs the pipeline under an explicit engine cancellation token so a
    /// pre-cancelled or externally cancelled run propagates `Cancelled`
    /// (§12.2). WF-105 stores these tokens in the task cancellation registry.
    pub fn execute_with_token(
        &self,
        job: PipelineJob,
        token: CancellationToken,
    ) -> Result<PipelineOutcome, ApplicationError> {
        let source = classify_source(&job.input_path);
        let input_id = InputId::from(job.task_id.as_str());
        let manifest = self
            .scanner
            .scan(&input_id, &source, &InputScanOptions::default())?;

        let options = recovery_options(&job.options);
        let mut class_results: Vec<ClassPipelineResult> = Vec::new();
        let mut units: Vec<PipelineCompilationUnit> = Vec::new();
        let mut metrics = PipelineExecutionMetrics::default();
        let mut cancelled = false;
        let mut diagnostics: Vec<PipelineDiagnostic> = Vec::new();
        let mut totals = (0u64, 0u64, 0u64, 0u64); // total, completed, partial, failed

        // Group member classes with their outer class so one
        // `RecoveryRequest` carries `Outer.class` alongside every
        // `Outer$Inner.class` the manifest can see (JVMS 4.7.3: an
        // InnerClasses entry is the only evidence that the two files
        // spell one Java declaration). Without the grouping the engine
        // sees a lone member class file and, correctly, publishes it
        // as a top-level unit - which then breaks the outer body's
        // `State`/`Snapshot` references (JLS 8.5). A member whose
        // outer is not in this manifest (split inputs, module-info
        // filtering) is left alone so the entry is never silently
        // dropped.
        let mut binary_names: BTreeSet<&str> = BTreeSet::new();
        for entry in &manifest.entries {
            if let Some(name) = entry.binary_name.as_deref() {
                binary_names.insert(name);
            }
        }
        let mut members_of: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        let mut claimed: BTreeSet<usize> = BTreeSet::new();
        for (index, entry) in manifest.entries.iter().enumerate() {
            let Some(name) = entry.binary_name.as_deref() else {
                continue;
            };
            let Some(at) = name.find('$') else { continue };
            let outer = &name[..at];
            if binary_names.contains(outer) {
                members_of.entry(outer).or_default().push(index);
                claimed.insert(index);
            }
        }

        for (index, entry) in manifest.entries.iter().enumerate() {
            if claimed.contains(&index) {
                continue;
            }
            if token.is_cancelled() {
                cancelled = true;
                break;
            }
            // Read the class bytes; a read failure isolates this class (§11.2).
            let bytes = match self.content.read_entry(&entry.source_locator, &self.limits) {
                Ok(bytes) => bytes,
                Err(_) => {
                    metrics.stage_failure_count += 1;
                    totals.3 += 1;
                    let class_id = entry
                        .binary_name
                        .clone()
                        .unwrap_or_else(|| format!("entry-{index}"));
                    let package_name = split_binary_name(&class_id).0;
                    class_results.push(ClassPipelineResult {
                        class_id,
                        package_name,
                        status: ClassPipelineStatus::Failed,
                        method_results: Vec::new(),
                        artifacts: Vec::new(),
                        diagnostic_count: 1,
                    });
                    continue;
                }
            };

            let mut inputs = vec![RecoveryInput::ClassBytes(bytes)];
            // Feed every claimed member class alongside the outer one. A
            // read failure drops just that member; the outer class then
            // publishes it as a companion unit (the engine's default).
            if let Some(name) = entry.binary_name.as_deref()
                && let Some(members) = members_of.get(name)
            {
                for &member_index in members {
                    let member = &manifest.entries[member_index];
                    if let Ok(member_bytes) = self
                        .content
                        .read_entry(&member.source_locator, &self.limits)
                    {
                        inputs.push(RecoveryInput::ClassBytes(member_bytes));
                    }
                }
            }

            let request = RecoveryRequest {
                request_id: RecoveryRequestId(format!("{}#{index}", job.task_id.as_str())),
                inputs,
                scope: RecoveryScopeDescriptor::Class,
                options: options.clone(),
            };
            let outcome = recover_with_cancellation(&request, token.clone());

            if outcome.status == RecoveryStatus::Cancelled {
                cancelled = true;
                metrics.cancellation_count += 1;
                break;
            }

            let Some(result) = outcome.result else {
                // No consistent result and not cancelled: a failed class.
                metrics.stage_failure_count += 1;
                totals.3 += 1;
                let class_id = entry
                    .binary_name
                    .clone()
                    .unwrap_or_else(|| format!("entry-{index}"));
                // The findings that made this class fail are carried out too —
                // a failed run is exactly when a user needs them (WF-108 §15.2).
                for finding in &outcome.diagnostics {
                    diagnostics.push(recovery_diagnostic(finding, &class_id, None));
                }
                class_results.push(ClassPipelineResult {
                    package_name: split_binary_name(&class_id).0,
                    class_id,
                    status: class_status_from_recovery(outcome.status),
                    method_results: Vec::new(),
                    artifacts: Vec::new(),
                    diagnostic_count: outcome.diagnostics.len(),
                });
                continue;
            };

            // Accumulate summary counts across classes (§15.4 independent stats).
            totals.0 += result.summary.total_classes as u64;
            totals.1 += result.summary.completed_classes as u64;
            totals.2 +=
                (result.summary.partial_classes + result.summary.unsupported_classes) as u64;
            totals.3 += result.summary.failed_classes as u64;
            metrics.class_count += result.summary.total_classes as u64;
            metrics.method_count += result.summary.total_methods as u64;
            metrics.partial_recovery_count += result.summary.partial_methods as u64;
            metrics.unsupported_count += result.summary.unsupported_methods as u64;

            // Per-class results feed the tested roll-up (§15.4).
            for class in &result.classes {
                let mut method_results = Vec::with_capacity(class.methods.len());
                // Class-level findings first, then the method-level ones, so the
                // carried order matches the report order (§15.2).
                for finding in &class.diagnostics {
                    diagnostics.push(recovery_diagnostic(finding, &class.class_id, None));
                }
                for method in &class.methods {
                    let method_id = method.method_id.as_str().to_string();
                    for finding in &method.diagnostics {
                        diagnostics.push(recovery_diagnostic(
                            finding,
                            &class.class_id,
                            Some(method_id.clone()),
                        ));
                    }
                    method_results.push(MethodPipelineResult {
                        method_id,
                        status: stage_status_from_recovery(method.status),
                        has_body: method.has_body,
                    });
                }
                class_results.push(ClassPipelineResult {
                    // `ClassRecoveryResult` carries no package of its own, so the
                    // engine's split of the binary name it reported is the source
                    // here — a name like `io.github.x.Foo` states its own package.
                    package_name: split_binary_name(&class.class_id).0,
                    class_id: class.class_id.clone(),
                    status: class_status_from_recovery(class.status),
                    method_results,
                    artifacts: Vec::new(),
                    diagnostic_count: class.diagnostics.len(),
                });
            }

            // Publish each generated compilation unit as a first-class artifact
            // through the Artifact Application Service (§16.1, WF-107): the
            // lifecycle row carries the task association so export and verify
            // resolve the same id, and a publication failure surfaces as an error
            // rather than a false success (§3.7). A one-shot run wires an in-memory
            // artifact service, so this keeps the pipeline honest without keeping
            // any residue on disk — the report carries the sources themselves.
            //
            // `generate_source: false` (the `quick` analysis profile, TECH-014
            // §4.6) means the caller asked for analysis, not Java: no unit is
            // published and none is carried out of the report. Source generation
            // is an internal stage of recovery, so the recovery work still runs
            // and the class/method roll-up is unaffected.
            if !job.options.generate_source {
                continue;
            }
            for unit in &result.compilation_units {
                let display_name = DisplayName::new(unit.file_name.clone())?;
                let artifact_id = self.artifacts.create_publication(CreateArtifactRequest {
                    task_id: job.task_id.clone(),
                    artifact_type: ArtifactType::SourceCode,
                    role: ArtifactRole::PrimaryOutput,
                    format: ArtifactFormat::Java,
                    display_name,
                    expected_size: None,
                    expected_hash: None,
                })?;
                // The content write is atomic and content-addressed; failure
                // here fails the run, never faking a completed artifact (§3.7).
                self.artifacts
                    .publish_all(&artifact_id, unit.source.as_bytes())?;
                units.push(PipelineCompilationUnit {
                    file_name: unit.file_name.clone(),
                    status: task_status_from_recovery(unit.status),
                    source: unit.source.clone(),
                    artifact_id: Some(artifact_id),
                });
            }
        }

        let pipeline_status = if cancelled {
            PipelineStatus::Cancelled
        } else {
            roll_up_pipeline_status(&class_results)
        };

        // The structured result feeds the WF-106 Result subsystem; it reuses
        // the per-class/method roll-up already computed here so no engine
        // re-analysis happens downstream (§6.4).
        let pipeline_result = crate::pipeline::PipelineResult {
            task_id: job.task_id.clone(),
            input_id: input_id.clone(),
            status: pipeline_status,
            class_results,
            metrics,
        };

        Ok(PipelineOutcome {
            status: task_status_from_pipeline(pipeline_status),
            completed_units: Some(totals.1),
            total_units: Some(totals.0),
            class_count: totals.0,
            successful_class_count: totals.1,
            partial_class_count: totals.2,
            failed_class_count: totals.3,
            compilation_units: units,
            metrics: pipeline_result.metrics,
            diagnostics,
            pipeline_result,
        })
    }
}

/// Translates one engine recovery finding into the transport form the
/// decompile job ingests (JRX-M5-WF-108 §15.2, §19.3 "Pipeline Diagnostic
/// Ingestion"). The mapping is purely nominal: severity is lifted onto the
/// unified scale without ever being lowered, and the code, message, stage and
/// bytecode offset are copied verbatim so a stored finding still says exactly
/// what the engine said (§5.3, M4-012 No False Pass).
fn recovery_diagnostic(
    finding: &classveil_engine::recovery::RecoveryDiagnostic,
    class_id: &str,
    method_id: Option<String>,
) -> PipelineDiagnostic {
    use classveil_engine::classfile::DiagnosticSeverity as Engine;
    let severity = match finding.severity {
        Engine::Fatal => DiagnosticSeverity::Fatal,
        Engine::Error => DiagnosticSeverity::Error,
        Engine::Warning => DiagnosticSeverity::Warning,
        Engine::Info => DiagnosticSeverity::Info,
        // The unified scale's lowest bucket: a hint is below `Info` but above
        // nothing, so it lands on `Trace` rather than being dropped.
        Engine::Hint => DiagnosticSeverity::Trace,
    };
    PipelineDiagnostic {
        class_id: class_id.to_string(),
        method_id,
        stage: finding.stage.name().to_string(),
        code: finding.code.clone(),
        severity,
        message: finding.message.clone(),
        bytecode_offset: finding.bytecode_offset,
        source_code: finding.source_code.clone(),
    }
}

/// Classifies a filesystem path into an [`InputSource`] (§3.2).
///
/// Public because the one-shot runner reports the detected kind to the caller and
/// scans a path without building a job, so it needs the same rule the pipeline uses
/// rather than a second, possibly divergent one.
pub fn classify_source(path: &Path) -> InputSource {
    if path.is_dir() {
        return InputSource::Directory(path.to_path_buf());
    }
    let is_archive = path.extension().is_some_and(|ext| {
        let ext = ext.to_string_lossy().to_ascii_lowercase();
        ext == "jar" || ext == "zip"
    });
    if is_archive {
        InputSource::Archive(path.to_path_buf())
    } else {
        InputSource::ClassFile(path.to_path_buf())
    }
}

/// Maps application decompile options onto engine recovery options (§7.7).
fn recovery_options(options: &DecompileOptions) -> RecoveryOptions {
    RecoveryOptions {
        target_java_version: java_version(options.target_java_version),
        continue_on_method_failure: matches!(
            options.partial_generation_policy,
            crate::common::PartialGenerationPolicy::AllowPartial
        ),
        include_synthetic_methods: true,
        include_native_methods: true,
        enable_quality_assessment: options.generate_quality_report,
        enable_source_map: options.generate_source_map,
    }
}

/// Maps a class-file major version onto the engine's language level.
fn java_version(major: Option<u16>) -> JavaLanguageVersion {
    match major {
        None => JavaLanguageVersion::Java8,
        Some(v) if v <= 50 => JavaLanguageVersion::Java6,
        Some(51) => JavaLanguageVersion::Java7,
        Some(52) => JavaLanguageVersion::Java8,
        Some(_) => JavaLanguageVersion::Java9Plus,
    }
}

fn class_status_from_recovery(status: RecoveryStatus) -> ClassPipelineStatus {
    match status {
        RecoveryStatus::Complete => ClassPipelineStatus::Completed,
        RecoveryStatus::Partial | RecoveryStatus::Approximate => ClassPipelineStatus::Partial,
        RecoveryStatus::Unsupported => ClassPipelineStatus::Unsupported,
        RecoveryStatus::Failed => ClassPipelineStatus::Failed,
        RecoveryStatus::Cancelled => ClassPipelineStatus::Cancelled,
    }
}

fn stage_status_from_recovery(status: RecoveryStatus) -> StageStatus {
    match status {
        RecoveryStatus::Complete => StageStatus::Completed,
        RecoveryStatus::Partial | RecoveryStatus::Approximate => StageStatus::Partial,
        RecoveryStatus::Unsupported => StageStatus::Unsupported,
        RecoveryStatus::Failed => StageStatus::Failed,
        RecoveryStatus::Cancelled => StageStatus::Cancelled,
    }
}

fn task_status_from_recovery(status: RecoveryStatus) -> TaskStatus {
    match status {
        RecoveryStatus::Complete => TaskStatus::Completed,
        RecoveryStatus::Partial | RecoveryStatus::Approximate => TaskStatus::Partial,
        RecoveryStatus::Unsupported => TaskStatus::Partial,
        RecoveryStatus::Failed => TaskStatus::Failed,
        RecoveryStatus::Cancelled => TaskStatus::Cancelled,
    }
}

fn task_status_from_pipeline(status: PipelineStatus) -> TaskStatus {
    match status {
        PipelineStatus::Completed => TaskStatus::Completed,
        PipelineStatus::CompletedWithWarnings => TaskStatus::CompletedWithWarnings,
        PipelineStatus::Partial => TaskStatus::Partial,
        PipelineStatus::Failed => TaskStatus::Failed,
        PipelineStatus::Cancelled => TaskStatus::Cancelled,
        PipelineStatus::ResourceLimited => TaskStatus::ResourceLimited,
        PipelineStatus::Pending | PipelineStatus::Running => TaskStatus::Running,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_sources_by_shape() {
        assert!(matches!(
            classify_source(Path::new("/x/A.class")),
            InputSource::ClassFile(_)
        ));
        assert!(matches!(
            classify_source(Path::new("/x/app.jar")),
            InputSource::Archive(_)
        ));
        assert!(matches!(
            classify_source(Path::new("/x/app.ZIP")),
            InputSource::Archive(_)
        ));
    }

    #[test]
    fn java_version_maps_class_file_major() {
        assert_eq!(java_version(None), JavaLanguageVersion::Java8);
        assert_eq!(java_version(Some(50)), JavaLanguageVersion::Java6);
        assert_eq!(java_version(Some(51)), JavaLanguageVersion::Java7);
        assert_eq!(java_version(Some(52)), JavaLanguageVersion::Java8);
        assert_eq!(java_version(Some(61)), JavaLanguageVersion::Java9Plus);
    }

    #[test]
    fn cancelled_never_maps_to_failed() {
        assert_eq!(
            task_status_from_recovery(RecoveryStatus::Cancelled),
            TaskStatus::Cancelled
        );
        assert_eq!(
            task_status_from_pipeline(PipelineStatus::Cancelled),
            TaskStatus::Cancelled
        );
    }

    #[test]
    fn partial_and_unsupported_never_map_to_completed() {
        assert_eq!(
            task_status_from_recovery(RecoveryStatus::Partial),
            TaskStatus::Partial
        );
        assert_eq!(
            task_status_from_recovery(RecoveryStatus::Unsupported),
            TaskStatus::Partial
        );
        assert_eq!(
            class_status_from_recovery(RecoveryStatus::Unsupported),
            ClassPipelineStatus::Unsupported
        );
    }
}
