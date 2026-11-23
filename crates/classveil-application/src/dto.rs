//! Application service DTOs and request/response models (JRX-M5-WF-102 §5–§11).
//!
//! These are the stable contracts shared by CLI, Desktop and Agent Skill. They
//! never expose engine internals; time uses the application [`Timestamp`] and
//! identifiers use the common ID newtypes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::common::{
    ArtifactId, ArtifactKind, DiagnosticSeverity, InputId, InputSourceKind, InputStatus, ProjectId,
    ResultId, ResultStatus, TaskId, TaskStatus, Timestamp,
};

// --- Project (§5) ----------------------------------------------------------

/// Create-project request (§5.3).
#[derive(Debug, Clone, PartialEq)]
pub struct CreateProjectRequest {
    /// Project name; must be non-empty.
    pub name: String,
    /// Optional description.
    pub description: Option<String>,
    /// Optional workspace directory.
    pub workspace_path: Option<PathBuf>,
}

/// Update-project request (§5.3).
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateProjectRequest {
    /// Target project.
    pub project_id: ProjectId,
    /// New name, when changed.
    pub name: Option<String>,
    /// New description, when changed.
    pub description: Option<String>,
}

/// Project view (§5.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectDto {
    /// Project identifier.
    pub id: ProjectId,
    /// Project name.
    pub name: String,
    /// Description.
    pub description: Option<String>,
    /// Creation time (UTC).
    pub created_at: Timestamp,
    /// Last update time (UTC).
    pub updated_at: Timestamp,
}

// --- Input (§6) ------------------------------------------------------------

/// An input source location (§6.3).
#[derive(Debug, Clone, PartialEq)]
pub enum InputSource {
    /// A single `.class` file.
    ClassFile(PathBuf),
    /// A `.jar`/`.zip` archive.
    Archive(PathBuf),
    /// A directory of class files.
    Directory(PathBuf),
}

impl InputSource {
    /// The path this source points at.
    pub fn path(&self) -> &PathBuf {
        match self {
            Self::ClassFile(path) | Self::Archive(path) | Self::Directory(path) => path,
        }
    }

    /// The classified source kind (extension-based; the scanner refines it
    /// from content per JRX-M5-WF-103 §4).
    pub fn kind(&self) -> InputSourceKind {
        match self {
            Self::ClassFile(_) => InputSourceKind::ClassFile,
            Self::Archive(path) => {
                let is_jar = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("jar"));
                if is_jar {
                    InputSourceKind::JarArchive
                } else {
                    InputSourceKind::ZipArchive
                }
            }
            Self::Directory(_) => InputSourceKind::Directory,
        }
    }
}

/// Input registration options (§6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputOptions {
    /// Recurse into directories.
    pub recursive: bool,
    /// Include `$`-named inner classes.
    pub include_inner_classes: bool,
    /// Maximum entries to accept from a container.
    pub maximum_entries: Option<usize>,
}

impl Default for InputOptions {
    fn default() -> Self {
        Self {
            recursive: true,
            include_inner_classes: true,
            maximum_entries: None,
        }
    }
}

/// Register-input request (§6.3).
#[derive(Debug, Clone, PartialEq)]
pub struct RegisterInputRequest {
    /// Owning project.
    pub project_id: ProjectId,
    /// Source location.
    pub source: InputSource,
    /// Registration options.
    pub options: InputOptions,
}

/// Input view (§6.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputDto {
    /// Input identifier.
    pub id: InputId,
    /// Owning project.
    pub project_id: ProjectId,
    /// Source classification.
    pub source_kind: InputSourceKind,
    /// Source file/dir name.
    pub source_name: String,
    /// Class count discovered by the scan, once known.
    pub class_count: Option<u64>,
    /// Registration/scan status.
    pub status: InputStatus,
}

// --- Decompile (§7) --------------------------------------------------------

/// Decompile options (§7.3).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DecompileOptions {
    /// Target Java class-file version override.
    pub target_java_version: Option<u16>,
    /// Generate Java source.
    pub generate_source: bool,
    /// Generate the bytecode-to-source map.
    pub generate_source_map: bool,
    /// Generate the quality report.
    pub generate_quality_report: bool,
    /// How partial recovery is treated.
    pub partial_generation_policy: crate::common::PartialGenerationPolicy,
}

impl Default for DecompileOptions {
    fn default() -> Self {
        Self {
            target_java_version: None,
            generate_source: true,
            generate_source_map: true,
            generate_quality_report: true,
            partial_generation_policy: crate::common::PartialGenerationPolicy::default(),
        }
    }
}

/// Decompile request (§7.3).
#[derive(Debug, Clone, PartialEq)]
pub struct DecompileRequest {
    /// Owning project.
    pub project_id: ProjectId,
    /// Input to decompile.
    pub input_id: InputId,
    /// Options snapshot for this task.
    pub options: DecompileOptions,
}

/// Decompile submission acknowledgement (§7.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecompileSubmission {
    /// The task created for this submission.
    pub task_id: TaskId,
    /// When the submission was accepted (UTC).
    pub accepted_at: Timestamp,
    /// Task status at submission time.
    pub status: TaskStatus,
}

// --- Task (§8) -------------------------------------------------------------

