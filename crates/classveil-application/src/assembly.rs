//! Application service assembly (JRX-M5-WF-102 §16, SVC-T015).
//!
//! `ApplicationServices` bundles the eight services as trait objects so CLI and
//! Desktop share one instance built at bootstrap. All dependencies are passed
//! explicitly; there is no global service locator and no circular construction
//! (§16.2).

use std::sync::Arc;

use crate::artifact::{
    ArtifactApplicationService, ArtifactLifecycleRepository, ArtifactPublicationRepository,
    ArtifactReferenceCheck, ArtifactStorage, DefaultArtifactApplicationService,
};
use crate::cancellation::CancellationRegistry;
use crate::common::IdGenerator;
use crate::diagnostics::{
    DefaultDiagnosticApplicationService, DiagnosticCodeRegistry,
    DiagnosticRepository as UnifiedDiagnosticRepository, DiagnosticsApplicationService,
};
use crate::input::InputScannerPort;
use crate::ports::{ClockPort, IdGeneratorPort, PipelineExecutionPort, TaskQueuePort};
use crate::repo::{
    ArtifactRepository, ArtifactStorageReader, ConfigurationRepository, DiagnosticRepository,
    InputRepository, ProjectRepository, ResultRepository, TaskRepository,
};
use crate::result::{
    DefaultResultMapper, ResultApplicationService, ResultApplicationServiceImpl,
    ResultQueryRepository, ResultRepository as RichResultRepository,
};
use crate::services::{
    ArtifactService, ArtifactServiceImpl, ConfigurationService, ConfigurationServiceImpl,
    DecompileService, DecompileServiceImpl, DiagnosticsService, DiagnosticsServiceImpl,
    InputService, InputServiceImpl, ProjectService, ProjectServiceImpl, ResultService,
    ResultServiceImpl, TaskService, TaskServiceImpl,
};

/// The eight Application services (§8.3, §16.1).
pub struct ApplicationServices {
    /// Project lifecycle.
    pub project: Arc<dyn ProjectService>,
    /// Input registration/validation.
    pub input: Arc<dyn InputService>,
    /// Decompile submission.
    pub decompile: Arc<dyn DecompileService>,
    /// Task lifecycle.
    pub task: Arc<dyn TaskService>,
    /// Result queries.
    pub result: Arc<dyn ResultService>,
    /// Artifact queries/reads.
    pub artifact: Arc<dyn ArtifactService>,
    /// Diagnostic queries.
    pub diagnostics: Arc<dyn DiagnosticsService>,
    /// Configuration queries/updates.
    pub configuration: Arc<dyn ConfigurationService>,
    /// Structured Task/Class/Method result queries and publication
    /// (JRX-M5-WF-106 §15).
    pub result_rich: Arc<dyn ResultApplicationService>,
    /// Artifact lifecycle, integrity and publication
    /// (JRX-M5-WF-107 §12).
    pub artifact_application: Arc<dyn ArtifactApplicationService>,
    /// Unified diagnostic ingest/query/count/export
    /// (JRX-M5-WF-108 §15).
    pub diagnostics_application: Arc<dyn DiagnosticsApplicationService>,
}

/// Every port the services need, supplied by the composition root (§16.2).
pub struct ServiceDependencies {
    /// Project store (session).
    pub projects: Arc<dyn ProjectRepository>,
    /// Input store (session).
    pub inputs: Arc<dyn InputRepository>,
    /// Task store (session).
    pub tasks: Arc<dyn TaskRepository>,
    /// Result store (session).
    pub results: Arc<dyn ResultRepository>,
    /// Artifact store (session).
    pub artifacts: Arc<dyn ArtifactRepository>,
    /// Diagnostic store (session).
    pub diagnostics: Arc<dyn DiagnosticRepository>,
    /// Configuration store (session).
    pub configuration: Arc<dyn ConfigurationRepository>,
    /// Artifact content reader.
    pub artifact_storage: Arc<dyn ArtifactStorageReader>,
    /// Time source.
    pub clock: Arc<dyn ClockPort>,
    /// Identifier source.
    pub ids: Arc<dyn IdGeneratorPort>,
    /// Task queue submission.
    pub queue: Arc<dyn TaskQueuePort>,
    /// Pipeline execution.
    pub pipeline: Arc<dyn PipelineExecutionPort>,
    /// Input scanning (JRX-M5-WF-103).
    pub scanner: Arc<dyn InputScannerPort>,
    /// Structured result store (JRX-M5-WF-106 §8.1).
    pub rich_results: Arc<dyn RichResultRepository>,
    /// Structured result queries (JRX-M5-WF-106 §8.2).
    pub result_queries: Arc<dyn ResultQueryRepository>,
    /// In-flight cancellation registry shared with the pipeline adapter
    /// (JRX-M5-WF-105 §14).
    pub cancellation: CancellationRegistry,
    /// Artifact lifecycle store (JRX-M5-WF-107 §11.1).
    pub artifact_lifecycle: Arc<dyn ArtifactLifecycleRepository>,
    /// Artifact publication idempotency ledger (JRX-M5-WF-107 §11.3).
    pub artifact_publications: Arc<dyn ArtifactPublicationRepository>,
    /// Filesystem-backed artifact storage (JRX-M5-WF-107 §6.1).
    pub artifact_storage_adapter: Arc<dyn ArtifactStorage>,
    /// Reference check consulted before delete (JRX-M5-WF-107 §15.2).
    pub artifact_references: Arc<dyn ArtifactReferenceCheck>,
    /// Concrete id generator (not just the port trait) required by the
    /// artifact service to mint `PublicationId`s.
    pub ids_concrete: Arc<IdGenerator>,
    /// Unified diagnostic store (JRX-M5-WF-108 §12.1).
    pub diagnostics_rich: Arc<dyn UnifiedDiagnosticRepository>,
}

