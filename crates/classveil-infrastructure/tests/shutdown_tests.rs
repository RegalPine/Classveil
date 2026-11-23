//! Graceful shutdown tests (JRX-M5-WF-101 §10, BOOT-010 / BOOT-011).

use classveil_application::bootstrap::{ApplicationState, BootstrapOptions, ShutdownPolicy};
use classveil_infrastructure::ApplicationBootstrap;

fn build() -> (
    tempfile::TempDir,
    classveil_infrastructure::ApplicationContext,
) {
    let tmp = tempfile::tempdir().expect("temp");
    let context = ApplicationBootstrap::build(BootstrapOptions::for_test(tmp.path().to_path_buf()))
        .expect("build");
    (tmp, context)
}

// BOOT-010: a graceful shutdown releases resources and reaches Stopped.
#[test]
fn boot_010_graceful_shutdown_reaches_stopped() {
    let (_tmp, context) = build();
    assert_eq!(context.lifecycle.state(), ApplicationState::Ready);
    context
        .shutdown(ShutdownPolicy::Graceful)
        .expect("shutdown");
    assert_eq!(context.lifecycle.state(), ApplicationState::Stopped);
    assert!(
        !context.lifecycle.can_submit(),
        "no new tasks after shutdown"
    );
}

// BOOT-011: shutdown is bounded and idempotent; a second call is a no-op.
#[test]
fn boot_011_shutdown_is_bounded_and_idempotent() {
    let (_tmp, context) = build();
    let start = std::time::Instant::now();
    context.shutdown(ShutdownPolicy::Graceful).expect("first");
    // Idle workers exit promptly once the queue closes; this bounds the wait.
    assert!(
        start.elapsed() < std::time::Duration::from_secs(5),
        "graceful shutdown must be bounded"
    );
    // A repeated shutdown neither errors nor reopens a terminal state.
    context.shutdown(ShutdownPolicy::Graceful).expect("second");
    assert_eq!(context.lifecycle.state(), ApplicationState::Stopped);
}

// §10.2: the Immediate policy also reaches Stopped without waiting.
#[test]
fn immediate_shutdown_reaches_stopped() {
    let (_tmp, context) = build();
    context
        .shutdown(ShutdownPolicy::Immediate)
        .expect("shutdown");
    assert_eq!(context.lifecycle.state(), ApplicationState::Stopped);
}

// §10.3: dropping a Ready context without an explicit shutdown still releases
// the runtime (best-effort), verified by the absence of a hang/panic.
#[test]
fn drop_without_shutdown_is_safe() {
    let (_tmp, context) = build();
    assert_eq!(context.lifecycle.state(), ApplicationState::Ready);
    drop(context);
}
