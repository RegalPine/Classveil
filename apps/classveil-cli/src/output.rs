//! Output architecture: the JSON envelope, human rendering and stream
//! isolation (JRX-M5-WF-109 §14, §16).
//!
//! Business results and JSON go to **stdout**; progress, logs and human error
//! explanations go to **stderr** (§14.4). Under `--output json` stdout holds
//! exactly one JSON document (§14.2) so scripts and Agent Skill can parse it.

use serde_json::{Value, json};

use crate::cli::OutputFormat;
use crate::error::CliError;

/// The JSON schema version of the envelope (§14.2).
pub const SCHEMA_VERSION: &str = "1";

/// The command outcome category surfaced in the envelope `status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Command fully succeeded.
    Success,
    /// Command succeeded but the result is partial (§15.2).
    Partial,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Partial => "partial",
        }
    }
}

/// A successful command result: the data, a human rendering and the process
/// exit code (§15.2 keeps exit code and status consistent).
#[derive(Debug)]
pub struct CommandOutput {
    /// Success or partial.
    pub status: Status,
    /// Machine-readable payload.
    pub data: Value,
    /// Human-readable rendering for `human` output.
    pub human: String,
    /// Resolved exit code for this outcome.
    pub exit_code: i32,
    /// True when the handler already streamed JSONL events to stdout; the
    /// final envelope is then suppressed (§7.4, M6-WF-04).
    pub streamed: bool,
}

impl CommandOutput {
    /// A plain success (exit code 0).
    pub fn success(data: Value, human: impl Into<String>) -> Self {
        Self {
            status: Status::Success,
            data,
            human: human.into(),
            exit_code: 0,
            streamed: false,
        }
    }

    /// A partial success carrying an explicit exit code (§15.2).
    pub fn partial(data: Value, human: impl Into<String>, exit_code: i32) -> Self {
        Self {
            status: Status::Partial,
            data,
            human: human.into(),
            exit_code,
            streamed: false,
        }
    }

    /// Marks the JSONL event stream as already delivered (§7.4).
    #[must_use]
    pub fn streamed(mut self) -> Self {
        self.streamed = true;
        self
    }
}

/// Serializes a value into envelope JSON data, never leaking a Debug form.
pub fn to_data<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Builds the success/partial envelope (§14.2).
pub fn envelope(command: &str, request_id: &str, status: Status, data: Value) -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "command": command,
        "status": status.as_str(),
        "data": data,
        "error": Value::Null,
        "meta": { "request_id": request_id },
    })
}

/// Builds the error envelope (§14.2).
pub fn error_envelope(command: &str, request_id: &str, error: &CliError) -> Value {
    json!({
        "schema_version": SCHEMA_VERSION,
        "command": command,
        "status": "error",
        "data": Value::Null,
        "error": {
            "code": error.code,
            "message": error.message,
            "retryable": error.retryable,
        },
        "meta": { "request_id": request_id },
    })
}

/// Emits a successful outcome on the correct stream (§14.4). JSONL writes one
/// compact line per document (§7.4); a streamed command suppresses the final
/// envelope because its event lines already carry the outcome.
pub fn emit(format: OutputFormat, command: &str, request_id: &str, output: &CommandOutput) {
    match format {
        OutputFormat::Json => {
            let doc = envelope(command, request_id, output.status, output.data.clone());
            println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        }
        OutputFormat::Jsonl => {
            if !output.streamed {
                let doc = envelope(command, request_id, output.status, output.data.clone());
                println!("{}", serde_json::to_string(&doc).unwrap_or_default());
            }
        }
        OutputFormat::Human => {
            println!("{}", output.human);
        }
    }
}

/// Emits an error outcome (§14.4): JSON errors go to stdout for machine
/// parsing; human errors go to stderr so stdout stays clean.
pub fn emit_error(format: OutputFormat, command: &str, request_id: &str, error: &CliError) {
    match format {
        OutputFormat::Json => {
            let doc = error_envelope(command, request_id, error);
            println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        }
        OutputFormat::Jsonl => {
            let doc = error_envelope(command, request_id, error);
            println!("{}", serde_json::to_string(&doc).unwrap_or_default());
        }
        OutputFormat::Human => {
            eprintln!(
                "classveil: error ({}): {}{}",
                error.code,
                error.message,
                if error.retryable { " [retryable]" } else { "" }
            );
        }
    }
}

// --- JSONL event stream (JRX-TECH-014 §7.4, frozen by M6-WF-04) ----------

/// Writes one JSONL event line to stdout. Every event is a single compact,
/// independently valid JSON object carrying a `type` discriminator.
pub fn emit_event(event: Value) {
    println!("{}", serde_json::to_string(&event).unwrap_or_default());
}

/// `task_started` — a task was accepted and entered the runtime (§7.4).
#[must_use]
pub fn ev_task_started(task_id: &str, input: &str) -> Value {
    json!({"type": "task_started", "task_id": task_id, "input": input})
}

/// `progress` — only real runtime counts; unknowns are omitted, never
/// estimated (§7.4, §7.6).
#[must_use]
pub fn ev_progress(
    task_id: &str,
    stage: Option<&str>,
    completed: Option<u64>,
    total: Option<u64>,
) -> Value {
    let mut event = json!({"type": "progress", "task_id": task_id});
    let obj = event.as_object_mut().expect("json object");
    if let Some(stage) = stage {
        obj.insert("stage".into(), json!(stage));
    }
    if let (Some(done), Some(all)) = (completed, total) {
        obj.insert("completed".into(), json!(done));
        obj.insert("total".into(), json!(all));
    }
    event
}

/// `diagnostic` — one normalized diagnostic of the finished task (§7.4).
#[must_use]
pub fn ev_diagnostic(code: &str, severity: &str, message: &str) -> Value {
    json!({"type": "diagnostic", "code": code, "severity": severity, "message": message})
}

/// `task_completed` — the terminal event; `success` mirrors the task status,
/// never the process exit code (§7.4, §8.4).
#[must_use]
pub fn ev_task_completed(task_id: &str, status: &str, success: bool) -> Value {
    json!({"type": "task_completed", "task_id": task_id, "status": status, "success": success})
}

/// The single rule behind `task_completed.success` (§7.4, frozen by M6-WF-04 and
/// corrected by M6-WF-07): it reports whether the run produced a usable,
/// published outcome — so it is deliberately independent of the exit code, which
/// answers "did the caller ask for more than the run delivered".
///
/// `Completed`, `CompletedWithWarnings` (the warnings are advisory) and `Partial`
/// (the partial result is the honest, published one) are all usable. `Failed`,
/// `Cancelled`, `ResourceLimited` and the non-terminal states are not.
#[must_use]
pub fn status_success(status: classveil_application::common::TaskStatus) -> bool {
    use classveil_application::common::TaskStatus;
    matches!(
        status,
        TaskStatus::Completed | TaskStatus::CompletedWithWarnings | TaskStatus::Partial
    )
}

/// Writes one progress line to stderr (§16.3); stdout is never touched.
pub fn progress(message: &str) {
    eprintln!("[Running] {message}");
}
