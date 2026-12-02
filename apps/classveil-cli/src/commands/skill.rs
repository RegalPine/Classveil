//! `classveil skill ...` — deliver the Agent Skill to the directory an agent
//! actually reads (JRX-TECH-015 §16.3, §16.4).
//!
//! Two rules shape this module. §16.3 says the skill directory belongs to the
//! target agent and that Classveil must not assume every agent uses the same
//! loading path, so what follows is a table of layouts confirmed against real
//! installations, an `auto` mode that detects them, and `--dir` for every agent
//! the table does not name. §16.4 says an update must not overwrite user content,
//! which is why an install records a marker: the file set it wrote and the digest
//! of each one. That record is what lets a differing file be *classified* — a
//! stale copy of ours, or somebody's edit — instead of guessed at.
//!
//! Nothing here opens the Classveil data root. The command moves files between two
//! directories the user named, so it runs without a composition root and keeps
//! working on a machine where the application's own paths are unwritable.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::HandlerResult;
use crate::cli::{
    Agent, SkillCommand, SkillInstallArgs, SkillListArgs, SkillScope, SkillTargetArgs,
};
use crate::error::{CliError, exit};
use crate::output::{CommandOutput, to_data};

/// The published Skill directory name (§16.1).
const SKILL_NAME: &str = "classveil-java-analysis";

/// Provenance file written inside an installed copy; it is what §16.4 is enforced
/// with, and it is never part of the payload inventory.
const MARKER: &str = ".classveil-install.json";

/// Payload-location override for a packager that installs the skill somewhere the
/// table below does not describe.
const SOURCE_ENV: &str = "CLASSVEIL_SKILL_DIR";

/// How far up from the binary or the working directory the payload is looked for.
/// Four levels covers `<root>/bin/classveil`, a repository's `target/debug/` and an
/// unpacked archive, without walking an entire drive.
const ANCESTORS: usize = 4;

/// How deep a payload directory may nest. The published tree is two levels deep
/// (§16.1); the bound is against a `--source` that points at something cyclic.
const MAX_DEPTH: usize = 8;

/// One agent's directory convention, as confirmed on an installation of that agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// The `--agent` value that selects it.
    agent: Agent,
    /// The name reported in output.
    name: &'static str,
    /// The agent's configuration directory, relative to `$HOME` or to the project.
    config_dir: &'static str,
    /// The skill root inside that configuration directory.
    skills_dir: &'static str,
}

/// The mapped layouts. Every entry was read off a machine that runs the agent in
/// question; an agent not listed here is not unsupported, it is unmapped, and
/// `--dir` reaches it (§16.3).
const LAYOUTS: [Layout; 4] = [
    Layout {
        agent: Agent::Claude,
        name: "claude",
        config_dir: ".claude",
        skills_dir: "skills",
    },
    Layout {
        agent: Agent::Qoder,
        name: "qoder",
        config_dir: ".qoder",
        skills_dir: "skills",
    },
    Layout {
        agent: Agent::Kiro,
        name: "kiro",
        config_dir: ".kiro",
        skills_dir: "skills",
    },
    Layout {
        agent: Agent::Inagent,
        name: "inagent",
        config_dir: ".inagent",
        skills_dir: "skills",
    },
];

impl Layout {
    /// Whether this agent's configuration directory exists under `home`.
    fn configured(&self, home: &Path) -> bool {
        home.join(self.config_dir).is_dir()
    }

    /// The skill root for a scope (`--dir` is handled by [`Target::resolve`], which
    /// overrides this).
    fn skills_root(&self, scope: SkillScope, home: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
        let base = match scope {
            SkillScope::User => home?.join(self.config_dir),
            SkillScope::Project => cwd.join(self.config_dir),
        };
        Some(base.join(self.skills_dir))
    }
}

/// One resolved destination: a labelled skill directory derived from the agent
/// table or from `--dir`.
#[derive(Debug)]
struct Target {
    /// The agent name, or `custom` when `--dir` named the root.
    label: String,
    /// `<skills root>/<classveil-java-analysis>`.
    dest: PathBuf,
    /// `user` | `project` | `dir`, reported verbatim.
    scope: &'static str,
}

impl Target {
    /// Turns the argument triple into concrete destinations.
    ///
    /// `--dir` collapses the selection to one target: several agents writing the
    /// same directory would be a race against ourselves, and the flag exists to
    /// name an unmapped agent, not to fan out.
    fn resolve(
        args: &SkillTargetArgs,
        home: Option<&Path>,
        cwd: &Path,
    ) -> Result<Vec<Target>, CliError> {
        if let Some(dir) = &args.dir {
            let label = match args.agent.as_slice() {
                [one] if *one != Agent::Auto => agent_name(*one),
                _ => "custom",
            };
            return Ok(vec![Target {
                label: label.to_string(),
                dest: dir.join(SKILL_NAME),
                scope: "dir",
            }]);
        }
        let selected = select(&args.agent, home);
        let scope = match args.scope {
            SkillScope::User => "user",
            SkillScope::Project => "project",
        };
        let resolved: Vec<Target> = selected
            .into_iter()
            .flat_map(|layout| {
                Some(Target {
                    label: layout.name.to_string(),
                    dest: layout.skills_root(args.scope, home, cwd)?.join(SKILL_NAME),
                    scope,
                })
            })
            .collect();
        // An explicit agent whose root cannot even be derived — `--scope user` with
        // no home — leaves nothing to write, and answering "success, 0 targets"
        // would be the worst kind of quiet.
        if resolved.is_empty() {
            return Err(no_target(&args.agent, home));
        }
        Ok(resolved)
    }
}

/// The request named no destination: same message from both ways of getting there.
fn no_target(agents: &[Agent], home: Option<&Path>) -> CliError {
    CliError::new(
        "CV-CLI-SKL-004",
        format!(
            "no skill target: {} (use `--agent <name>` for one agent, or `--dir <SKILLS ROOT>` \
             for an agent this build does not map)",
            selection_reason(agents, home)
        ),
        exit::INVALID_ARGS,
    )
}

/// The layouts a request selects; `auto` means "whichever of the table is present".
/// An explicit agent is honoured even when its directory is absent, because
/// installing the skill is how that directory gets created.
fn select(agents: &[Agent], home: Option<&Path>) -> Vec<Layout> {
    let mut chosen: Vec<Layout> = Vec::new();
    for agent in agents {
        let candidates: Vec<Layout> = if *agent == Agent::Auto {
            LAYOUTS
                .into_iter()
                .filter(|layout| home.is_some_and(|home| layout.configured(home)))
                .collect()
        } else {
            LAYOUTS
                .into_iter()
                .filter(|layout| layout.agent == *agent)
                .collect()
        };
        for layout in candidates {
            if !chosen.contains(&layout) {
                chosen.push(layout);
            }
        }
    }
    chosen
}

