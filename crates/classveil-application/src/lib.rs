//! Classveil Application Services
//!
//! Coordinates application use cases and execution workflows. Depends only
//! on the public APIs of Domain and Engine; external capabilities are
//! expressed as ports implemented by Infrastructure (JRX-TECH-003).

#![forbid(unsafe_code)]

pub mod artifact;
pub mod assembly;
pub mod bootstrap;
pub mod cancellation;
pub mod common;
pub mod diagnostics;
pub mod dto;
pub mod error;
pub mod input;
pub mod memory;
pub mod oneshot;
pub mod pipeline;
pub mod pipeline_engine;
pub mod ports;
pub mod repo;
pub mod result;
pub mod services;
pub mod source_export;
pub mod task;

pub use artifact::{
    Artifact, ArtifactApplicationService, ArtifactAvailability, ArtifactFormat,
    ArtifactLifecycleRepository, ArtifactPublicationRepository, ArtifactQuery,
    ArtifactReferenceCheck, ArtifactReferenceResolver, ArtifactStatus, ArtifactStorage,
    ArtifactStorageRef, ArtifactType, ArtifactWriter, CreateArtifactRequest,
    DefaultArtifactApplicationService, DisplayName, IntegrityStatus, IntegrityVerificationResult,
    MemoryArtifactLifecycleRepository, MemoryArtifactPublicationRepository,
    MemoryArtifactReferenceCheck, MemoryArtifactStorage, PublicationRecord, PublicationStatus,
    PublishArtifactRequest, RecoveryReport, ResolvedArtifact, RetentionPolicy, TransitionError,
    check_transition, reference_for, sha256_hex,
};
pub use assembly::{ApplicationServices, ServiceDependencies};
pub use bootstrap::{
    ApplicationConfig, ApplicationLifecycle, ApplicationMode, ApplicationPaths, ApplicationState,
    BootstrapOptions, ConfigError, LogLevel, PathError, ShutdownPolicy,
};
pub use cancellation::CancellationRegistry;
pub use common::{
    ArtifactId, ArtifactKind, DiagnosticId, DiagnosticSeverity, IdGenerator, InputId,
    InputSourceKind, InputStatus, Page, PageRequest, PartialGenerationPolicy, ProjectId, ResultId,
    ResultStatus, TaskId, TaskStatus, Timestamp,
};
pub use diagnostics::{
    DefaultDiagnosticApplicationService, Diagnostic, DiagnosticCategory, DiagnosticCode,
    DiagnosticCodeDefinition, DiagnosticCodeRegistry, DiagnosticContext, DiagnosticCounts,
    DiagnosticEvidence, DiagnosticExportFormat, DiagnosticExportRequest, DiagnosticFilter,
    DiagnosticIngestRequest, DiagnosticIngestResult, DiagnosticLocation, DiagnosticOrigin,
    DiagnosticPage, DiagnosticQuery, DiagnosticRepository, DiagnosticSort, DiagnosticSource,
    DiagnosticStatus, DiagnosticsApplicationService, EvidenceConfidence, EvidenceType,
    MemoryDiagnosticRepository, RULE_VERSION, SourceSpan, UpdateDiagnosticStatusRequest,
    category_for_source, from_engine_class_diagnostic, matches_filter, normalize, render_report,
    sort_diagnostics,
};
pub use error::{ApplicationError, ErrorContext, UserFacingError};
pub use oneshot::{OneshotDecompiler, OneshotReport, RecoveredSource};
pub use pipeline::{
    ClassPipelineResult, ClassPipelineStatus, ExecutionGroup, ExecutionScope, MethodPipelineResult,
    PipelineDefinition, PipelineExecutionMetrics, PipelineExecutionPlan, PipelineFailurePolicy,
    PipelinePlanner, PipelineResult, PipelineStatus, PlanError, PlannedStage, StageDefinition,
    StageId, StageKind, StageStatus, decompile_pipeline_definition, roll_up_class_status,
    roll_up_pipeline_status,
};
pub use pipeline_engine::EnginePipeline;
pub use result::{
    ArtifactReference, ArtifactReferenceDto, ArtifactRole, ClassResult, ClassResultDto,
    ClassResultQuery, ClassResultStatus, ClassResultSummary, DefaultResultMapper,
    DiagnosticsSummary, DiagnosticsSummaryDto, MethodIdentity, MethodResult, MethodResultDto,
    MethodResultQuery, MethodResultStatus, MethodSummary, PersistPipelineResultRequest,
    QualitySummary, QualitySummaryDto, ResultApplicationService, ResultApplicationServiceImpl,
    ResultMapper, ResultMappingError, ResultOwnerType, ResultQuery, ResultRepository,
    ResultSummary, ResultSummaryDto, TaskResult, TaskResultDto, TaskResultSnapshot,
    aggregate_summary, class_status_from_pipeline, method_status_from_stage, method_summary_of,
    role_for_kind, roll_up_result_status,
};
pub use services::{
    ArtifactService, ConfigurationService, DecompileService, DiagnosticsService, InputService,
    ProjectService, ResultService, TaskService,
};
pub use source_export::{
    ExportSkip, ExportSkipReason, PACKAGE_SCAN_LINES, PackageClaim, SOURCE_HEAD, SourceExport,
    SourceItem, export_file_name, package_of_source, write_source_tree,
};
pub use task::{
    InterruptionReason, RecoveryAction, ResourceBudget, RetryPolicy, TaskConfiguration,
    TaskErrorClass, TaskEvent, TaskEventType, TaskExecutionPolicy, TaskFailure, TaskPhase,
    TaskPriority, TaskProgressEvent, TaskStateMachine, TaskTransitionError, TaskType,
    recovery_action_for,
};
