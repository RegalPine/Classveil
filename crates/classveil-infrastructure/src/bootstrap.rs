//! Composition root (JRX-M5-WF-101 §7, §8, §9, §10; JRX-TECH-003 §4.3).
//!
//! CLI and Desktop call only [`ApplicationBootstrap::build`]; they never touch
//! Infrastructure internals or Platform directly. The builder assembles, in a
//! fixed order, configuration, console logging, the in-memory stores, the
//! application services and the task/pipeline runtimes, then produces an
//! [`ApplicationContext`]. Any step failure releases the resources already
//! created and returns a [`BootstrapError`] — the application never reaches
//! `Ready` on a partial initialization (§7.3).
//!
//! **Nothing here persists.** Every repository and the artifact store are the
//! in-memory adapters `classveil-application` ships, no directory is created, no
//! database is opened and no log file is written: a run's projects, tasks,
//! results, artifacts and diagnostics live and die with the process. The
//! configuration file is still *read* where a reader put it, because that is an
//! input rather than a residue (§4.3).

use std::sync::Arc;

use classveil_application::assembly::{ApplicationServices, ServiceDependencies};
use classveil_application::bootstrap::{
    ApplicationConfig, ApplicationLifecycle, ApplicationMode, ApplicationPaths, BootstrapOptions,
    ConfigError, PathError, PipelineRuntimePort, ShutdownPolicy, TaskRuntimePort,
};
use classveil_application::cancellation::CancellationRegistry;
use classveil_application::common::IdGenerator;
use classveil_application::error::ApplicationError;
use classveil_application::input::{InputContentProviderPort, InputScannerPort};
use classveil_application::memory::{
    MemoryArtifactRepository, MemoryConfigurationRepository, MemoryDiagnosticRepository,
    MemoryInputRepository, MemoryProjectRepository, MemoryResultRepository,
    MemoryRichResultRepository, MemoryTaskRepository,
};
use classveil_application::oneshot::OneshotDecompiler;
use classveil_application::pipeline_engine::EnginePipeline;
use classveil_application::ports::{PipelineExecutionPort, SystemClock, TaskQueuePort};
use classveil_application::repo::ArtifactStorageReader;
use classveil_application::{
    MemoryArtifactLifecycleRepository, MemoryArtifactPublicationRepository,
    MemoryArtifactReferenceCheck, MemoryArtifactStorage,
};
use classveil_platform::{
    ApplicationDirectories, PlatformError, PlatformInfo, SystemDirectories, current_platform,
};
use thiserror::Error;

use crate::input::LocalInputAdapter;
use crate::logging::{LoggingConfig, LoggingInitError, init_logging};
use crate::runtime::{PipelineRuntime, TaskRuntime};