/// The `--agent` name as it appears in output (`inagent`, not `Inagent`).
fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Auto => "auto",
        other => LAYOUTS
            .into_iter()
            .find(|layout| layout.agent == other)
            .map_or("custom", |layout| layout.name),
    }
}

/// Why nothing was selected, stated as the condition rather than as an internal
/// variable name.
fn selection_reason(agents: &[Agent], home: Option<&Path>) -> String {
    if home.is_none() {
        return "no home directory could be resolved".to_string();
    }
    if agents.contains(&Agent::Auto) {
        return format!(
            "none of {} is installed here",
            LAYOUTS.map(|layout| layout.name).join(", ")
        );
    }
    "the requested agent has no layout".to_string()
}

/// One target's outcome, as it appears in the envelope `data.targets[]`.
#[derive(Debug, Clone, Serialize)]
struct Report {
    agent: String,
    scope: &'static str,
    dir: String,
    /// installed | updated | unchanged | conflict | would_install | would_update |
    /// would_conflict | removed | partly_removed | absent | refused | failed
    status: String,
    /// Payload files this command moved into place, or removed on uninstall.
    written: usize,
    /// Payload files already byte-identical, so untouched.
    unchanged: usize,
    /// Files this command installed that the payload no longer ships, deleted.
    retired: usize,
    /// Payload files left untouched because the user owns them (§16.4), and on
    /// uninstall the installed files that could not be removed for the same reason.
    kept: usize,
    /// Files whose content differed and were overwritten because `--force` said so.
    /// Counted separately from `written` so an override is never invisible (§16.4).
    replaced: usize,
    detail: Option<String>,
}

impl Report {
    fn new(target: &Target) -> Self {
        Self {
            agent: target.label.clone(),
            scope: target.scope,
            dir: target.dest.display().to_string(),
            status: String::new(),
            written: 0,
            unchanged: 0,
            retired: 0,
            kept: 0,
            replaced: 0,
            detail: None,
        }
    }
}

/// The payload plus the ambient paths one skill operation runs against.
struct Delivery {
    /// The skill directory to read, when it could be found.
    source: Option<PathBuf>,
    /// Where the search looked, so a failure can name directories instead of internals.
    tried: Vec<PathBuf>,
    home: Option<PathBuf>,
    cwd: PathBuf,
    cli_version: String,
    now: i64,
}

impl Delivery {
    /// Collects the environment once so every target sees the same payload and the
    /// same clock. A missing payload is not an error here: `list` reports it.
    fn capture(explicit: Option<&Path>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let exe = std::env::current_exe().ok();
        let (source, tried) = locate(explicit, exe.as_deref(), &cwd);
        Self {
            source,
            tried,
            home: home_dir(),
            cwd,
            cli_version: crate::build_info().product_version,
            now: classveil_application::common::Timestamp::now().as_unix_millis(),
        }
    }

