//! Clap command tree and global options (JRX-M5-WF-109 §3, §5).
//!
//! The parser models only presentation: every command carries user arguments
//! and maps onto an Application Service call in `commands`. No business rule
//! and no engine type live here (§1.1).

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

/// Output presentation format. Agent Skill and scripts use `json` (§5.2);
/// `jsonl` adds the line-oriented event stream of §7.4 for long tasks
/// (M6-WF-04 contract freeze, JRX-TECH-014).
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    /// Human-readable text (default).
    Human,
    /// Stable machine-readable JSON (§14.2).
    Json,
    /// One JSON object per line (§7.4); stdout stays machine-parseable.
    Jsonl,
}

/// The `classveil` command-line application (§3.2).
#[derive(Debug, Parser)]
#[command(
    name = "classveil",
    about = "Java Reverse Engineering & Decompilation Workbench"
)]
pub struct Cli {
    /// Classveil data root directory (§5.1).
    #[arg(long, global = true)]
    pub home: Option<PathBuf>,
    /// Output format; defaults to `human` (§5.2).
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Human)]
    pub output: OutputFormat,
    /// Reduce non-essential output; never suppresses the business result (§14.4).
    #[arg(long, global = true)]
    pub quiet: bool,
    /// Disable ANSI colour in human output (§5.1).
    #[arg(long, global = true)]
    pub no_color: bool,
    /// Increase operational verbosity (§5.1).
    #[arg(long, global = true)]
    pub verbose: bool,
    /// Explicit configuration file path (§5.1).
    #[arg(long, global = true)]
    pub config: Option<PathBuf>,
    /// The command to run.
    #[command(subcommand)]
    pub command: Commands,
}

/// Top-level commands (JRX-TECH-014 §4.2/§4.3, frozen by M6-WF-04).
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Print build version information.
    Version,
    /// Initialize the local data environment (directories + schema, §4.2).
    Init,
    /// Report environment and startup health.
    Doctor,
    /// Manage projects.
    Project {
        #[command(subcommand)]
        command: ProjectCommand,
    },
    /// Import Java inputs (register + validate + scan, §4.3).
    Import {
        #[command(subcommand)]
        command: ImportCommand,
    },
    /// Inspect and validate inputs.
    Input {
        #[command(subcommand)]
        command: InputCommand,
    },
    /// Inspect a class file's structure (header, pool, members, §4.2).
    Inspect {
        /// Class/JAR/ZIP/directory path to inspect.
        path: PathBuf,
        /// Owning project id (inputs are always attributable, §4.2 revision).
        #[arg(long)]
        project: String,
    },
    /// Decompile a class, JAR or directory.
    Decompile {
        #[command(subcommand)]
        command: DecompileCommand,
    },
    /// Run static analysis under a named profile (§4.6).
    Analyze {
        #[command(subcommand)]
        command: AnalyzeCommand,
    },
    /// Query, cancel and retry tasks.
    Task {
        #[command(subcommand)]
        command: TaskCommand,
    },
    /// Query decompilation results.
    Result {
        #[command(subcommand)]
        command: ResultCommand,
    },
    /// Browse, export and verify artifacts.
    Artifact {
        #[command(subcommand)]
        command: ArtifactCommand,
    },
    /// Generate and export a combined quality/diagnostic report (§4.2).
    Report {
        /// Report the latest task of this project.
        #[arg(long)]
        project: Option<String>,
        /// Report this specific task (wins over `--project`).
        #[arg(long)]
        task: Option<String>,
        /// Materialize the published report artifact at this path.
        #[arg(long = "output-file")]
        output_file: Option<PathBuf>,
    },
    /// Query, count and export diagnostics.
    Diagnostic {
        #[command(subcommand)]
        command: DiagnosticCommand,
    },
    /// Inspect configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
}

/// `classveil import ...` (§4.3): registers and scans without decompiling.
#[derive(Debug, Subcommand)]
pub enum ImportCommand {
    /// Import a single `.class` file.
    Class(ImportArgs),
    /// Import a `.jar` / `.zip` archive.
    Jar(ImportArgs),
    /// Import a directory of class files.
    Directory(ImportArgs),
}

/// Shared import arguments.
#[derive(Debug, clap::Args)]
pub struct ImportArgs {
    /// Input path to register, validate and scan.
    pub path: PathBuf,
    /// Owning project id.
    #[arg(long)]
    pub project: String,
}

/// `classveil analyze ...` (§4.6). Profile names are a closed enum; analysis
/// capability strings are never passed through to the engine verbatim.
#[derive(Debug, Subcommand)]
pub enum AnalyzeCommand {
    /// Analyze a single `.class` file.
    Class(AnalyzeArgs),
    /// Analyze a `.jar` / `.zip` archive.
    Jar(AnalyzeArgs),
    /// Analyze a directory of class files.
    Directory(AnalyzeArgs),
}

/// Shared analyze arguments; map onto the pipeline option snapshot.
#[derive(Debug, clap::Args)]
pub struct AnalyzeArgs {
    /// Input path to analyze.
    pub path: PathBuf,
    /// Owning project id (required so the task is attributable).
    #[arg(long)]
    pub project: String,
    /// Analysis profile (closed set, §4.6).
    #[arg(long, value_enum, default_value_t = AnalysisProfile::Standard)]
    pub profile: AnalysisProfile,
    /// Upper bound, in seconds, to wait for the task before timing out.
    #[arg(long, default_value_t = 300)]
    pub timeout: u64,
}

