//! Composition root (JRX-M5-WF-101 §7, §8, §9, §10; JRX-TECH-003 §4.3).
//!
//! CLI and Desktop call only [`ApplicationBootstrap::build`]; they never touch
//! Infrastructure internals or Platform directly. The builder assembles, in a
//! fixed order, configuration, paths, logging, the SQLite database, artifact
//! storage and the task/pipeline runtimes, then produces an
//! [`ApplicationContext`]. Any step failure releases the resources already
//! created and returns a [`BootstrapError`] — the application never reaches
//! `Ready` on a partial initialization (§7.3).

use std::sync::Arc;

use classveil_application::assembly::{ApplicationServices, ServiceDependencies};
use classveil_application::bootstrap::{
    ApplicationConfig, ApplicationLifecycle, ApplicationMode, ApplicationPaths,
    ArtifactStoragePort, BootstrapOptions, ConfigError, DatabasePort, PathError,
    PipelineRuntimePort, ShutdownPolicy, TaskRuntimePort,
};
use classveil_application::cancellation::CancellationRegistry;
use classveil_application::common::IdGenerator;
use classveil_application::error::ApplicationError;
use classveil_application::input::{InputContentProviderPort, InputScannerPort};
use classveil_application::memory::{
    MemoryArtifactRepository, MemoryConfigurationRepository, MemoryDiagnosticRepository,
    MemoryResultRepository,
};
use classveil_application::oneshot::OneshotDecompiler;
use classveil_application::pipeline_engine::EnginePipeline;
use classveil_application::ports::{PipelineExecutionPort, SystemClock, TaskQueuePort};
use classveil_application::repo::ArtifactStorageReader;
use classveil_platform::{
    ApplicationDirectories, PlatformError, PlatformInfo, SystemDirectories, current_platform,
    ensure_directory,
};
use thiserror::Error;

use crate::artifact::{
    FileArtifactStorage, SqliteArtifactLifecycleRepository, SqliteArtifactPublicationRepository,
    SqliteArtifactReferenceCheck,
};
use crate::database::{DatabaseError, SqliteDatabase};
use crate::diagnostics::SqliteDiagnosticRepository;
use crate::input::LocalInputAdapter;
use crate::logging::{LoggingConfig, LoggingGuard, LoggingInitError, init_logging};
use crate::project::{SqliteInputRepository, SqliteProjectRepository};
use crate::result::SqliteResultRepository;
use crate::runtime::{PipelineRuntime, TaskRuntime};
use crate::task::SqliteTaskRepository;

