//! M4→M5 recovery contract tests (JRX-M4-012 §26, docs/engineering
//! /m4-m5-contract.md).
//!
//! Pins the frozen public surface the M5 Application layer consumes from the
//! M4 engine: the synchronous `RecoveryOrchestrator` entry point, the
//! `RecoveryResult` shape, the `RecoveryStatus`/`RecoveryTaskState`
//! semantics, and the `RecoveryOutcome` invariants. Any breakage here is a
//! contract violation requiring a new ADR — the engine keeps this surface
//! stable while M5 owns async scheduling, persistence and multi-input fan-in.

use classveil_engine::recovery::limits::CancellationToken;
use classveil_engine::recovery::orchestration::{
    ArtifactKind, CompilationUnitRecoveryResult, MethodRecoveryResult, RecoveryInput,
    RecoveryOptions, RecoveryOrchestrator, RecoveryRequest, RecoveryResult,
    RecoveryScopeDescriptor, RecoverySummary, RecoveryTaskState, SyncRecoveryOrchestrator,
};
use classveil_engine::recovery::{RecoveryOutcome, RecoveryStage, RecoveryStatus, codes};

fn sample_request(bytes: Vec<u8>) -> RecoveryRequest {
    RecoveryRequest {
        request_id: classveil_engine::recovery::orchestration::RecoveryRequestId("contract".into()),
        inputs: vec![RecoveryInput::ClassBytes(bytes)],
        scope: RecoveryScopeDescriptor::Class,
        options: RecoveryOptions::default(),
    }
}

/// Contract point one: the orchestrator entry point is object-safe and
/// returns the frozen `RecoveryOutcome<RecoveryResult>` channel M5 depends on.
#[test]
fn orchestrator_is_object_safe_and_typed() {
    let dyn_orchestrator: &dyn RecoveryOrchestrator = &SyncRecoveryOrchestrator::default();
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m3/java8/LoopFor.class");
    let bytes = std::fs::read(path).expect("corpus present");
    let outcome: RecoveryOutcome<RecoveryResult> = dyn_orchestrator.recover(&sample_request(bytes));
    assert!(
        outcome.result.is_some(),
        "a valid class must publish a result"
    );
}

/// Contract point two: the result fields M5 reads are present and typed exactly.
#[test]
fn result_model_exposes_the_frozen_fields() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m3/java8/LoopFor.class");
    let bytes = std::fs::read(path).expect("corpus present");
    let result = SyncRecoveryOrchestrator::default()
        .recover(&sample_request(bytes))
        .result
        .expect("result");

    let _: RecoveryStatus = result.status;
    let _: RecoveryScopeDescriptor = result.scope;
    let classes: &[classveil_engine::recovery::orchestration::ClassRecoveryResult] =
        &result.classes;
    let methods: &[MethodRecoveryResult] = &classes[0].methods;
    let units: &[CompilationUnitRecoveryResult] = &result.compilation_units;
    let summary: &RecoverySummary = &result.summary;
    let _ = (methods, units, summary);

    // Every method result carries a status and a body flag; every unit carries
    // source. These are the columns M5 renders.
    for method in &classes[0].methods {
        let _: bool = method.has_body;
    }
    for unit in &result.compilation_units {
        let _ = unit.source.as_str();
    }
}

/// Contract point three: `Cancelled` and `Failed` remain distinct terminal
/// states M5 maps onto different UI outcomes (JRX-M4-011 §8.4).
#[test]
fn task_state_distinguishes_cancelled_failed_partial() {
    assert!(RecoveryTaskState::from_status(RecoveryStatus::Cancelled, false).is_terminal());
    assert_eq!(
        RecoveryTaskState::from_status(RecoveryStatus::Cancelled, false),
        RecoveryTaskState::Cancelled
    );
    assert_eq!(
        RecoveryTaskState::from_status(RecoveryStatus::Failed, false),
        RecoveryTaskState::Failed
    );
    assert_eq!(
        RecoveryTaskState::from_status(RecoveryStatus::Partial, false),
        RecoveryTaskState::PartiallyCompleted
    );
    assert_ne!(RecoveryTaskState::Cancelled, RecoveryTaskState::Failed);
}

/// Contract point four: the `RecoveryOutcome` invariant survives the boundary
/// so M5 never renders a silent failure.
#[test]
fn outcome_invariant_holds_for_cancelled() {
    let token = CancellationToken::new();
    token.cancel();
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/m3/java8/LoopFor.class");
    let bytes = std::fs::read(path).expect("corpus present");
    let outcome = classveil_engine::recovery::orchestration::recover_with_cancellation(
        &sample_request(bytes),
        token,
    );
    assert_eq!(outcome.status, RecoveryStatus::Cancelled);
    assert!(
        outcome
            .diagnostics
            .iter()
            .any(|d| d.stage == RecoveryStage::Cancellation || d.code == codes::RCV_CAN_001),
        "cancellation is evidenced, not silent"
    );
    assert!(outcome.result.is_none());
}

/// Contract point five: the publication channel exposes artifact kinds M5
/// persists (source, source map, quality report) without leaking internals.
#[test]
fn artifact_kinds_are_a_closed_enumeration() {
    let kinds = [
        ArtifactKind::GeneratedSource,
        ArtifactKind::SourceMap,
        ArtifactKind::QualityReport,
    ];
    // Ensure the enum stays exactly three variants (M5 match arms freeze).
    assert_eq!(kinds.len(), 3);
    let first = kinds[0];
    match first {
        ArtifactKind::GeneratedSource | ArtifactKind::SourceMap | ArtifactKind::QualityReport => {}
    }
}