/// Named analysis capability profiles (JRX-TECH-014 §4.6). Each maps to a
/// fixed pipeline option snapshot — never arbitrary strings to the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum AnalysisProfile {
    /// Structure + semantics only: no Java source, no source map.
    Quick,
    /// Full pipeline with source and quality report (default).
    Standard,
    /// Standard plus the bytecode-to-source map.
    Deep,
}

/// `classveil project ...` (§6).
#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Create a project.
    Create {
        #[arg(long)]
        name: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// List projects.
    List {
        #[arg(long, default_value_t = 50)]
        limit: u32,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    /// Show one project.
    Show { id: String },
    /// Delete a project; refuses without `--force` when non-interactive (§6.4).
    Delete {
        id: String,
        #[arg(long)]
        force: bool,
    },
}

/// `classveil input ...` (§7).
#[derive(Debug, Subcommand)]
pub enum InputCommand {
    /// Register, validate and scan an input, reporting structure and safety.
    Inspect {
        #[arg(long)]
        project: String,
        path: PathBuf,
    },
    /// Run input-layer safety and structure validation only.
    Validate {
        #[arg(long)]
        project: String,
        path: PathBuf,
    },
}

/// `classveil decompile ...` (§8).
#[derive(Debug, Subcommand)]
pub enum DecompileCommand {
    /// Decompile a single `.class` file.
    Class(DecompileArgs),
    /// Decompile a `.jar` archive.
    Jar(DecompileArgs),
    /// Decompile a directory of class files.
    Directory(DecompileArgs),
}

/// Shared decompile arguments (§8.4); map onto existing Pipeline options.
#[derive(Debug, clap::Args)]
pub struct DecompileArgs {
    /// Input path to decompile.
    pub path: PathBuf,
    /// Owning project id (required so the task is attributable).
    #[arg(long)]
    pub project: String,
    /// Directory to export generated sources into.
    #[arg(long)]
    pub output_dir: Option<PathBuf>,
    /// Target Java class-file version override.
    #[arg(long)]
    pub target_version: Option<u16>,
    /// Generate the quality report (default on).
    #[arg(long, default_value_t = true)]
    pub quality_report: bool,
    /// Fail with a dedicated exit code when any class is only partial (§15.2).
    #[arg(long)]
    pub require_complete: bool,
    /// Upper bound, in seconds, to wait for the task before timing out.
    #[arg(long, default_value_t = 300)]
    pub timeout: u64,
}

/// `classveil task ...` (§9).
#[derive(Debug, Subcommand)]
pub enum TaskCommand {
    /// List tasks of a project.
    List {
        #[arg(long)]
        project: String,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Show one task.
    Show { id: String },
    /// Request cancellation of a task (§9.3).
    Cancel { id: String },
    /// Retry a task by creating a new execution (§9.4).
    Retry { id: String },
}

/// `classveil result ...` (§10).
#[derive(Debug, Subcommand)]
pub enum ResultCommand {
    /// List the class summaries of a task result.
    List {
        #[arg(long)]
        task: String,
    },
    /// Show one result by id.
    Show { id: String },
    /// Inspect a task's structured result (WF-106) (§10.3).
    Inspect {
        #[arg(long)]
        task: String,
    },
}

/// `classveil artifact ...` (§11).
#[derive(Debug, Subcommand)]
pub enum ArtifactCommand {
    /// List artifacts of a task.
    List {
        #[arg(long)]
        task: String,
    },
    /// Show one artifact.
    Show { id: String },
    /// Export one artifact to a file (§11.3).
    ///
    /// The path flag is `--output-file`, not `--output`: the global `--output`
    /// selects the JSON/human presentation format (§5.1), so the export target
    /// needs a distinct name (§11.3 example uses `--output`, which collides).
    Export {
        id: String,
        #[arg(long = "output-file")]
        output_file: PathBuf,
    },
    /// Verify one artifact's integrity through the Artifact Service (§11.4).
    Verify { id: String },
}

/// `classveil diagnostic ...` (§12).
#[derive(Debug, Subcommand)]
pub enum DiagnosticCommand {
    /// List diagnostics for a task.
    List {
        #[arg(long)]
        task: String,
        #[arg(long)]
        severity: Option<String>,
        #[arg(long, default_value_t = 50)]
        limit: u32,
    },
    /// Show one diagnostic.
    Show { id: String },
    /// Count diagnostics for a task (§12.3).
    Count {
        #[arg(long)]
        task: String,
    },
    /// Export a diagnostic report as an artifact (§12.4).
    ///
    /// `--output-file` names the destination; the global `--output` selects the
    /// presentation format (§5.1), so the two must not share a name.
    Export {
        #[arg(long)]
        task: String,
        #[arg(long, default_value = "json")]
        format: String,
        #[arg(long = "output-file")]
        output_file: Option<PathBuf>,
    },
}

/// `classveil config ...` (§13).
#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Show the resolved configuration (§13.1).
    Show,
    /// Validate the configuration (§13.2).
    Validate,
    /// Show resolved platform paths (§13.3).
    Path,
}