/// Application startup failures at the composition boundary (§12.1).
#[derive(Debug, Error)]
pub enum BootstrapError {
    /// Configuration loading or validation failed.
    #[error("configuration error: {0}")]
    Configuration(#[from] ConfigError),
    /// Application path resolution failed.
    #[error("path resolution error: {0}")]
    PathResolution(#[from] PathError),
    /// Platform capability or directory creation failed.
    #[error("platform initialization failed: {0}")]
    Platform(#[from] PlatformError),
    /// Logging initialization failed.
    #[error("logging initialization failed: {0}")]
    Logging(#[from] LoggingInitError),
    /// Database initialization or migration failed.
    #[error("database initialization failed: {0}")]
    Database(#[from] DatabaseError),
    /// Artifact storage initialization failed.
    #[error("artifact storage initialization failed: {0}")]
    ArtifactStorage(#[source] ApplicationError),
    /// Task/pipeline runtime initialization failed.
    #[error("runtime initialization failed: {0}")]
    Runtime(#[source] ApplicationError),
    /// Application service assembly failed (WF-102 owns the full wiring).
    #[error("service assembly failed: {0}")]
    ServiceAssembly(String),
    /// Startup task recovery could not reconcile non-terminal tasks
    /// (JRX-M5-WF-105 §15.2).
    #[error("task recovery failed: {0}")]
    Recovery(#[source] ApplicationError),
}

impl BootstrapError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Configuration(source) => source.code(),
            Self::PathResolution(source) => source.code(),
            Self::Platform(source) => source.code(),
            Self::Logging(source) => source.code(),
            Self::Database(source) => source.code(),
            Self::ArtifactStorage(source) => source.code(),
            Self::Runtime(source) => source.code(),
            Self::Recovery(source) => source.code(),
            Self::ServiceAssembly(_) => "CV-INF-BOOT-001",
        }
    }
}

/// Assembled application dependencies owned by the entry point for the whole
/// process lifetime (§8.2).
pub struct ApplicationContext {
    /// Resolved and validated configuration.
    pub config: Arc<ApplicationConfig>,
    /// Resolved directory layout.
    pub paths: Arc<ApplicationPaths>,
    /// Shared lifecycle state machine.
    pub lifecycle: Arc<ApplicationLifecycle>,
    /// Assembled application services.
    pub services: Arc<ApplicationServices>,
    /// SQLite metadata store.
    pub database: Arc<SqliteDatabase>,
    /// Filesystem artifact store.
    pub artifacts: Arc<FileArtifactStorage>,
    /// Background task runtime.
    pub task_runtime: Arc<TaskRuntime>,
    /// Pipeline runtime.
    pub pipeline_runtime: Arc<PipelineRuntime>,
    platform: PlatformInfo,
    // Held for the process lifetime; dropping flushes file logging.
    _logging: Option<LoggingGuard>,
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
        // The database closes and logging flushes on drop; WF-105/107 add the
        // explicit metadata/artifact flush steps ahead of them.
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
        // The concrete adapters hold non-Debug resources (a SQLite handle,
        // worker threads, a logging guard); expose the observable identity.
        f.debug_struct("ApplicationContext")
            .field("state", &self.lifecycle.state())
            .field("paths", &self.paths)
            .field("schema_version", &self.database.schema_version())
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

        // 3. Create the directory layout before any component writes to it.
        //    The artifact root is created by the storage adapter itself (step
        //    6) so its failure is reported as an ArtifactStorage error.
        for directory in [
            &paths.config,
            &paths.data,
            &paths.cache,
            &paths.logs,
            &paths.temporary,
        ] {
            ensure_directory(directory)?;
        }

        // 4. Initialize logging. Tests stay silent and never install a global
        //    subscriber twice; an already-initialized subscriber is benign.
        let quiet = matches!(options.mode, ApplicationMode::Test);
        let file_enabled = config.logging.file_enabled && !quiet;
        let logging_config = LoggingConfig {
            level: config.logging.level.clone(),
            console_enabled: config.logging.console_enabled && !quiet,
            file_enabled,
            directory: file_enabled.then(|| paths.logs.clone()),
        };
        let logging = match init_logging(&logging_config) {
            Ok(guard) => Some(guard),
            Err(LoggingInitError::AlreadyInitialized) => None,
            Err(error) => return Err(BootstrapError::Logging(error)),
        };

        // 5. Initialize the database and apply migrations.
        let database = Arc::new(SqliteDatabase::open(
            &paths.database,
            config.database.busy_timeout_ms,
        )?);
        database.migrate().map_err(DatabaseError::Migrate)?;

        // 5b. Reconcile tasks left non-terminal by an unclean shutdown before
        //     anything is scheduled (§15.2): a persisted Running/Dispatching
        //     task is never assumed still live, a Cancelling one is completed.
        let task_store = Arc::new(SqliteTaskRepository::new(Arc::clone(&database)));
        task_store
            .recover_non_terminal(classveil_application::common::Timestamp::now())
            .map_err(BootstrapError::Recovery)?;

        // 6. Initialize artifact storage (layout only, no content scan).
        let artifacts = Arc::new(FileArtifactStorage::new(paths.artifacts.clone()));
        artifacts
            .prepare()
            .map_err(BootstrapError::ArtifactStorage)?;
        // WF-107 SQLite adapters: lifecycle rows, publication ledger and the
        // reference-check consulted before physical delete. They share the
        // same `SqliteDatabase` handle as the rest of the persistence layer.
        let artifact_lifecycle: Arc<dyn classveil_application::ArtifactLifecycleRepository> =
            Arc::new(SqliteArtifactLifecycleRepository::new(Arc::clone(
                &database,
            )));
        let artifact_publications: Arc<dyn classveil_application::ArtifactPublicationRepository> =
            Arc::new(SqliteArtifactPublicationRepository::new(Arc::clone(
                &database,
            )));
        let artifact_references: Arc<dyn classveil_application::ArtifactReferenceCheck> =
            Arc::new(SqliteArtifactReferenceCheck::new(Arc::clone(&database)));
        let artifact_storage_adapter: Arc<dyn classveil_application::ArtifactStorage> =
            Arc::clone(&artifacts) as Arc<dyn classveil_application::ArtifactStorage>;

        // 7. Initialize the task and pipeline runtimes.
        let task_runtime = Arc::new(TaskRuntime::new(config.runtime.max_concurrent_tasks));
        task_runtime.start().map_err(BootstrapError::Runtime)?;
        let pipeline_runtime = Arc::new(PipelineRuntime::new(options.enable_recovery));

        // 8. Assemble services and reach Ready (§8.3, §9.3, WF-102 §16).
        //    WF-102 wires in-memory repositories; WF-105/106/107 replace the
        //    task/result/artifact stores with SQLite-backed adapters. WF-104
        //    replaces the placeholder with the engine-backed M1–M4 pipeline:
        //    the local input adapter is both the scanner and the content
        //    provider, and the artifact store publishes generated source.
        //    The concrete adapters are coerced to their port trait objects.
        let artifact_storage: Arc<dyn ArtifactStorageReader> = artifacts.clone();
        let queue: Arc<dyn TaskQueuePort> = task_runtime.clone();
        let input_adapter = Arc::new(LocalInputAdapter::new());
        let scanner: Arc<dyn InputScannerPort> = input_adapter.clone();
        let content: Arc<dyn InputContentProviderPort> = input_adapter.clone();
        let clock: Arc<dyn classveil_application::ports::ClockPort> = Arc::new(SystemClock);
        let id_generator = Arc::new(IdGenerator::new());
        // The structured result store persists Task/Class/Method results and
        // their Artifact/Diagnostic/Provenance associations on SQLite (v3).
        // One adapter backs both the persistence and query ports so a
        // published result is immediately readable (JRX-M5-WF-106 §8).
        let result_store = Arc::new(SqliteResultRepository::new(Arc::clone(&database)));
        // The Artifact Application Service is built here as well as inside the
        // service assembly (both share the same SQLite lifecycle/publication
        // rows and id generator) so the engine-backed pipeline can publish
        // generated source as first-class artifacts that the `artifact` commands
        // later list, export and verify (JRX-M5-WF-107 §11, WF-109 §23).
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
            projects: Arc::new(SqliteProjectRepository::new(Arc::clone(&database))),
            inputs: Arc::new(SqliteInputRepository::new(Arc::clone(&database))),
            tasks: Arc::clone(&task_store) as Arc<dyn classveil_application::repo::TaskRepository>,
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
                as Arc<dyn classveil_application::ResultRepository>,
            result_queries: Arc::clone(&result_store)
                as Arc<dyn classveil_application::result::ResultQueryRepository>,
            cancellation,
            artifact_lifecycle,
            artifact_publications,
            artifact_storage_adapter,
            artifact_references,
            diagnostics_rich: Arc::new(SqliteDiagnosticRepository::new(Arc::clone(&database))),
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
            database,
            artifacts,
            task_runtime,
            pipeline_runtime,
            platform: current_platform(),
            _logging: logging,
        })
    }

    /// Builds the store-free one-shot context (§7.1, JRX-TECH-014 §8).
    ///
    /// [`Self::build`] is the full application: configuration, directory layout, a
    /// SQLite metadata store, a content-addressed artifact store and two background
    /// runtimes. `classveil decompile foo.jar -o src/` needs none of that machinery,
    /// only the engine pipeline and the local file scanner — and running the full
    /// startup for it creates a data root, a database file and worker threads the
    /// user never asked for and cannot point at afterwards.
    ///
    /// What it keeps on purpose: the configuration precedence (§4.3), so
    /// `--config`/`CLASSVEIL_*` still apply, and console logging, so `--verbose`
    /// still means something. What it drops: every directory creation, the database
    /// and its migrations, the artifact store and the runtimes. The pipeline is the
    /// same [`EnginePipeline`] the persisted path builds, so one jar gets one answer
    /// whichever entry point ran it.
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

        // 2. Console logging only, and never a log file: `config.logging.file_enabled`
        //    is overridden rather than honoured, because honouring it would mean
        //    creating a logs directory, which is the first thing this entry point
        //    exists to avoid.
        let quiet = matches!(options.mode, ApplicationMode::Test);
        let logging_config = LoggingConfig {
            level: config.logging.level.clone(),
            console_enabled: config.logging.console_enabled && !quiet,
            file_enabled: false,
            directory: None,
        };
        let logging = match init_logging(&logging_config) {
            Ok(guard) => Some(guard),
            Err(LoggingInitError::AlreadyInitialized) => None,
            Err(error) => return Err(BootstrapError::Logging(error)),
        };

        // 3. The local input adapter is both the scanner and the content provider,
        //    exactly as in the full composition; the pipeline publishes generated
        //    source into memory instead of an artifact store.
        let adapter = Arc::new(LocalInputAdapter::new());
        let scanner: Arc<dyn InputScannerPort> = adapter.clone();
        let content: Arc<dyn InputContentProviderPort> = adapter;
        let decompiler = OneshotDecompiler::new(scanner, content);

        Ok(EphemeralContext {
            decompiler,
            _logging: logging,
        })
    }
}

/// The store-free composition result, owned for the process lifetime (§8.2).
///
/// It deliberately exposes no `services`, no `database` and no `paths`: a one-shot
/// run has no persisted state to reach, and offering a handle to none is clearer
/// than offering one that returns nothing.
pub struct EphemeralContext {
    decompiler: OneshotDecompiler,
    // Held so dropping the context flushes logging, as `ApplicationContext` does.
    _logging: Option<LoggingGuard>,
}

impl EphemeralContext {
    /// The runner to decompile or scan with.
    pub fn decompiler(&self) -> &OneshotDecompiler {
        &self.decompiler
    }
}

impl std::fmt::Debug for EphemeralContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The adapter holds a logging guard and the pipeline its ports; there is no
        // persisted state to identify it by, so say exactly that.
        f.debug_struct("EphemeralContext")
            .field("store", &"none")
            .finish_non_exhaustive()
    }
}