impl ApplicationServices {
    /// Assembles all eight services from explicit dependencies (§16.1).
    pub fn assemble(dependencies: ServiceDependencies) -> Self {
        let project: Arc<dyn ProjectService> = Arc::new(ProjectServiceImpl::new(
            Arc::clone(&dependencies.projects),
            Arc::clone(&dependencies.tasks),
            Arc::clone(&dependencies.clock),
            Arc::clone(&dependencies.ids),
        ));
        let input: Arc<dyn InputService> = Arc::new(InputServiceImpl::new(
            Arc::clone(&dependencies.inputs),
            Arc::clone(&dependencies.projects),
            Arc::clone(&dependencies.ids),
            Arc::clone(&dependencies.scanner),
        ));
        // The structured result service wires the mapper to the rich result
        // repositories; it is shared by the decompile job (publication) and
        // callers (query) so both views stay consistent (§15). Built first so
        // the decompile service can capture it.
        let rich_service: Arc<dyn ResultApplicationService> =
            Arc::new(ResultApplicationServiceImpl::new(
                Arc::new(DefaultResultMapper::new()),
                Arc::clone(&dependencies.rich_results),
                Arc::clone(&dependencies.result_queries),
                Arc::clone(&dependencies.clock),
            ));
        // The unified diagnostics service reuses the WF-107 artifact service so
        // a diagnostic report export lands as a first-class publication (§17);
        // the standard code registry backfills titles (§11). Built before the
        // decompile service, which ingests the engine findings a run produced
        // (JRX-M5-WF-108 §15.2), so both share one diagnostics store.
        let artifact_application: Arc<dyn ArtifactApplicationService> =
            Arc::new(DefaultArtifactApplicationService::new(
                Arc::clone(&dependencies.artifact_lifecycle),
                Arc::clone(&dependencies.artifact_publications),
                Arc::clone(&dependencies.artifact_storage_adapter),
                Arc::clone(&dependencies.artifact_references),
                Arc::clone(&dependencies.ids_concrete),
                Arc::clone(&dependencies.clock),
            ));
        let diagnostics_application: Arc<dyn DiagnosticsApplicationService> =
            Arc::new(DefaultDiagnosticApplicationService::new(
                Arc::clone(&dependencies.diagnostics_rich),
                DiagnosticCodeRegistry::standard(),
                Arc::clone(&artifact_application),
                Arc::clone(&dependencies.ids_concrete),
                Arc::clone(&dependencies.clock),
            ));
        let decompile: Arc<dyn DecompileService> = Arc::new(DecompileServiceImpl::new(
            Arc::clone(&dependencies.inputs),
            Arc::clone(&dependencies.tasks),
            Arc::clone(&dependencies.results),
            Arc::clone(&dependencies.queue),
            Arc::clone(&dependencies.pipeline),
            Arc::clone(&dependencies.clock),
            Arc::clone(&dependencies.ids),
            Arc::clone(&rich_service),
            Arc::clone(&diagnostics_application),
        ));
        let task: Arc<dyn TaskService> = Arc::new(TaskServiceImpl::new(
            Arc::clone(&dependencies.tasks),
            Arc::clone(&dependencies.queue),
            Arc::clone(&dependencies.clock),
            dependencies.cancellation.clone(),
        ));
        let result: Arc<dyn ResultService> =
            Arc::new(ResultServiceImpl::new(Arc::clone(&dependencies.results)));
        let artifact: Arc<dyn ArtifactService> = Arc::new(ArtifactServiceImpl::new(
            Arc::clone(&dependencies.artifacts),
            Arc::clone(&dependencies.artifact_storage),
        ));
        let diagnostics: Arc<dyn DiagnosticsService> = Arc::new(DiagnosticsServiceImpl::new(
            Arc::clone(&dependencies.diagnostics),
        ));
        let configuration: Arc<dyn ConfigurationService> = Arc::new(ConfigurationServiceImpl::new(
            Arc::clone(&dependencies.configuration),
        ));

        Self {
            project,
            input,
            decompile,
            task,
            result,
            artifact,
            diagnostics,
            configuration,
            result_rich: rich_service,
            artifact_application,
            diagnostics_application,
        }
    }
}