/// Application startup failures at the composition boundary (§12.1).
#[derive(Debug, Error)]
pub enum BootstrapError {
    /// Configuration loading or validation failed.
    #[error("configuration error: {0}")]
    Configuration(#[from] ConfigError),
    /// Application path resolution failed.
    #[error("path resolution error: {0}")]
    PathResolution(#[from] PathError),
    /// Platform capability resolution failed.
    #[error("platform initialization failed: {0}")]
    Platform(#[from] PlatformError),
    /// Logging initialization failed.
    #[error("logging initialization failed: {0}")]
    Logging(#[from] LoggingInitError),
    /// Task/pipeline runtime initialization failed.
    #[error("runtime initialization failed: {0}")]
    Runtime(#[source] ApplicationError),
    /// Application service assembly failed (WF-102 owns the full wiring).
    #[error("service assembly failed: {0}")]
    ServiceAssembly(String),
}

impl BootstrapError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Configuration(source) => source.code(),
            Self::PathResolution(source) => source.code(),
            Self::Platform(source) => source.code(),
            Self::Logging(source) => source.code(),
            Self::Runtime(source) => source.code(),
            Self::ServiceAssembly(_) => "CV-INF-BOOT-001",
        }
    }
}

/// Assembled application dependencies owned by the entry point for the whole
/// process lifetime (§8.2).
///
/// There is no store handle here on purpose. A caller that could reach a
/// database or an artifact root would be able to persist through the back door,
/// which is exactly what this composition promises not to do.
pub struct ApplicationContext {
    /// Resolved and validated configuration.
    pub config: Arc<ApplicationConfig>,
    /// Derived directory layout, reported but never created.
    pub paths: Arc<ApplicationPaths>,
    /// Shared lifecycle state machine.
    pub lifecycle: Arc<ApplicationLifecycle>,
    /// Assembled application services.
    pub services: Arc<ApplicationServices>,
    /// Background task runtime.
    pub task_runtime: Arc<TaskRuntime>,
    /// Pipeline runtime.
    pub pipeline_runtime: Arc<PipelineRuntime>,
    platform: PlatformInfo,
}

impl ApplicationContext {
    /// Identified build platform.
    pub fn platform_info(&self) -> &PlatformInfo {
        &self.platform
    }

    /// Runs the shutdown sequence (§10.1) and moves the lifecycle to Stopped.
    ///
    /// Idempotent: a second call, or a call after a failed startup, is a
    /// no-op. Errors from the runtime shutdown are surfaced but never leave
    /// the lifecycle in `Ready`.
    pub fn shutdown(&self, policy: ShutdownPolicy) -> Result<(), BootstrapError> {
        if !self.lifecycle.begin_shutdown() {
            // Already shutting down / stopped / failed: nothing to do.
            return Ok(());
        }
        let result = self
            .task_runtime
            .shutdown(policy)
            .and_then(|()| self.pipeline_runtime.shutdown(policy))
            .map_err(BootstrapError::Runtime);
        // There is nothing to flush: no store is open and no log file is held, so
        // releasing the two runtimes is the whole of the shutdown sequence.
        self.lifecycle.mark_stopped();
        result
    }
}

impl Drop for ApplicationContext {
    fn drop(&mut self) {
        // Best-effort release if the owner forgot to shut down explicitly.
        if self.lifecycle.state().is_ready() {
            let _ = self.shutdown(ShutdownPolicy::Immediate);
        }
    }
}

impl std::fmt::Debug for ApplicationContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The adapters hold worker threads; the observable identity of a process
        // that stores nothing is its state and its store kind, so report those and
        // the derived layout they deliberately skip.
        f.debug_struct("ApplicationContext")
            .field("state", &self.lifecycle.state())
            .field("store", &"memory")
            .field("paths", &self.paths)
            .finish_non_exhaustive()
    }
}

/// The single application bootstrap entry (§7.1).
pub struct ApplicationBootstrap;

