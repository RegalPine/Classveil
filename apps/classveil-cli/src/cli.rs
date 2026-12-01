//! Clap command tree and global options (JRX-TECH-014 §3, §5).
//!
//! The parser models only presentation: every command maps onto an Application
//! call in `commands`. No business rule and no engine type live here (§1.1).
//!
//! The surface is what a decompiler needs and nothing more: point it at a
//! class/JAR/directory, get Java back. The project/input/task/result/artifact
//! vocabulary the Application layer also offers is deliberately absent — a
//! one-shot run has no persisted state for those concepts to name, and asking a
//! user to create a project before reading one class file puts the machinery
//! ahead of the result (§4.2 revision).

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};

/// Output presentation format. Agent Skill and scripts use `json` (§5.2);
/// `jsonl` adds the line-oriented event stream of §7.4.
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
    about = "Java decompiler — point it at a class, JAR or directory"
)]
pub struct Cli {
    /// Data root for `config` and `doctor`, which report the environment and the
    /// resolved configuration; the decompilation commands never read or write it (§5.1).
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

/// Top-level commands (§4.2/§4.3).
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Print build version information.
    Version,
    /// Report environment and startup health.
    Doctor,
    /// Inspect a class file's structure (header, pool, members, §4.2).
    Inspect {
        /// Class/JAR/ZIP/directory path to inspect.
        path: PathBuf,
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
    /// Inspect configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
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
    /// Analysis profile (closed set, §4.6).
    #[arg(long, value_enum, default_value_t = AnalysisProfile::Standard)]
    pub profile: AnalysisProfile,
    /// Upper bound, in seconds, to wait for the run before timing out.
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
    /// Directory to write the generated sources into, one folder per package.
    /// Without it the run still reports every unit, but writes nothing.
    #[arg(short = 'o', long)]
    pub output_dir: Option<PathBuf>,
    /// Target Java class-file version override.
    #[arg(long)]
    pub target_version: Option<u16>,
    /// Generate the quality report (default on).
    ///
    /// The published contract (§8.4) types this as `--quality-report BOOL`, so the
    /// flag takes a value: a presence-only switch pinned to `true` could never
    /// express the negative case and made the option decorative.
    #[arg(
        long,
        value_name = "BOOL",
        action = clap::ArgAction::Set,
        num_args = 0..=1,
        default_value_t = true,
        default_missing_value = "true"
    )]
    pub quality_report: bool,
    /// Fail with a dedicated exit code when any class is only partial (§15.2).
    #[arg(long)]
    pub require_complete: bool,
    /// Upper bound, in seconds, to wait for the run before timing out.
    #[arg(long, default_value_t = 300)]
    pub timeout: u64,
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

#[cfg(test)]
mod tests {
    use super::{Cli, Commands, DecompileCommand};

    use clap::Parser;

    /// The `quality_report` value of a parsed `decompile class` command.
    fn parsed_quality_report(argv: &[&str]) -> bool {
        let cli = Cli::try_parse_from(std::iter::once("classveil").chain(argv.iter().copied()))
            .unwrap_or_else(|e| panic!("{argv:?} rejected: {e}"));
        let Commands::Decompile {
            command: DecompileCommand::Class(args),
        } = cli.command
        else {
            panic!("expected `decompile class`, got {:?}", cli.command);
        };
        args.quality_report
    }

    #[test]
    fn quality_report_is_a_value_option_not_a_pinned_switch() {
        // §8.4 types it as `--quality-report BOOL`, so the negative case has to be
        // reachable; a switch pinned to true made the documented option inert.
        assert!(parsed_quality_report(&["decompile", "class", "a.class"]));
        assert!(parsed_quality_report(&[
            "decompile",
            "class",
            "a.class",
            "--quality-report"
        ]));
        assert!(!parsed_quality_report(&[
            "decompile",
            "class",
            "a.class",
            "--quality-report",
            "false"
        ]));
        assert!(!parsed_quality_report(&[
            "decompile",
            "class",
            "a.class",
            "--quality-report=false"
        ]));
    }

    #[test]
    fn a_rejected_quality_report_value_is_a_parse_error() {
        // Never guess a boolean: `maybe` has to fail rather than read as false.
        assert!(
            Cli::try_parse_from([
                "classveil",
                "decompile",
                "class",
                "a.class",
                "--quality-report",
                "maybe"
            ])
            .is_err()
        );
    }
}
