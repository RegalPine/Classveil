//! Task and pipeline runtime adapters (JRX-M5-WF-101 §7.2 step 6).
//!
//! A synchronous worker pool over `std::thread` + `mpsc`, matching the frozen
//! decision to keep the engine synchronous and avoid an async runtime. WF-101
//! provides start/worker-count/shutdown; WF-105 layers task scheduling and
//! WF-104 the M1–M4 pipeline on top.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use classveil_application::bootstrap::ShutdownPolicy;
use classveil_application::bootstrap::{PipelineRuntimePort, TaskRuntimePort};
use classveil_application::common::TaskId;
use classveil_application::error::ApplicationError;
use classveil_application::ports::{
    PipelineExecutionPort, PipelineJob, PipelineOutcome, QueuedJob, TaskQueuePort,
};

/// A unit of background work.
type Job = Box<dyn FnOnce() + Send + 'static>;

/// Runtime adapter failures.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    /// The runtime was used in an invalid state.
    #[error("task runtime is not running")]
    NotRunning,
}

impl RuntimeError {
    /// Stable error code (see `docs/engineering/error-codes.md`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotRunning => "CV-INF-RUN-001",
        }
    }
}

/// A fixed-size synchronous worker pool.
pub struct TaskRuntime {
    worker_count: usize,
    sender: Mutex<Option<Sender<Job>>>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    running: AtomicBool,
}

impl TaskRuntime {
    /// Creates an unstarted runtime with `worker_count` workers.
    pub fn new(worker_count: usize) -> Self {
        Self {
            worker_count: worker_count.max(1),
            sender: Mutex::new(None),
            workers: Mutex::new(Vec::new()),
            running: AtomicBool::new(false),
        }
    }

    /// Submits a job; rejected once shutdown has begun.
    pub fn submit(&self, job: Job) -> Result<(), ApplicationError> {
        let guard = self.sender.lock().unwrap_or_else(|e| e.into_inner());
        let sender = guard.as_ref().ok_or_else(|| ApplicationError::PortFailed {
            operation: "task.submit".into(),
            source: Box::new(RuntimeError::NotRunning),
        })?;
        sender.send(job).map_err(|_| ApplicationError::PortFailed {
            operation: "task.submit".into(),
            source: Box::new(RuntimeError::NotRunning),
        })
    }
}

impl TaskQueuePort for TaskRuntime {
    fn enqueue(&self, job: QueuedJob) -> Result<(), ApplicationError> {
        self.submit(job)
    }

    fn cancel(&self, _task_id: &TaskId) -> Result<(), ApplicationError> {
        // WF-102: the queue holds opaque jobs without a per-task registry, so
        // cancellation is recorded by the Task service on the task record.
        // WF-105 wires a cancellation token registry for in-flight pipelines.
        Ok(())
    }
}

impl TaskRuntimePort for TaskRuntime {
    fn start(&self) -> Result<(), ApplicationError> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let (sender, receiver): (Sender<Job>, Receiver<Job>) = channel();
        let queue = Arc::new(Mutex::new(receiver));
        *self.sender.lock().unwrap_or_else(|e| e.into_inner()) = Some(sender);

        let mut workers = self.workers.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..self.worker_count {
            let queue = Arc::clone(&queue);
            let handle = std::thread::spawn(move || {
                loop {
                    // Lock, pop one job, release the lock before running it so a
                    // long job never blocks other workers from dequeuing.
                    let job = {
                        let receiver = queue.lock().unwrap_or_else(|e| e.into_inner());
                        receiver.recv()
                    };
                    match job {
                        Ok(job) => job(),
                        // Sender dropped and queue drained: exit the worker.
                        Err(_) => break,
                    }
                }
            });
            workers.push(handle);
        }
        Ok(())
    }

    fn worker_count(&self) -> usize {
        self.worker_count
    }

    fn shutdown(&self, policy: ShutdownPolicy) -> Result<(), ApplicationError> {
        self.running.store(false, Ordering::SeqCst);
        // Dropping the sender closes the queue; workers finish in-flight jobs
        // (Graceful) and then exit. Immediate does not wait for the join.
        *self.sender.lock().unwrap_or_else(|e| e.into_inner()) = None;

        let workers: Vec<JoinHandle<()>> =
            std::mem::take(&mut *self.workers.lock().unwrap_or_else(|e| e.into_inner()));
        if policy == ShutdownPolicy::Graceful {
            for worker in workers {
                let _ = worker.join();
            }
        }
        Ok(())
    }
}

/// Hosts the M1–M4 pipeline execution (WF-104 fills in the orchestration).
#[derive(Debug)]
pub struct PipelineRuntime {
    recovery_enabled: bool,
}

impl PipelineRuntime {
    /// Creates a pipeline runtime; `recovery_enabled` gates the M4 stages.
    pub fn new(recovery_enabled: bool) -> Self {
        Self { recovery_enabled }
    }
}

impl PipelineRuntimePort for PipelineRuntime {
    fn recovery_enabled(&self) -> bool {
        self.recovery_enabled
    }

    fn shutdown(&self, _policy: ShutdownPolicy) -> Result<(), ApplicationError> {
        // The pipeline holds no independent OS resources in WF-101; the task
        // runtime owns the worker threads. Nothing to release here.
        Ok(())
    }
}

/// WF-102 placeholder pipeline: the real M1–M4 engine execution is wired by
/// WF-104. Submitting work before then fails cleanly rather than reporting a
/// false success (JRX-M5-WF-102 §7.6, JRX-M4-012 §3.7 No False Pass).
#[derive(Debug, Default)]
pub struct PendingPipeline;

impl PipelineExecutionPort for PendingPipeline {
    fn execute(&self, _job: PipelineJob) -> Result<PipelineOutcome, ApplicationError> {
        Err(ApplicationError::Internal {
            reason: "pipeline execution is wired in WF-104".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn starts_runs_and_shuts_down() {
        let runtime = TaskRuntime::new(2);
        runtime.start().expect("start");
        assert_eq!(runtime.worker_count(), 2);

        let counter = Arc::new(AtomicUsize::new(0));
        for _ in 0..10 {
            let counter = Arc::clone(&counter);
            runtime
                .submit(Box::new(move || {
                    counter.fetch_add(1, Ordering::SeqCst);
                }))
                .expect("submit");
        }
        runtime
            .shutdown(ShutdownPolicy::Graceful)
            .expect("shutdown");
        assert_eq!(counter.load(Ordering::SeqCst), 10, "all jobs drained");
    }

    #[test]
    fn submit_after_shutdown_is_rejected() {
        let runtime = TaskRuntime::new(1);
        runtime.start().expect("start");
        runtime
            .shutdown(ShutdownPolicy::Immediate)
            .expect("shutdown");
        let result = runtime.submit(Box::new(|| {}));
        assert!(matches!(result, Err(ApplicationError::PortFailed { .. })));
    }

    #[test]
    fn start_is_idempotent() {
        let runtime = TaskRuntime::new(1);
        runtime.start().expect("first");
        runtime.start().expect("second is a no-op");
        runtime
            .shutdown(ShutdownPolicy::Graceful)
            .expect("shutdown");
    }

    #[test]
    fn pipeline_runtime_reports_recovery_flag() {
        assert!(PipelineRuntime::new(true).recovery_enabled());
        assert!(!PipelineRuntime::new(false).recovery_enabled());
    }
}
