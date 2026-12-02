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
    /// Deliver the Agent Skill to an external agent's skill directory.
    Skill {
        #[command(subcommand)]
        command: SkillCommand,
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

/// `classveil skill ...` (JRX-TECH-015 §16.3). The Skill ships with the release;
/// this moves it into the directory an agent actually reads, so the user does not
/// have to know that `~/.claude/skills` and `~/.qoder/skills` are different paths.
#[derive(Debug, Subcommand)]
pub enum SkillCommand {
    /// Copy the skill into an agent's skill directory.
    Install(SkillInstallArgs),
    /// Report the agents this build knows and what each one already holds.
    List(SkillListArgs),
    /// Remove a skill copy that `install` wrote here.
    Uninstall(SkillTargetArgs),
}

/// The agents whose skill-directory layout this build maps (§16.3). It is a table
/// of layouts confirmed on a real installation, not an inference from a name: an
/// agent missing from it is still reachable, through `--dir <SKILLS ROOT>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Agent {
    /// Claude Code: `~/.claude/skills`, project `.claude/skills`.
    Claude,
    /// Qoder: `~/.qoder/skills`, project `.qoder/skills`.
    Qoder,
    /// Kiro: `~/.kiro/skills`, project `.kiro/skills`.
    Kiro,
    /// InAgent: `~/.inagent/skills`, project `.inagent/skills`.
    Inagent,
    /// Every mapped agent whose configuration directory already exists.
    Auto,
}

/// Which agent configuration the skill is written into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SkillScope {
    /// The user's own agent directory.
    User,
    /// The current project's agent directory.
    Project,
}

/// Shared target selection for `skill install` and `skill uninstall`.
#[derive(Debug, clap::Args)]
pub struct SkillTargetArgs {
    /// Agent to target; repeatable. `auto` expands to every detected agent.
    #[arg(long, short = 'a', value_enum, default_values = ["auto"])]
    pub agent: Vec<Agent>,
    /// Write into the user's (`user`) or the project's (`project`) agent directory.
    #[arg(long, value_enum, default_value_t = SkillScope::User)]
    pub scope: SkillScope,
    /// Use this skill root instead of the agent's own directory (§16.3: the path
    /// belongs to the agent, so an unmapped agent is named here).
    #[arg(long)]
    pub dir: Option<PathBuf>,
}

/// `classveil skill install ...` — target selection plus where the payload comes from.
#[derive(Debug, clap::Args)]
pub struct SkillInstallArgs {
    /// Where the skill goes.
    #[command(flatten)]
    pub target: SkillTargetArgs,
    /// Skill directory to read; by default the one shipped beside this binary.
    #[arg(long)]
    pub source: Option<PathBuf>,
    /// Replace files that differ from what this command installed, accepting that
    /// a newer release and a user edit look identical from here (§16.4).
    #[arg(long)]
    pub force: bool,
    /// Print the plan and write nothing.
    #[arg(long)]
    pub dry_run: bool,
}

/// `classveil skill list ...`.
#[derive(Debug, clap::Args)]
pub struct SkillListArgs {
    /// Restrict the report to these agents; repeatable.
    #[arg(long, short = 'a', value_enum, default_values = ["auto"])]
    pub agent: Vec<Agent>,
}

#[cfg(test)]
mod tests {
    use super::{Agent, Cli, Commands, DecompileCommand, SkillCommand, SkillScope};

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

    /// §16.3: the agent set is closed, `--agent` accumulates, and the default is
    /// the detection path rather than a guessed single agent.
    #[test]
    fn skill_targets_parse_as_a_closed_agent_set() {
        let cli = Cli::try_parse_from([
            "classveil",
            "skill",
            "install",
            "--agent",
            "claude",
            "--agent",
            "qoder",
            "--scope",
            "project",
            "--dir",
            "elsewhere",
            "--dry-run",
        ])
        .expect("`skill install` must parse");
        let Commands::Skill {
            command: SkillCommand::Install(args),
        } = &cli.command
        else {
            panic!("expected `skill install`");
        };
        assert_eq!(args.target.agent, vec![Agent::Claude, Agent::Qoder]);
        assert_eq!(args.target.scope, SkillScope::Project);
        assert_eq!(
            args.target.dir.as_deref(),
            Some(std::path::Path::new("elsewhere"))
        );
        assert!(args.dry_run);
        assert!(!args.force);
        assert!(args.source.is_none());

        let plain = Cli::try_parse_from(["classveil", "skill", "list"]).expect("`skill list`");
        let Commands::Skill {
            command: SkillCommand::List(list),
        } = &plain.command
        else {
            panic!("expected `skill list`");
        };
        assert_eq!(list.agent, vec![Agent::Auto], "the default detects");

        // An unmapped agent is rejected by the parser (exit 2) instead of being
        // silently treated as `--dir .`, which would write somewhere arbitrary.
        assert!(
            Cli::try_parse_from(["classveil", "skill", "install", "--agent", "cursor"]).is_err()
        );
        assert!(
            Cli::try_parse_from(["classveil", "skill", "install", "--scope", "system"]).is_err()
        );
    }
}