impl ApplicationBootstrap {
    /// Builds the [`ApplicationContext`] from external startup options.
    pub fn build(options: BootstrapOptions) -> Result<ApplicationContext, BootstrapError> {
        // 1. Load and validate configuration (§4.3 precedence).
        let root = match &options.data_path {
            Some(path) => path.clone(),
            None => {
                let directories = SystemDirectories::new()?;
                directories.data_dir()?
            }
        };
        let config_path = options
            .config_path
            .clone()
            .unwrap_or_else(|| root.join("config").join("application.toml"));
        let mut config = ApplicationConfig::load_optional(&config_path)?;
        config.apply_env(&|key| std::env::var(key).ok());
        config.apply_options(&options);
        config.validate()?;

        // 2. Resolve application paths (§6). Test mode guards against
        //    overrides escaping the temporary root.
        let guarded = matches!(options.mode, ApplicationMode::Test);
        let paths = ApplicationPaths::resolve(&root, &config, guarded)?;

        // 3. Initialize logging. Tests stay silent and never install a global
        //    subscriber twice; an already-initialized subscriber is benign.
        let quiet = matches!(options.mode, ApplicationMode::Test);
        let logging_config = LoggingConfig {
            level: config.logging.level.clone(),
            console_enabled: config.logging.console_enabled && !quiet,
        };
        if let Err(error) = init_logging(&logging_config)
            && !matches!(error, LoggingInitError::AlreadyInitialized)
        {
            return Err(BootstrapError::Logging(error));
        }

        // 4. Initialize the task and pipeline runtimes. There is deliberately no
        //    recovery step before them (§15.2): with nothing persisted, an earlier
        //    process cannot have left a task Running, Dispatching or Cancelling, so
        //    there is no stale state to reconcile.
        let task_runtime = Arc::new(TaskRuntime::new(config.runtime.max_concurrent_tasks));
        task_runtime.start().map_err(BootstrapError::Runtime)?;
        let pipeline_runtime = Arc::new(PipelineRuntime::new(options.enable_recovery));

        // 5. Assemble services and reach Ready (§8.3, §9.3, WF-102 §16). Every store
        //    is one of the in-memory adapters `classveil-application` ships, so the
        //    wiring needs no directory, no database handle and no artifact root. Where
        //    one component writes what another reads they are handed the *same* adapter
        //    instance — the artifact store and the structured result store below are
        //    each built once and coerced to several ports for exactly that reason.
        //    WF-104 keeps the engine-backed M1–M4 pipeline: the local input adapter is
        //    both the scanner and the content provider, and the artifact store
        //    publishes generated source into process memory.
        let artifact_store = Arc::new(MemoryArtifactStorage::default());
        let artifact_lifecycle: Arc<dyn classveil_application::ArtifactLifecycleRepository> =
            Arc::new(MemoryArtifactLifecycleRepository::default());
        let artifact_publications: Arc<dyn classveil_application::ArtifactPublicationRepository> =
            Arc::new(MemoryArtifactPublicationRepository::default());
        let artifact_references: Arc<dyn classveil_application::ArtifactReferenceCheck> =
            Arc::new(MemoryArtifactReferenceCheck::default());
        let artifact_storage_adapter: Arc<dyn classveil_application::ArtifactStorage> =
            artifact_store.clone() as Arc<dyn classveil_application::ArtifactStorage>;
        let artifact_storage: Arc<dyn ArtifactStorageReader> =
            Arc::clone(&artifact_store) as Arc<dyn ArtifactStorageReader>;

        let queue: Arc<dyn TaskQueuePort> = task_runtime.clone();
        let input_adapter = Arc::new(LocalInputAdapter::new());
        let scanner: Arc<dyn InputScannerPort> = input_adapter.clone();
        let content: Arc<dyn InputContentProviderPort> = input_adapter.clone();
        let clock: Arc<dyn classveil_application::ports::ClockPort> = Arc::new(SystemClock);
        let id_generator = Arc::new(IdGenerator::new());
        // One adapter backs the structured result store port and both query
        // ports, so a result the decompile job publishes is immediately readable
        // (JRX-M5-WF-106 §8) — and then lives only as long as this process.
        let result_store = Arc::new(MemoryRichResultRepository::default());
        // The Artifact Application Service is built here as well as inside the
        // service assembly — both share the same in-memory lifecycle/publication rows
        // and id generator — so the engine-backed pipeline can publish generated
        // source as first-class artifacts that the `artifact` commands later list,
        // export and verify (JRX-M5-WF-107 §11, WF-109 §23).
        let artifact_application: Arc<dyn classveil_application::ArtifactApplicationService> =
            Arc::new(
                classveil_application::DefaultArtifactApplicationService::new(
                    Arc::clone(&artifact_lifecycle),
                    Arc::clone(&artifact_publications),
                    Arc::clone(&artifact_storage_adapter),
                    Arc::clone(&artifact_references),
                    Arc::clone(&id_generator),
                    Arc::clone(&clock),
                ),
            );
        // One registry shared between the pipeline adapter (registers the
        // in-flight token) and the task service (signals cancellation) so a
        // cancel reaches the exact running pipeline cooperatively (§14.2).
        let cancellation = CancellationRegistry::new();
        let pipeline: Arc<dyn PipelineExecutionPort> = Arc::new(EnginePipeline::new(
            scanner.clone(),
            content,
            Arc::clone(&artifact_application),
            cancellation.clone(),
        ));
        let services = Arc::new(ApplicationServices::assemble(ServiceDependencies {
            projects: Arc::new(MemoryProjectRepository::default()),
            inputs: Arc::new(MemoryInputRepository::default()),
            tasks: Arc::new(MemoryTaskRepository::default()),
            results: Arc::new(MemoryResultRepository::default()),
            artifacts: Arc::new(MemoryArtifactRepository::default()),
            diagnostics: Arc::new(MemoryDiagnosticRepository::default()),
            configuration: Arc::new(MemoryConfigurationRepository::new(config.clone())),
            artifact_storage,
            clock: Arc::clone(&clock),
            ids: Arc::clone(&id_generator)
                as Arc<dyn classveil_application::ports::IdGeneratorPort>,
            ids_concrete: Arc::clone(&id_generator),
            queue,
            pipeline,
            scanner,
            rich_results: Arc::clone(&result_store)
                as Arc<dyn classveil_application::result::ResultRepository>,
            result_queries: Arc::clone(&result_store)
                as Arc<dyn classveil_application::result::ResultQueryRepository>,
            cancellation,
            artifact_lifecycle,
            artifact_publications,
            artifact_storage_adapter,
            artifact_references,
            // The unified store, not the legacy `repo::DiagnosticRepository` one the
            // `diagnostics` field above is seeded with; the two share a name.
            diagnostics_rich: Arc::new(
                classveil_application::diagnostics::MemoryDiagnosticRepository::default(),
            ),
        }));
        let lifecycle = Arc::new(ApplicationLifecycle::new());
        if !lifecycle.mark_ready() {
            task_runtime
                .shutdown(ShutdownPolicy::Immediate)
                .map_err(BootstrapError::Runtime)?;
            lifecycle.mark_failed();
            return Err(BootstrapError::ServiceAssembly(
                "application could not reach the Ready state".into(),
            ));
        }

        Ok(ApplicationContext {
            config: Arc::new(config),
            paths: Arc::new(paths),
            lifecycle,
            services,
            task_runtime,
            pipeline_runtime,
            platform: current_platform(),
        })
    }