/// Task progress (§8.3); unknown values stay `None` (never estimated).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TaskProgress {
    /// Current pipeline stage name, when known.
    pub current_stage: Option<String>,
    /// Completed units, when known.
    pub completed_units: Option<u64>,
    /// Total units, when known.
    pub total_units: Option<u64>,
    /// Percentage 0..=100, only when derivable from real counts.
    pub percentage: Option<f32>,
}

impl TaskProgress {
    /// Derives a percentage only when both counts are known and total > 0.
    pub fn with_units(completed: u64, total: u64) -> Self {
        let percentage = if total > 0 {
            Some((completed as f32 / total as f32) * 100.0)
        } else {
            None
        };
        Self {
            current_stage: None,
            completed_units: Some(completed),
            total_units: Some(total),
            percentage,
        }
    }
}

/// Task view (§8.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskDto {
    /// Task identifier.
    pub id: TaskId,
    /// Owning project.
    pub project_id: ProjectId,
    /// Input being decompiled.
    pub input_id: InputId,
    /// Lifecycle status.
    pub status: TaskStatus,
    /// Progress.
    pub progress: TaskProgress,
    /// Creation time (UTC).
    pub created_at: Timestamp,
    /// Start time (UTC), once running.
    pub started_at: Option<Timestamp>,
    /// Completion time (UTC), once terminal.
    pub completed_at: Option<Timestamp>,
}

// --- Result (§9) -----------------------------------------------------------

/// Result view (§9.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DecompileResultDto {
    /// Result identifier.
    pub id: ResultId,
    /// Producing task.
    pub task_id: TaskId,
    /// Publication status (separate from task status).
    pub status: ResultStatus,
    /// Total classes.
    pub class_count: u64,
    /// Classes recovered completely.
    pub successful_class_count: u64,
    /// Classes partially recovered.
    pub partial_class_count: u64,
    /// Classes that failed.
    pub failed_class_count: u64,
    /// Published artifacts.
    pub artifact_ids: Vec<ArtifactId>,
}

// --- Artifact (§10) --------------------------------------------------------

/// Artifact view (§10.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactDto {
    /// Artifact identifier (not a file path).
    pub id: ArtifactId,
    /// Owning result.
    pub result_id: ResultId,
    /// Artifact classification.
    pub kind: ArtifactKind,
    /// MIME media type.
    pub media_type: String,
    /// Content size in bytes.
    pub size: u64,
    /// Content hash.
    pub content_hash: String,
    /// Creation time (UTC).
    pub created_at: Timestamp,
}

// --- Diagnostics (§11) -----------------------------------------------------

/// Diagnostic view (§11.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticDto {
    /// Diagnostic identifier.
    pub id: crate::common::DiagnosticId,
    /// Owning task, when known.
    pub task_id: Option<TaskId>,
    /// Related class, when known.
    pub class_id: Option<String>,
    /// Related method, when known.
    pub method_id: Option<String>,
    /// Producing stage.
    pub stage: String,
    /// Stable diagnostic code.
    pub code: String,
    /// Severity.
    pub severity: DiagnosticSeverity,
    /// Human-readable message.
    pub message: String,
}

/// Diagnostic aggregation (§11.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DiagnosticSummary {
    /// Error count.
    pub error_count: u64,
    /// Warning count.
    pub warning_count: u64,
    /// Info count.
    pub info_count: u64,
    /// Highest severity present.
    pub highest_severity: Option<DiagnosticSeverity>,
}

impl DiagnosticSummary {
    /// Folds one diagnostic into the summary.
    pub fn observe(&mut self, severity: DiagnosticSeverity) {
        match severity {
            DiagnosticSeverity::Error => self.error_count += 1,
            DiagnosticSeverity::Warning => self.warning_count += 1,
            DiagnosticSeverity::Info => self.info_count += 1,
        }
        let dominated = self
            .highest_severity
            .is_none_or(|current| severity.rank() > current.rank());
        if dominated {
            self.highest_severity = Some(severity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_source_classifies_kind_and_path() {
        let jar = InputSource::Archive(PathBuf::from("/x/app.jar"));
        assert_eq!(jar.kind(), InputSourceKind::JarArchive);
        assert_eq!(jar.path(), &PathBuf::from("/x/app.jar"));
        let zip = InputSource::Archive(PathBuf::from("/x/app.zip"));
        assert_eq!(zip.kind(), InputSourceKind::ZipArchive);
    }

    #[test]
    fn progress_percentage_only_from_real_counts() {
        assert_eq!(TaskProgress::default().percentage, None);
        let progress = TaskProgress::with_units(1, 4);
        assert_eq!(progress.percentage, Some(25.0));
        // A zero total never fabricates a percentage.
        assert_eq!(TaskProgress::with_units(0, 0).percentage, None);
    }

    #[test]
    fn diagnostic_summary_tracks_highest_severity() {
        let mut summary = DiagnosticSummary::default();
        summary.observe(DiagnosticSeverity::Info);
        summary.observe(DiagnosticSeverity::Error);
        summary.observe(DiagnosticSeverity::Warning);
        assert_eq!(summary.error_count, 1);
        assert_eq!(summary.warning_count, 1);
        assert_eq!(summary.info_count, 1);
        assert_eq!(summary.highest_severity, Some(DiagnosticSeverity::Error));
    }

    #[test]
    fn default_decompile_options_generate_everything() {
        let options = DecompileOptions::default();
        assert!(options.generate_source);
        assert!(options.generate_source_map);
        assert!(options.generate_quality_report);
    }
}
