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
}

impl CommandOutput {
    /// A plain success (exit code 0).
    pub fn success(data: Value, human: impl Into<String>) -> Self {
        Self {
            status: Status::Success,
            data,
            human: human.into(),
            exit_code: 0,
        }
    }

    /// A partial success carrying an explicit exit code (§15.2).
    pub fn partial(data: Value, human: impl Into<String>, exit_code: i32) -> Self {
        Self {
            status: Status::Partial,
            data,
            human: human.into(),
            exit_code,
        }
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

/// Emits a successful outcome on the correct stream (§14.4).
pub fn emit(format: OutputFormat, command: &str, request_id: &str, output: &CommandOutput) {
    match format {
        OutputFormat::Json => {
            let doc = envelope(command, request_id, output.status, output.data.clone());
            println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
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

/// Writes one progress line to stderr (§16.3); stdout is never touched.
pub fn progress(message: &str) {
    eprintln!("[Running] {message}");
}