    /// Builds the store-free one-shot context (§7.1, JRX-TECH-014 §8).
    ///
    /// [`Self::build`] is the full application: configuration, console logging, the
    /// whole service layer with its in-memory stores, and two background runtimes.
    /// `classveil decompile foo.jar -o src/` needs none of that machinery, only the
    /// engine pipeline and the local file scanner — and running the full startup for
    /// it creates worker threads and a service graph the user never asked for.
    ///
    /// What it keeps on purpose: the configuration precedence (§4.3), so
    /// `--config`/`CLASSVEIL_*` still apply, and console logging, so `--verbose`
    /// still means something. What it drops: path resolution, the services and their
    /// stores, the runtimes. Neither entry point writes anything to disk; the
    /// difference is only how much machinery is stood up to answer one invocation.
    /// The pipeline is the same [`EnginePipeline`] the full path builds, so one jar
    /// gets one answer whichever entry point ran it.
    pub fn build_oneshot(options: &BootstrapOptions) -> Result<EphemeralContext, BootstrapError> {
        // 1. Configuration, with the same precedence and validation as a full boot
        //    but no path resolution: nothing here is going to write a file it owns.
        let mut config = match &options.config_path {
            Some(path) => ApplicationConfig::load_optional(path)?,
            None => ApplicationConfig::default(),
        };
        config.apply_env(&|key| std::env::var(key).ok());
        config.apply_options(options);
        config.validate()?;

        // 2. Console logging only. Tests stay silent, and an already-initialized
        //    subscriber is benign rather than fatal.
        let quiet = matches!(options.mode, ApplicationMode::Test);
        let logging_config = LoggingConfig {
            level: config.logging.level.clone(),
            console_enabled: config.logging.console_enabled && !quiet,
        };
        if let Err(error) = init_logging(&logging_config)
            && !matches!(error, LoggingInitError::AlreadyInitialized)
        {
            return Err(BootstrapError::Logging(error));
        }

        // 3. The local input adapter is both the scanner and the content provider,
        //    exactly as in the full composition; the pipeline publishes generated
        //    source into memory instead of an artifact store.
        let adapter = Arc::new(LocalInputAdapter::new());
        let scanner: Arc<dyn InputScannerPort> = adapter.clone();
        let content: Arc<dyn InputContentProviderPort> = adapter;
        let decompiler = OneshotDecompiler::new(scanner, content);

        Ok(EphemeralContext { decompiler })
    }
}

/// The store-free composition result, owned for the process lifetime (§8.2).
///
/// It deliberately exposes no `services`, no `paths` and no store handle of any
/// kind: a one-shot run has no persisted state to reach, and offering a handle
/// to none is clearer than offering one that returns nothing.
pub struct EphemeralContext {
    decompiler: OneshotDecompiler,
}

impl EphemeralContext {
    /// The runner to decompile or scan with.
    pub fn decompiler(&self) -> &OneshotDecompiler {
        &self.decompiler
    }
}

impl std::fmt::Debug for EphemeralContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The adapter holds the pipeline's ports and nothing else; there is no
        // persisted state to identify it by, so say exactly that.
        f.debug_struct("EphemeralContext")
            .field("store", &"none")
            .finish_non_exhaustive()
    }
}