    /// The payload root, or the failure that says where it looked.
    fn payload(&self) -> Result<&Path, CliError> {
        self.source.as_deref().ok_or_else(|| {
            CliError::new(
                "CV-CLI-SKL-001",
                format!(
                    "the {SKILL_NAME} payload was not found; looked in: {} — pass --source <DIR> or \
                     install the skill package",
                    self.tried
                        .iter()
                        .map(|path| path.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                exit::INPUT,
            )
        })
    }

    /// The version the payload's frontmatter declares (§14.1), when the payload was
    /// found and says so.
    fn payload_version(&self) -> Option<String> {
        self.source.as_ref().and_then(|root| skill_version(root))
    }

    /// Summarises the payload for the envelope: path, declared version, size.
    fn payload_json(&self) -> serde_json::Value {
        match &self.source {
            Some(root) => {
                let files = inventory(root).unwrap_or_default();
                let bytes = files
                    .iter()
                    .filter_map(|rel| fs::metadata(root.join(rel)).ok())
                    .map(|meta| meta.len())
                    .sum::<u64>();
                json!({
                    "found": true,
                    "path": root.display().to_string(),
                    "skill_version": self.payload_version(),
                    "files": files.len(),
                    "bytes": bytes,
                })
            }
            None => json!({
                "found": false,
                "path": null,
                "looked_in": self.tried.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
            }),
        }
    }
}

/// The user's home directory. `std` has no concept of one and the CLI is not wired
/// to the platform crate (JRX-TECH-014 §2), so the conventions that cover the
/// supported systems are read directly. An unresolvable home is not an error: `auto`
/// then detects nothing, while `--scope project` and `--dir` still work.
fn home_dir() -> Option<PathBuf> {
    for var in ["HOME", "USERPROFILE"] {
        if let Some(value) = std::env::var_os(var) {
            let path = PathBuf::from(value);
            if !path.as_os_str().is_empty() {
                return Some(path);
            }
        }
    }
    match (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH")) {
        (Some(drive), Some(path)) => Some(PathBuf::from(drive).join(path)),
        _ => None,
    }
}

/// Routes a `skill` subcommand (JRX-TECH-015 §16.3).
pub fn dispatch(command: &SkillCommand) -> HandlerResult {
    match command {
        SkillCommand::Install(args) => install(args),
        SkillCommand::List(args) => list(args),
        SkillCommand::Uninstall(args) => uninstall(args),
    }
}

/// `classveil skill install` — copy the payload into each selected agent directory.
fn install(args: &SkillInstallArgs) -> HandlerResult {
    let delivery = Delivery::capture(args.source.as_deref());
    let targets = Target::resolve(&args.target, delivery.home.as_deref(), &delivery.cwd)?;
    // Resolved before any write: a payload that cannot be read must not leave a
    // half-populated agent directory behind.
    let source = delivery.payload()?;
    let payload = inventory(source)?;

    let mut reports = Vec::new();
    for target in &targets {
        reports.push(install_one(
            source,
            &payload,
            target,
            args.force,
            args.dry_run,
            &delivery,
        ));
    }
    let outcome = outcome_of(&reports);
    let data = json!({
        "skill": SKILL_NAME,
        "dry_run": args.dry_run,
        "source": delivery.payload_json(),
        "targets": to_data(&reports),
    });
    let human = render("install", delivery.payload_version().as_deref(), &reports);
    match outcome {
        Outcome::Done if reports.iter().all(|r| good(&r.status)) => {
            Ok(CommandOutput::success(data, human))
        }
        Outcome::Done => Ok(CommandOutput::partial(data, human, exit::GENERAL)),
        Outcome::AllFailed => Err(last_error(&reports)),
    }
}

/// Whether a status means the caller got what it asked for.
fn good(status: &str) -> bool {
    matches!(
        status,
        "installed"
            | "updated"
            | "unchanged"
            | "would_install"
            | "would_update"
            | "removed"
            | "partly_removed"
            | "absent"
    )
}

/// How a set of per-target reports adds up. A conflict on one agent while another
/// installed cleanly is a partial answer, not a failure: the envelope has to say
/// which, and §15.1 keeps the exit code honest about it.
enum Outcome {
    Done,
    AllFailed,
}

fn outcome_of(reports: &[Report]) -> Outcome {
    if reports.iter().all(|report| !good(&report.status)) {
        Outcome::AllFailed
    } else {
        Outcome::Done
    }
}

/// Turns the failing reports back into the structured error the last one came from.
/// The status carries the classification, so the wording of a detail line can never
/// move an error to a different code by accident.
fn last_error(reports: &[Report]) -> CliError {
    for report in reports.iter().rev() {
        if good(&report.status) {
            continue;
        }
        let detail = report
            .detail
            .clone()
            .unwrap_or_else(|| format!("{} left {} unwritten", report.status, report.dir));
        return failing(&report.status, &detail);
    }
    CliError::new(
        "CV-CLI-SKL-002",
        "no skill target was written".to_string(),
        exit::STORAGE,
    )
}

/// The code and exit status a failing target's status implies (§16.4, error-codes).
fn failing(status: &str, detail: &str) -> CliError {
    if status.contains("conflict") || status == "refused" {
        CliError::new("CV-CLI-SKL-003", detail.to_string(), exit::GENERAL)
    } else if detail.starts_with("no skill payload") {
        CliError::new("CV-CLI-SKL-001", detail.to_string(), exit::INPUT)
    } else {
        CliError::new("CV-CLI-SKL-002", detail.to_string(), exit::STORAGE)
    }
}

/// Installs into one directory. The plan is built completely before anything is
/// written, so a conflict means nothing changed rather than that half a skill
/// landed.
fn install_one(
    source: &Path,
    payload: &[String],
    target: &Target,
    force: bool,
    dry_run: bool,
    delivery: &Delivery,
) -> Report {
    let mut report = Report::new(target);
    let marker = Marker::read(&target.dest);
    let existed = target.dest.is_dir();

    let mut planned: Vec<String> = Vec::new();
    let mut overridden: Vec<String> = Vec::new();
    let mut written_files: Vec<InstalledFile> = Vec::new();
    let mut conflicts: Vec<String> = Vec::new();
    for rel in payload {
        let from = source.join(rel);
        let Some((hash, size)) = digest(&from) else {
            report.status = "failed".to_string();
            report.detail = Some(format!("no skill payload: cannot read {}", from.display()));
            return report;
        };
        written_files.push(InstalledFile {
            path: rel.clone(),
            sha256: hash.clone(),
            size,
        });
        match digest(&target.dest.join(rel)) {
            // Absent, so it is ours to create.
            None => planned.push(rel.clone()),
            // Byte-identical to the payload: nothing to do, and touching it would
            // only churn the file's timestamp.
            Some((current, _)) if current == hash => report.unchanged += 1,
            // Differs. If the copy there is the one this command wrote, it is a
            // stale release file and updating it is the whole point. If it is not,
            // the content belongs to the user and only `--force` moves it (§16.4).
            Some((current, _)) => {
                if marker.as_ref().is_some_and(|m| m.holds(rel, &current)) {
                    planned.push(rel.clone());
                } else if force {
                    planned.push(rel.clone());
                    overridden.push(rel.clone());
                } else {
                    conflicts.push(rel.clone());
                }
            }
        }
    }

    // Files this command installed that the payload no longer ships: retired, and
    // only when they are still the bytes we wrote.
    let retired: Vec<String> = marker
        .iter()
        .flat_map(|marker| marker.files.iter())
        .filter(|file| !payload.iter().any(|rel| rel == &file.path))
        .filter(|file| {
            digest(&target.dest.join(&file.path)).is_some_and(|(now, _)| now == file.sha256)
        })
        .map(|file| file.path.clone())
        .collect();
    report.retired = retired.len();
    report.kept = conflicts.len();
    report.replaced = overridden.len();

    if !conflicts.is_empty() {
        report.status = if dry_run {
            "would_conflict"
        } else {
            "conflict"
        }
        .to_string();
        report.detail = Some(format!(
            "conflict: {} file(s) differ from the copy this command installed and are not being \
             overwritten ({}) — re-run with --force to replace them (§16.4)",
            conflicts.len(),
            conflicts
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
        return report;
    }

    if dry_run {
        report.written = planned.len();
        report.status = plan_status(existed, planned.is_empty());
        return report;
    }

    for rel in &planned {
        let from = source.join(rel);
        let to = target.dest.join(rel);
        if let Err(error) = copy(&from, &to) {
            report.status = "failed".to_string();
            report.written = planned
                .iter()
                .position(|pending| pending == rel)
                .unwrap_or(0);
            report.detail = Some(format!(
                "cannot write {}: {error} — {} of {} files were written before it failed",
                to.display(),
                report.written,
                planned.len()
            ));
            return report;
        }
    }
    for rel in &retired {
        let _ = fs::remove_file(target.dest.join(rel));
    }
    report.written = planned.len();
    if planned.is_empty() && retired.is_empty() && existed {
        report.status = "unchanged".to_string();
        return report;
    }
    let record = Marker {
        schema_version: "1".to_string(),
        skill: SKILL_NAME.to_string(),
        skill_version: skill_version(source),
        cli_version: delivery.cli_version.clone(),
        installed_at_unix_ms: delivery.now,
        source: source.display().to_string(),
        files: written_files,
    };
    match record.write(&target.dest) {
        Ok(()) => report.status = status(existed, planned.is_empty()),
        Err(error) => {
            report.status = "failed".to_string();
            report.detail = Some(format!(
                "cannot record provenance: the copy is in place but {MARKER} could not be \
                 written: {error}"
            ));
        }
    }
    report
}

/// The status a real write earns.
fn status(existed: bool, nothing_written: bool) -> String {
    if nothing_written && existed {
        "unchanged".to_string()
    } else if existed {
        "updated".to_string()
    } else {
        "installed".to_string()
    }
}

/// The status a `--dry-run` earns: the same distinction, in the conditional tense.
fn plan_status(existed: bool, nothing_written: bool) -> String {
    if nothing_written && existed {
        "unchanged".to_string()
    } else if existed {
        "would_update".to_string()
    } else {
        "would_install".to_string()
    }
}

/// Copies one payload file, creating its parent directory. Directories are made per
/// file rather than pre-walked so the tree mirrors what actually shipped.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(from, to).map(|_| ())
}

/// `classveil skill list` — the payload, and what each mapped agent's directory
/// already holds. Nothing is created: this runs on a machine where no agent is
/// installed and answers anyway.
fn list(args: &SkillListArgs) -> HandlerResult {
    let delivery = Delivery::capture(None);
    let showing: Vec<Layout> = if args.agent.iter().all(|agent| *agent == Agent::Auto) {
        LAYOUTS.into_iter().collect()
    } else {
        select(&args.agent, delivery.home.as_deref())
    };
    let home = delivery.home.as_deref();
    let agents: Vec<serde_json::Value> = showing
        .iter()
        .map(|layout| {
            let user = layout.skills_root(SkillScope::User, home, &delivery.cwd);
            let project = layout.skills_root(SkillScope::Project, home, &delivery.cwd);
            json!({
                "agent": layout.name,
                "detected": home.is_some_and(|home| layout.configured(home)),
                "user_dir": user.as_ref().map(|path| path.display().to_string()),
                "project_dir": project.as_ref().map(|path| path.display().to_string()),
                "user_installed": user
                    .as_ref()
                    .map(|dir| installed_json(&dir.join(SKILL_NAME))),
                "project_installed": project
                    .as_ref()
                    .map(|dir| installed_json(&dir.join(SKILL_NAME))),
            })
        })
        .collect();

    let data = json!({
        "skill": SKILL_NAME,
        "source": delivery.payload_json(),
        "agents": agents,
        "unmapped": "pass --dir <SKILLS ROOT> for an agent this build does not map (§16.3)",
    });
    let mut human = format!(
        "Skill payload: {}\n",
        delivery
            .source
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "not found (pass --source)".to_string())
    );
    for entry in &agents {
        human.push_str(&format!(
            "  {:<8} detected {:<5} user {}\n",
            entry["agent"].as_str().unwrap_or_default(),
            entry["detected"].as_bool().unwrap_or(false),
            entry["user_dir"].as_str().unwrap_or("-"),
        ));
    }
    Ok(CommandOutput::success(data, human.trim_end().to_string()))
}

/// The installed state of one skill directory, as `list` reports it.
fn installed_json(dest: &Path) -> serde_json::Value {
    match Marker::read(dest) {
        Some(marker) => json!({
            "installed": true,
            "skill_version": marker.skill_version,
            "cli_version": marker.cli_version,
            "files": marker.files.len(),
            "installed_at_unix_ms": marker.installed_at_unix_ms,
        }),
        None => json!({
            "installed": dest.join("SKILL.md").is_file(),
            "managed": false,
        }),
    }
}

/// `classveil skill uninstall` — remove exactly what `install` wrote.
///
/// Without a marker there is nothing to trust, and deleting a directory this
/// command cannot prove it filled is the kind of destructive guess §16.4 exists to
/// prevent, so `refused` is the answer even with `--force` absent or present.
fn uninstall(args: &SkillTargetArgs) -> HandlerResult {
    let delivery = Delivery::capture(None);
    let targets = Target::resolve(args, delivery.home.as_deref(), &delivery.cwd)?;
    let mut reports = Vec::new();
    for target in &targets {
        reports.push(uninstall_one(target));
    }
    let data = json!({
        "skill": SKILL_NAME,
        "targets": to_data(&reports),
    });
    let human = render("uninstall", None, &reports);
    match outcome_of(&reports) {
        Outcome::Done if reports.iter().all(|r| good(&r.status)) => {
            Ok(CommandOutput::success(data, human))
        }
        Outcome::Done => Ok(CommandOutput::partial(data, human, exit::GENERAL)),
        Outcome::AllFailed => Err(last_error(&reports)),
    }
}

fn uninstall_one(target: &Target) -> Report {
    let mut report = Report::new(target);
    let Some(marker) = Marker::read(&target.dest) else {
        report.status = if target.dest.join("SKILL.md").is_file() {
            "refused"
        } else {
            "absent"
        }
        .to_string();
        if report.status == "refused" {
            report.detail = Some(format!(
                "conflict: {} was not written by this command, so nothing was removed — delete it \
                 by hand if that is what you want",
                target.dest.display()
            ));
        }
        return report;
    };
    for file in &marker.files {
        let path = target.dest.join(&file.path);
        // Only our own bytes get deleted; an edited file stays and is counted.
        if digest(&path).is_some_and(|(now, _)| now == file.sha256) {
            match fs::remove_file(&path) {
                Ok(()) => report.written += 1,
                Err(_) => report.kept += 1,
            }
        } else {
            report.kept += 1;
        }
    }
    let _ = fs::remove_file(target.dest.join(MARKER));
    // Empty directories go with the files that filled them. Anything still holding
    // a file — the user's own, or one this command was not allowed to remove —
    // keeps its parents alive (§16.4).
    prune_empty_dirs(&target.dest);
    let survived = target.dest.exists();
    let leftovers = if survived {
        dir_names(&target.dest)
    } else {
        Vec::new()
    };
    report.status = if report.kept == 0 && !survived {
        "removed"
    } else {
        "partly_removed"
    }
    .to_string();
    if report.kept > 0 || survived {
        let mut parts = Vec::new();
        if report.kept > 0 {
            parts.push(format!(
                "{} installed file(s) were kept because they no longer match what was written",
                report.kept
            ));
        }
        if survived {
            parts.push(format!(
                "{} still holds {}",
                target.dest.display(),
                leftovers.join(", ")
            ));
        }
        report.detail = Some(format!("{} (§16.4)", parts.join("; ")));
    }
    report
}

/// Removes every directory under `dir` that ends up empty, deepest first, including
/// `dir` itself. `remove_dir` only succeeds on an empty directory, which is what
/// makes this safe to run unconditionally over a managed skill directory.
fn prune_empty_dirs(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            prune_empty_dirs(&entry.path());
        }
    }
    let _ = fs::remove_dir(dir);
}

/// The names inside a directory, sorted, or nothing when it cannot be read. This is
/// how an uninstall decides whether a managed directory is empty enough to remove,
/// and what it has to report when it is not.
fn dir_names(dir: &Path) -> Vec<String> {
    let mut names = fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// The shared human rendering: one header, one line per target. `version` is the
/// payload's declared version, which belongs to an install and to nothing else.
fn render(verb: &str, version: Option<&str>, reports: &[Report]) -> String {
    let mut out = format!(
        "Skill {verb}: {SKILL_NAME}{}\n",
        version
            .map(|version| format!(" {version}"))
            .unwrap_or_default()
    );
    for report in reports {
        out.push_str(&format!(
            "  {:<8} {:<8} {:<52} {} {}\n",
            report.agent,
            report.scope,
            report.dir,
            report.status,
            counts(report)
        ));
        if let Some(detail) = &report.detail {
            out.push_str(&format!("           {detail}\n"));
        }
    }
    out.trim_end().to_string()
}

fn counts(report: &Report) -> String {
    let mut parts = Vec::new();
    if report.written > 0 {
        // The same counter carries both directions of the move, so the reader is
        // told which one happened.
        let noun = if report.status.contains("removed") {
            "removed"
        } else {
            "written"
        };
        parts.push(format!("{} {}", report.written, noun));
    }
    if report.replaced > 0 {
        parts.push(format!("{} replaced", report.replaced));
    }
    if report.unchanged > 0 {
        parts.push(format!("{} unchanged", report.unchanged));
    }
    if report.retired > 0 {
        parts.push(format!("{} retired", report.retired));
    }
    if report.kept > 0 {
        parts.push(format!("{} kept", report.kept));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("({})", parts.join(", "))
    }
}

// ---------------------------------------------------------------------------
// Payload discovery and inventory
// ---------------------------------------------------------------------------

/// Finds the skill payload.
///
/// Order is explicit request, then the environment override, then the layout a
/// release installs (the binary lives in `<root>/bin`, the payload in
/// `<root>/skills`), then the filesystem-hierarchy layout a package manager
/// installs (`$prefix/bin` beside `$prefix/share/classveil/skills`), then a
/// repository checkout. Every candidate is tried both as the skill directory
/// itself and as its parent, so a `--source` that points at `skills/` works as
/// well as one that points at `skills/classveil-java-analysis`.
fn locate(
    explicit: Option<&Path>,
    exe: Option<&Path>,
    cwd: &Path,
) -> (Option<PathBuf>, Vec<PathBuf>) {
    // An explicit `--source` is an instruction, not a hint. If it holds no payload
    // the command has to say so; silently falling back to whatever else is on the
    // machine would install a skill the user did not point at.
    if let Some(path) = explicit {
        return match pick(path) {
            Some(found) => (Some(found), Vec::new()),
            None => (None, vec![path.join(SKILL_NAME), path.to_path_buf()]),
        };
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os(SOURCE_ENV) {
        roots.push(PathBuf::from(path));
    }
    if let Some(path) = exe {
        for ancestor in path.ancestors().take(ANCESTORS + 1) {
            roots.push(ancestor.join("skills"));
            roots.push(ancestor.to_path_buf());
        }
        // The merged package installs the binary into `$prefix/bin` and its
        // read-only data into `$prefix/share`, which no ancestor rule above
        // reaches. `current_exe()` resolves symlinks, so a `/usr/bin` entry still
        // reports the prefix it was really installed under.
        for prefix in prefixes_of(path) {
            roots.push(prefix.join("share").join("classveil").join("skills"));
        }
    }
    #[cfg(unix)]
    for prefix in ["/usr/local", "/usr"] {
        roots.push(
            PathBuf::from(prefix)
                .join("share")
                .join("classveil")
                .join("skills"),
        );
    }
    for ancestor in cwd.ancestors().take(ANCESTORS + 1) {
        roots.push(ancestor.join("skills"));
        roots.push(ancestor.to_path_buf());
    }
    for root in &roots {
        if let Some(found) = pick(root) {
            return (Some(found), Vec::new());
        }
    }
    (None, dedup(roots))
}

/// The installation prefixes one binary sits under: `$prefix/bin/<name>` is the
/// convention, so a prefix is whatever directory owns a `bin` component of the path.
fn prefixes_of(exe: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut chain = exe.parent();
    while let Some(dir) = chain {
        if dir.file_name().is_some_and(|name| name == "bin")
            && let Some(prefix) = dir.parent()
        {
            found.push(prefix.to_path_buf());
        }
        chain = dir.parent();
    }
    found
}

/// One candidate root as a payload: either the skill directory itself or the
/// directory that contains it, so `--source skills` and
/// `--source skills/classveil-java-analysis` both work.
fn pick(root: &Path) -> Option<PathBuf> {
    let nested = root.join(SKILL_NAME);
    if has_payload(&nested) {
        Some(nested)
    } else if has_payload(root) {
        Some(root.to_path_buf())
    } else {
        None
    }
}

/// Whether a directory is a readable skill payload (§16.1: `SKILL.md` is the entry).
fn has_payload(dir: &Path) -> bool {
    dir.join("SKILL.md").is_file()
}

fn dedup(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen: Vec<PathBuf> = Vec::new();
    for path in paths {
        if !seen.contains(&path) {
            seen.push(path);
        }
    }
    seen
}

/// Every payload file, as sorted POSIX-style paths relative to `root`. The order is
/// fixed so two runs over one tree report identical counts and an identical plan.
fn inventory(root: &Path) -> Result<Vec<String>, CliError> {
    let mut files = Vec::new();
    collect(root, root, 0, &mut files);
    files.sort();
    if files.iter().any(|name| name == "SKILL.md") {
        Ok(files)
    } else {
        Err(CliError::new(
            "CV-CLI-SKL-001",
            format!("no skill payload: {} carries no SKILL.md", root.display()),
            exit::INPUT,
        ))
    }
}

fn collect(root: &Path, dir: &Path, depth: usize, files: &mut Vec<String>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect(root, &path, depth + 1, files);
            continue;
        }
        // Not a symlink target test: a payload is regular files only, and a
        // symlinked one would make the installed copy depend on something outside
        // the package.
        if !file_type.is_file() {
            continue;
        }
        let Some(rel) = path.strip_prefix(root).ok() else {
            continue;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if rel != MARKER {
            files.push(rel);
        }
    }
}

/// SHA-256 and size of one file, or `None` when it cannot be read — which is how
/// "absent" and "unreadable" both fall out of the same "nothing to compare" case.
fn digest(path: &Path) -> Option<(String, u64)> {
    let bytes = fs::read(path).ok()?;
    Some((
        classveil_infrastructure::sha256_hex(&bytes),
        bytes.len() as u64,
    ))
}

/// The `skill_version:` declared in SKILL.md's frontmatter (§16.1, §14.1).
///
/// Line endings are not a property of the payload: a tree packaged on Windows
/// carries CRLF, the same tree in the repository carries LF, and the version has to
/// read the same either way.
fn skill_version(root: &Path) -> Option<String> {
    let raw = fs::read_to_string(root.join("SKILL.md")).ok()?;
    let text = raw.replace("\r\n", "\n");
    let frontmatter = text
        .trim_start_matches('\u{feff}')
        .strip_prefix("---\n")?
        .split("\n---")
        .next()?;
    for key in ["skill_version", "version"] {
        for line in frontmatter.lines() {
            // Only top-level keys. A folded block (`description: >` and its
            // indented body, which is prose that may well contain a colon) is not
            // a key line, and a line with no colon at all must not end the search.
            if line.starts_with([' ', '\t']) {
                continue;
            }
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.trim() == key {
                let value = value.trim().trim_matches('"');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Provenance marker (§16.4)
// ---------------------------------------------------------------------------

/// One installed file.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct InstalledFile {
    path: String,
    sha256: String,
    size: u64,
}

/// What `install` wrote into one agent directory. Read back tolerantly: a marker
/// from a future schema, or a truncated one, means "not ours", which is the
/// conservative answer under §16.4.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Marker {
    schema_version: String,
    skill: String,
    #[serde(default)]
    skill_version: Option<String>,
    cli_version: String,
    installed_at_unix_ms: i64,
    source: String,
    #[serde(default)]
    files: Vec<InstalledFile>,
}

impl Marker {
    fn read(dest: &Path) -> Option<Self> {
        let text = fs::read_to_string(dest.join(MARKER)).ok()?;
        let marker: Self = serde_json::from_str(&text).ok()?;
        (marker.skill == SKILL_NAME && marker.schema_version == "1").then_some(marker)
    }

    /// Whether `rel` is a file this command wrote and nothing has touched since.
    fn holds(&self, rel: &str, digest: &str) -> bool {
        self.files
            .iter()
            .any(|file| file.path == rel && file.sha256 == digest)
    }

    fn write(&self, dest: &Path) -> std::io::Result<()> {
        fs::create_dir_all(dest)?;
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        fs::write(dest.join(MARKER), format!("{text}\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a payload tree the shape §16.1 publishes and returns its root.
    fn payload(root: &Path) -> PathBuf {
        let source = root.join("skills").join(SKILL_NAME);
        fs::create_dir_all(source.join("references")).expect("mkdir");
        fs::write(
            source.join("SKILL.md"),
            "---\nskill_version: 9.9.9\n---\n# body\n",
        )
        .expect("skill md");
        fs::write(source.join("references").join("guide.md"), "guide\n").expect("guide");
        source
    }

    #[test]
    fn inventory_is_sorted_and_excludes_the_marker() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        fs::write(source.join(MARKER), "stale\n").expect("marker");
        assert_eq!(
            inventory(&source).expect("inventory"),
            vec!["SKILL.md".to_string(), "references/guide.md".to_string()]
        );
    }

    #[test]
    fn a_directory_without_skill_md_is_not_a_payload() {
        let tmp = tempfile::tempdir().expect("temp");
        fs::write(tmp.path().join("notes.md"), "x\n").expect("write");
        assert!(inventory(tmp.path()).is_err());
    }

    #[test]
    fn locate_accepts_either_the_parent_or_the_skill_directory() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        let cwd = tmp.path().to_path_buf();
        // --source naming the payload itself.
        let (found, _) = locate(Some(&source), None, &cwd);
        assert_eq!(found.as_deref(), Some(source.as_path()));
        // --source naming the skills root one level up.
        let (found, _) = locate(Some(&tmp.path().join("skills")), None, &cwd);
        assert_eq!(found.as_deref(), Some(source.as_path()));
    }

    #[test]
    fn locate_finds_a_release_layout_and_reports_the_miss() {
        let tmp = tempfile::tempdir().expect("temp");
        // <root>/bin/classveil.exe with <root>/skills/classveil-java-analysis.
        let source = payload(tmp.path());
        let bin = tmp.path().join("bin");
        fs::create_dir_all(&bin).expect("bin");
        let exe = bin.join("classveil");
        fs::write(&exe, b"m").expect("exe");
        let (found, _) = locate(None, Some(&exe), tmp.path());
        assert_eq!(found.as_deref(), Some(source.as_path()));

        // With no payload anywhere the search states what it tried (§19.2: a
        // failure a script can read).
        let bare = tempfile::tempdir().expect("bare");
        let (found, tried) = locate(None, None, bare.path());
        assert!(found.is_none());
        assert!(
            !tried.is_empty(),
            "the diagnostic must name where it looked"
        );
    }

    #[test]
    fn locate_finds_a_filesystem_hierarchy_layout() {
        // The merged installer puts the binary in `$prefix/bin` and the read-only
        // payload in `$prefix/share/classveil/skills`, which the release-layout rule
        // (`<root>/bin` beside `<root>/skills`) does not describe.
        let tmp = tempfile::tempdir().expect("temp");
        let prefix = tmp.path().join("usr");
        let bin = prefix.join("bin");
        fs::create_dir_all(&bin).expect("bin");
        let exe = bin.join("classveil");
        fs::write(&exe, b"m").expect("exe");
        let source = payload(&prefix.join("share").join("classveil"));
        let bare = tempfile::tempdir().expect("bare");
        let (found, _) = locate(None, Some(&exe), bare.path());
        assert_eq!(found.as_deref(), Some(source.as_path()));
    }

    #[test]
    fn frontmatter_version_is_read_and_absent_is_none() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        assert_eq!(skill_version(&source).as_deref(), Some("9.9.9"));
        assert_eq!(skill_version(tmp.path()), None);
    }

    #[test]
    fn a_crlf_payload_reports_the_same_version() {
        // A skill tree staged on Windows carries CRLF; the version it declares cannot
        // depend on that.
        let tmp = tempfile::tempdir().expect("temp");
        fs::write(
            tmp.path().join("SKILL.md"),
            "---\r\nskill_version: 1.3.0\r\n---\r\n# body\r\n",
        )
        .expect("write");
        assert_eq!(skill_version(tmp.path()).as_deref(), Some("1.3.0"));
    }

    #[test]
    fn a_folded_description_does_not_hide_the_version() {
        // The published SKILL.md opens with `description: >` and a prose block whose
        // lines carry no colon at all. Reading the frontmatter has to step over that
        // body and still report the version declared below it.
        let tmp = tempfile::tempdir().expect("temp");
        fs::write(
            tmp.path().join("SKILL.md"),
            "---\nname: classveil-java-analysis\ndescription: >\n  Analyze Java class files, JAR\n  archives. Use when asked.\nskill_version: 1.3.0\n---\n# body\n",
        )
        .expect("write");
        assert_eq!(skill_version(tmp.path()).as_deref(), Some("1.3.0"));
    }

    #[test]
    fn install_then_update_then_conflict() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        let dest = tmp.path().join("agent").join(SKILL_NAME);
        let target = Target {
            label: "claude".to_string(),
            dest: dest.clone(),
            scope: "user",
        };
        let delivery = Delivery {
            source: Some(source.clone()),
            tried: Vec::new(),
            home: Some(tmp.path().to_path_buf()),
            cwd: tmp.path().to_path_buf(),
            cli_version: "1.0.0".to_string(),
            now: 1,
        };
        let files = inventory(&source).expect("inventory");

        let first = install_one(&source, &files, &target, false, false, &delivery);
        assert_eq!(first.status, "installed", "{:?}", first.detail);
        assert_eq!(first.written, 2);
        assert!(dest.join("references").join("guide.md").is_file());

        // Re-running changes nothing, and says so without writing.
        let again = install_one(&source, &files, &target, false, false, &delivery);
        assert_eq!(again.status, "unchanged");
        assert_eq!(again.written, 0);
        assert_eq!(again.unchanged, 2);

        // A release that ships a new version of a file updates it: the marker
        // proves the copy there is still ours.
        fs::write(
            source.join("SKILL.md"),
            "---\nskill_version: 9.9.10\n---\n# new\n",
        )
        .expect("bump");
        let files = inventory(&source).expect("inventory2");
        let bumped = install_one(&source, &files, &target, false, false, &delivery);
        assert_eq!(bumped.status, "updated");
        assert_eq!(bumped.written, 1);

        // An edit the marker cannot vouch for is user content (§16.4).
        fs::write(dest.join("references").join("guide.md"), "mine\n").expect("edit");
        let conflicted = install_one(&source, &files, &target, false, false, &delivery);
        assert_eq!(conflicted.status, "conflict");
        assert!(conflicted.detail.is_some());
        assert_eq!(conflicted.kept, 1);
        assert_eq!(
            fs::read_to_string(dest.join("references").join("guide.md")).expect("read"),
            "mine\n",
            "a conflict must not have written anything"
        );

        // --force is the only way over it, the override is counted on its own, and
        // the marker is rewritten so the new bytes are afterwards recognised as ours.
        let forced = install_one(&source, &files, &target, true, false, &delivery);
        assert_eq!(forced.status, "updated");
        assert_eq!(forced.written, 1);
        assert_eq!(forced.replaced, 1, "an override is never invisible (§16.4)");
        assert_eq!(forced.kept, 0);
        assert_eq!(
            fs::read_to_string(dest.join("references").join("guide.md")).expect("read"),
            "guide\n"
        );
    }

    #[test]
    fn dry_run_plans_without_touching_the_filesystem() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        let dest = tmp.path().join("agent").join(SKILL_NAME);
        let target = Target {
            label: "qoder".to_string(),
            dest: dest.clone(),
            scope: "user",
        };
        let delivery = Delivery {
            source: Some(source.clone()),
            tried: Vec::new(),
            home: None,
            cwd: tmp.path().to_path_buf(),
            cli_version: "1.0.0".to_string(),
            now: 1,
        };
        let files = inventory(&source).expect("inventory");
        let planned = install_one(&source, &files, &target, false, true, &delivery);
        assert_eq!(planned.status, "would_install");
        assert_eq!(planned.written, 2);
        assert!(
            !dest.exists(),
            "--dry-run wrote something: {:?}",
            dir_names(&dest)
        );
    }

    #[test]
    fn a_retired_payload_file_is_removed_and_a_user_file_is_not() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        let dest = tmp.path().join("agent").join(SKILL_NAME);
        let target = Target {
            label: "kiro".to_string(),
            dest: dest.clone(),
            scope: "user",
        };
        let delivery = Delivery {
            source: Some(source.clone()),
            tried: Vec::new(),
            home: None,
            cwd: tmp.path().to_path_buf(),
            cli_version: "1.0.0".to_string(),
            now: 1,
        };
        install_one(
            &source,
            &inventory(&source).expect("i"),
            &target,
            false,
            false,
            &delivery,
        );

        // The release drops a reference file and the user adds one of their own.
        fs::remove_file(source.join("references").join("guide.md")).expect("drop");
        fs::write(dest.join("mine.md"), "keep me\n").expect("user file");
        let files = inventory(&source).expect("inventory");
        let after = install_one(&source, &files, &target, false, false, &delivery);
        assert_eq!(after.retired, 1, "{:?}", after.detail);
        assert!(
            !dest.join("references").join("guide.md").exists(),
            "a file the payload no longer ships must not linger"
        );
        assert!(
            dest.join("mine.md").is_file(),
            "the user's own file was removed"
        );
    }

    #[test]
    fn uninstall_removes_only_what_install_wrote() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        let dest = tmp.path().join("agent").join(SKILL_NAME);
        let target = Target {
            label: "claude".to_string(),
            dest: dest.clone(),
            scope: "user",
        };
        let delivery = Delivery {
            source: Some(source.clone()),
            tried: Vec::new(),
            home: None,
            cwd: tmp.path().to_path_buf(),
            cli_version: "1.0.0".to_string(),
            now: 1,
        };
        install_one(
            &source,
            &inventory(&source).expect("i"),
            &target,
            false,
            false,
            &delivery,
        );

        // A directory this command never touched is refused, never deleted.
        let foreign = tempfile::tempdir().expect("foreign");
        let foreign_dir = foreign.path().join("x").join(SKILL_NAME);
        fs::create_dir_all(&foreign_dir).expect("mkdir");
        fs::write(foreign_dir.join("SKILL.md"), "someone else's\n").expect("write");
        let foreign_target = Target {
            label: "claude".to_string(),
            dest: foreign_dir.clone(),
            scope: "user",
        };
        let refused = uninstall_one(&foreign_target);
        assert_eq!(refused.status, "refused");
        assert!(foreign_dir.join("SKILL.md").is_file());

        let removed = uninstall_one(&target);
        assert_eq!(removed.status, "removed", "{:?}", removed.detail);
        assert!(
            !dest.exists(),
            "an emptied managed directory must go: {:?}",
            dir_names(&dest)
        );

        assert_eq!(uninstall_one(&target).status, "absent");
    }

    #[test]
    fn uninstall_keeps_a_file_the_user_edited_and_the_directory_with_it() {
        let tmp = tempfile::tempdir().expect("temp");
        let source = payload(tmp.path());
        let dest = tmp.path().join("agent").join(SKILL_NAME);
        let target = Target {
            label: "claude".to_string(),
            dest: dest.clone(),
            scope: "user",
        };
        let delivery = Delivery {
            source: Some(source.clone()),
            tried: Vec::new(),
            home: None,
            cwd: tmp.path().to_path_buf(),
            cli_version: "1.0.0".to_string(),
            now: 1,
        };
        install_one(
            &source,
            &inventory(&source).expect("i"),
            &target,
            false,
            false,
            &delivery,
        );
        fs::write(dest.join("SKILL.md"), "hand-tuned instructions\n").expect("edit");

        let report = uninstall_one(&target);
        assert_eq!(report.status, "partly_removed");
        assert_eq!(report.kept, 1);
        assert_eq!(report.written, 1, "the unedited reference file went");
        assert!(
            dest.join("SKILL.md").is_file() && dest.is_dir(),
            "an edited file keeps its directory (§16.4)"
        );
    }

    #[test]
    fn marker_round_trips_and_rejects_foreign_state() {
        let tmp = tempfile::tempdir().expect("temp");
        let dest = tmp.path().join("d");
        let marker = Marker {
            schema_version: "1".to_string(),
            skill: SKILL_NAME.to_string(),
            skill_version: Some("1.3.0".to_string()),
            cli_version: "1.0.0".to_string(),
            installed_at_unix_ms: 7,
            source: "/nowhere".to_string(),
            files: vec![InstalledFile {
                path: "SKILL.md".to_string(),
                sha256: "abc".to_string(),
                size: 3,
            }],
        };
        marker.write(&dest).expect("write");
        let back = Marker::read(&dest).expect("read");
        assert_eq!(back.skill_version.as_deref(), Some("1.3.0"));
        assert!(back.holds("SKILL.md", "abc"));
        assert!(!back.holds("SKILL.md", "other"));
        assert!(!back.holds("references/guide.md", "abc"));

        // An unreadable or foreign marker is "not ours", which is the safe answer.
        fs::write(dest.join(MARKER), "{ not json\n").expect("corrupt");
        assert!(Marker::read(&dest).is_none());
        assert!(Marker::read(tmp.path()).is_none());
    }

    #[test]
    fn auto_selects_detected_agents_and_explicit_does_not_need_detection() {
        let tmp = tempfile::tempdir().expect("temp");
        let home = tmp.path();
        fs::create_dir_all(home.join(".qoder")).expect("mkdir");

        let auto = select(&[Agent::Auto], Some(home));
        assert_eq!(
            auto.iter().map(|layout| layout.name).collect::<Vec<_>>(),
            vec!["qoder"]
        );
        assert!(
            select(&[Agent::Auto], None).is_empty(),
            "no home, nothing to detect"
        );
        // Asking for claude explicitly installs into a directory that does not
        // exist yet: the ask is the user's, not ours to second-guess.
        assert_eq!(
            select(&[Agent::Claude], Some(home))
                .iter()
                .map(|layout| layout.name)
                .collect::<Vec<_>>(),
            vec!["claude"]
        );
        // Duplicates collapse, and `auto` adds only what is actually installed here,
        // so this request is claude plus the detected qoder.
        assert_eq!(
            select(&[Agent::Claude, Agent::Claude, Agent::Auto], Some(home)).len(),
            2
        );
    }

    #[test]
    fn skill_root_follows_scope_and_dir_overrides_it() {
        let tmp = tempfile::tempdir().expect("temp");
        let layout = &LAYOUTS[0];
        assert_eq!(
            layout.skills_root(SkillScope::User, Some(tmp.path()), Path::new("/p")),
            Some(tmp.path().join(".claude").join("skills"))
        );
        assert_eq!(
            layout.skills_root(SkillScope::Project, Some(tmp.path()), Path::new("/p")),
            Some(PathBuf::from("/p").join(".claude").join("skills"))
        );
        assert_eq!(
            layout.skills_root(SkillScope::User, None, Path::new("/p")),
            None
        );

        let args = SkillTargetArgs {
            agent: vec![Agent::Claude],
            scope: SkillScope::User,
            dir: Some(tmp.path().join("elsewhere")),
        };
        let targets = Target::resolve(&args, Some(tmp.path()), Path::new("/p")).expect("resolve");
        assert_eq!(targets.len(), 1, "--dir collapses the fan-out");
        assert_eq!(
            targets[0].dest,
            tmp.path().join("elsewhere").join(SKILL_NAME)
        );
        assert_eq!(targets[0].label, "claude");
        assert_eq!(targets[0].scope, "dir");
    }

    #[test]
    fn no_detected_agent_is_an_argument_error_that_names_the_alternative() {
        let tmp = tempfile::tempdir().expect("temp");
        let empty = tempfile::tempdir().expect("empty home");
        let args = SkillTargetArgs {
            agent: vec![Agent::Auto],
            scope: SkillScope::User,
            dir: None,
        };
        let error = Target::resolve(&args, Some(empty.path()), Path::new("/p"))
            .expect_err("nothing is installed here");
        assert_eq!(error.exit_code, exit::INVALID_ARGS);
        assert_eq!(error.code, "CV-CLI-SKL-004");
        assert!(error.message.contains("--dir"), "{}", error.message);
        assert!(error.message.contains("claude"), "{}", error.message);
        assert!(!tmp.path().join("skills").exists());

        // An explicit agent is honoured when its directory is absent, but not when
        // there is no home to hang it on: that request has no destination at all.
        let asked = SkillTargetArgs {
            agent: vec![Agent::Claude],
            scope: SkillScope::User,
            dir: None,
        };
        let error = Target::resolve(&asked, None, Path::new("/p")).expect_err("no home");
        assert_eq!(error.code, "CV-CLI-SKL-004");
        assert!(error.message.contains("home"), "{}", error.message);
        // The same request in project scope has a destination, so it resolves.
        let project = Target::resolve(
            &SkillTargetArgs {
                agent: vec![Agent::Claude],
                scope: SkillScope::Project,
                dir: None,
            },
            None,
            Path::new("/p"),
        )
        .expect("the project directory needs no home");
        assert_eq!(project.len(), 1);
        assert_eq!(project[0].scope, "project");
    }

    #[test]
    fn statuses_and_counts_render_for_a_machine_and_a_human() {
        let target = Target {
            label: "claude".to_string(),
            dest: PathBuf::from("/home/u/.claude/skills").join(SKILL_NAME),
            scope: "user",
        };
        let mut report = Report::new(&target);
        report.status = "updated".to_string();
        report.written = 3;
        report.replaced = 1;
        report.unchanged = 18;
        report.retired = 1;
        assert_eq!(
            counts(&report),
            "(3 written, 1 replaced, 18 unchanged, 1 retired)"
        );
        assert!(good(&report.status) && !good("conflict") && !good("refused"));

        let text = render("install", None, &[report.clone()]);
        assert!(
            text.starts_with("Skill install: classveil-java-analysis\n"),
            "{text}"
        );
        // The payload version is stated when it is known, and only for an install.
        let versioned = render("install", Some("1.3.0"), &[report.clone()]);
        assert!(
            versioned.starts_with("Skill install: classveil-java-analysis 1.3.0\n"),
            "{versioned}"
        );
        assert!(
            render("uninstall", None, &[report])
                .starts_with("Skill uninstall: classveil-java-analysis\n")
        );
        assert!(
            text.contains("updated (3 written, 1 replaced, 18 unchanged, 1 retired)"),
            "{text}"
        );
    }

    #[test]
    fn a_write_failure_is_not_mistaken_for_a_conflict() {
        let target = Target {
            label: "claude".to_string(),
            dest: PathBuf::from("/home/u/.claude/skills").join(SKILL_NAME),
            scope: "user",
        };
        // The wording of a detail line must not decide the code: this one mentions a
        // completed copy, and it is a storage failure, not a §16.4 conflict.
        let mut failed = Report::new(&target);
        failed.status = "failed".to_string();
        failed.detail = Some("cannot record provenance: the copy is in place".to_string());
        let error = last_error(&[failed]);
        assert_eq!(error.code, "CV-CLI-SKL-002");
        assert_eq!(error.exit_code, exit::STORAGE);

        let mut conflicted = Report::new(&target);
        conflicted.status = "conflict".to_string();
        conflicted.detail = Some("conflict: 1 file(s) differ".to_string());
        let error = last_error(&[conflicted]);
        assert_eq!(error.code, "CV-CLI-SKL-003");
        assert_eq!(error.exit_code, exit::GENERAL);

        let mut missing = Report::new(&target);
        missing.status = "failed".to_string();
        missing.detail = Some("no skill payload: cannot read /x/SKILL.md".to_string());
        assert_eq!(last_error(&[missing]).code, "CV-CLI-SKL-001");
    }

    #[test]
    fn a_missing_payload_states_the_search_before_any_write() {
        let tmp = tempfile::tempdir().expect("temp");
        let delivery = Delivery::capture(Some(&tmp.path().join("nowhere")));
        let error = delivery.payload().expect_err("absent");
        assert_eq!(error.code, "CV-CLI-SKL-001");
        assert_eq!(error.exit_code, exit::INPUT);
        assert!(error.message.contains("nowhere"), "{}", error.message);
    }
}
