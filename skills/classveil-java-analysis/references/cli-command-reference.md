# CLI Command Reference

This reference mirrors the *installed* `classveil` command tree. It is
authoritative only insofar as it matches the CLI; when in doubt run
`classveil --help` and trust the binary (§13.1). The Skill must never use a
command or flag not listed here.

The CLI is a decompiler first and a workbench second. Everything that turns
class bytes into Java runs **one-shot**: one path in, sources out, no project, no
registered input, no task row, no database. `doctor` and `config` describe the
environment, but they create nothing either — the whole state layer lives in
process memory (JRX-TECH-010 ADR-012).

## Global options

Available on every command (place before or after the subcommand):

| Flag | Type | Meaning |
|---|---|---|
| `--home <DIR>` | path | Classveil data root. Only changes the paths `doctor` and `config path` report; no command creates, opens or reads it. |
| `--output <human\|json\|jsonl>` | enum | Presentation format; default `human`. Agents use `json`; `jsonl` streams one JSON object per line for long tasks. **This selects format, not a destination.** |
| `--quiet` | bool | Reduce non-essential output; never hides the business result. |
| `--no-color` | bool | Disable ANSI colour in human output. |
| `--verbose` | bool | Increase operational verbosity (stderr only). |
| `--config <FILE>` | path | Explicit configuration file. |

> There is no `--output-file` any more. The destination of recovered source is
> `-o/--output-dir`, and it is a *directory*: the writer builds one folder per
> package segment from the `package` line the source itself declares.

## Top-level commands

| Command | Purpose |
|---|---|
| `classveil version` | Build/version info. |
| `classveil doctor` | Environment & startup health (reports the store is memory-only). |
| `classveil config …` | Configuration inspect (reads config files, creates nothing). |
| `classveil inspect <PATH>` | One-shot structure summary of a class/JAR/directory. Writes nothing. |
| `classveil decompile …` | Recover Java source, optionally exported under `-o`. |
| `classveil analyze …` | Run the same pipeline under a named profile (quick/standard/deep). |
| `classveil skill …` | Deliver this Skill into an agent's skill directory (install / list / uninstall). |

The project / import / input / task / result / artifact / diagnostic / report /
init families were removed together with the persisted decompilation model. A
document, script or Agent that calls one now exits 2 (`Invalid Arguments`) —
that is a stale-instruction bug, not a retryable failure.

## inspect

| Command | Arguments | Notes |
|---|---|---|
| `inspect <PATH>` | — | Scans the path and reports the manifest. No registration, no decompile, no writes. |

The path shape decides the classification (`.jar`/`.zip` → archive, directory →
directory, otherwise class file) and `kind`/`source_hash` come back with it.
`data` fields:

```
input, source_hash {algorithm, value} | null, total_entries, class_entries,
rejected_entries, warnings [{code, message}], entries [{binary_name, size,
status, locator}], listed
```

`entries` lists at most 25 items and `listed` says how many were; the counts
above it are for the whole input, so a long manifest is never silently truncated
in its totals.

## decompile

| Command | Input |
|---|---|
| `decompile class <PATH>` | one `.class` file |
| `decompile jar <PATH>` | a `.jar` / `.zip` archive |
| `decompile directory <PATH>` | a tree of class files |

All three take the **same** options: `-o, --output-dir <DIR>`,
`--target-version <N>`, `--quality-report [<BOOL=true>]`, `--require-complete`,
`--timeout <SECONDS=300>`. Behaviour: scan → recover → report; with `-o`, write
the recovered sources under that directory. Nothing is persisted and no database
is opened, so the run's whole answer is in this one envelope.

- `--timeout` bounds wall-clock time and really stops the run (the pipeline is
  asked to cancel between classes). When the stopped run gets a chance to report,
  the sources it had already recovered are **still written** before the non-zero
  exit and the error message states how many and where. A run wedged inside one
  single class cannot report, so it yields nothing — split the input or raise the
  bound rather than assuming partial output.
- `--require-complete` turns a Partial outcome into exit 9 while returning the
  real data.
- `--target-version <N>` overrides the class-file major version.
- `--quality-report` takes a boolean (`--quality-report false`,
  `--quality-report=false`, or bare `--quality-report` for true; an
  unparseable value is exit 2, never a guessed one). It defaults to true and only
  switches the engine's quality-assessment stage — the one-shot envelope carries
  no quality score either way, so the reported `data` does not change shape.

`data` fields:

```
run_id, input, kind (class|archive|directory),
status (Completed|CompletedWithWarnings|Partial|Failed|Cancelled|ResourceLimited),
classes {total, completed, partial, failed},
units [{file, package, status, lines}],
exported_dir | null, exported_count | null, export_skipped | null,
diagnostics [{code, severity, message, class_id, method_id, stage,
              bytecode_offset}]
```

`units` is complete — there is no page, no limit and no follow-up query needed to
see the rest. `export_skipped` lists, per entry, a source the writer refused to
overwrite or could not name. With `--output jsonl` the command instead streams
`task_started` / `diagnostic` / `task_completed` lines and emits no final
envelope; a one-shot run emits **no** `progress` line, because the pipeline
reports nothing until it finishes and an invented interim count is forbidden
(§7.6).

## analyze

| Command | Options |
|---|---|
| `analyze class <PATH>` | `--profile <quick\|standard\|deep>` (default `standard`) |
| `analyze jar <PATH>` | `--profile <…>` |
| `analyze directory <PATH>` | `--timeout <SECONDS=300>` |

All three take `--profile` and `--timeout` and nothing else — no
`--target-version`, no `--quality-report`, no `-o`.

Profile names are a **closed enum** mapped to fixed pipeline options:
`quick` (structure and semantics only — **no Java source is generated**, so
`units` comes back empty while `classes` still reports the roll-up), `standard`
(source + quality report), `deep` (adds the bytecode-to-source map). Everything
else, including the envelope, equals `decompile` under the mapped options.
`analyze` never exports; pass `-o` to `decompile` instead.

## doctor / config

| Command | Arguments | Notes |
|---|---|---|
| `doctor` | — | `data.healthy`, `data.platform {os, architecture, target}`, `data.store` (`"memory"`), `data.persistent` (`false`), `data.paths`. There is no storage schema version. |
| `config show` | — | Resolved configuration (logging, runtime, storage, decompiler limits). The database/storage/file-logging fields are still parsed but inert. |
| `config validate` | — | Validates the configuration. |
| `config path` | — | Resolved platform paths (`data_root`, `config_dir`, `logs`) for reporting only; no command creates or opens them. |

These are the only commands that boot the full application, because their whole
subject is the runtime environment. `classveil init` is gone and nothing replaces
it: the boot creates no directory, database or log file, and a decompile needs no
initialization at all.

## skill

Delivers *this* Skill to an agent (JRX-TECH-015 §16.3, §16.4). It is the only
command family that writes outside the directory it was pointed at, and the only
one that runs without the application: no data root, no database, no log file.

| Command | Arguments | Notes |
|---|---|---|
| `skill install` | `--agent`, `--scope`, `--dir`, `--source`, `--force`, `--dry-run` | Copies the payload to `<skills root>/classveil-java-analysis` for every selected target. |
| `skill list` | `--agent` | Reports the payload and each mapped agent's `user_dir` / `project_dir` / detected / installed state. Writes nothing. |
| `skill uninstall` | `--agent`, `--scope`, `--dir` | Removes only files the install marker can prove this command wrote. |

`--agent` is a **closed enum**: `claude`, `qoder`, `kiro`, `inagent`, `auto`
(default, every mapped agent whose configuration directory exists). It is
repeatable. Anything else is a parser error (exit 2) — the command never guesses a
directory name from an unknown agent. `--scope` is `user` (default) or `project`.

`--dir <SKILLS ROOT>` overrides the table for an unmapped agent and **collapses the
selection to one target**; it names the skills root, and the command appends the
skill directory itself.

The payload is located without being told: `$CLASSVEIL_SKILL_DIR`, beside the binary
(a release tree with `bin/` and `skills/`), the FHS data directory
(`$prefix/share/classveil/skills`), the working directory, in that order.
`--source <DIR>` overrides all of them. If `skill list` reports
`data.source.found` = `false`, ask the user where the Skill lives rather than
guessing — the message lists what was tried.

`data` fields (`install` / `uninstall`):

```
skill, dry_run, source {found, path, skill_version, files, bytes} | {found: false,
looked_in []}, targets [{agent, scope, dir, status, written, unchanged, retired,
kept, replaced, detail}]
```

`targets[].status` is one of `installed`, `updated`, `unchanged`, `conflict`,
`would_install`, `would_update`, `would_conflict`, `removed`, `partly_removed`,
`absent`, `refused`, `failed`. Mixed outcomes across targets give `status:
"partial"` and exit 1, not a failure that hides what did land.

`.classveil-install.json` inside the installed directory is the provenance record
§16.4 is enforced with; it is not part of the payload and must not be written by
hand. See `workflows/install-skill.md`.

## Exit codes

Published contract, frozen by M6-WF-04
(`docs/engineering/contracts/cli-contract-v1.md` §5); stable across releases
(§15.3). Always pair the exit code with the stdout `status`.

| Code | Name | Trigger |
|---|---|---|
| 0 | Success | Command succeeded (or a partial outcome the user accepts without `--require-complete`). |
| 1 | General Error | Conflict / OperationFailed / PortFailed; a `skill install` conflict or an `uninstall` refusal (`CV-CLI-SKL-003`). |
| 2 | Invalid Arguments | clap parse failure; unknown enum value (profile, `--agent`); a removed command (`project`, `task`, `artifact`, …); the retired `--project` flag; a `skill` request that resolves to no target (`CV-CLI-SKL-004`). |
| 3 | Input Error | Domain error; input path missing (`CV-APP-NOT-001`); the Skill payload not found (`CV-CLI-SKL-001`). |
| 4 | Configuration Error | Bootstrap `CV-…-CFG…`. |
| 5 | Storage Error | Published (frozen contract). No analysis command opens storage; a `skill` target directory that cannot be written reports `CV-CLI-SKL-002`. |
| 6 | Analysis Error | Terminal Failed; Engine; TimedOut (`--timeout`). |
| 7 | Resource Limit | ResourceLimited. |
| 8 | Cancelled | The run reached the terminal `Cancelled` state. |
| 9 | Partial (require-complete) | `--require-complete` set and outcome was Partial. |
| 10 | Not Found | Reserved (published); the one-shot surface has no id lookup left to miss. |
| 11 | Data Integrity | Published (frozen contract); unreachable, since no repository persists across runs. |
| 12 | Internal Error | Internal; non-CFG bootstrap error. |

## Error object

On failure (`status: "error"`) the envelope's `error` is:

```json
{ "code": "CV-APP-NOT-001", "message": "input path '/no/such.class' does not exist", "retryable": false }
```

`data` is `null` in that case — a failed run publishes no partial machine payload,
so read the file count from the message (which states it when sources were
written before a timeout) rather than from `data`. `code` is a stable
`CV-APP-*` / `CV-INF-*` business code (never fabricated by the CLI); `retryable`
hints whether a repeat could plausibly succeed. Do not auto-retry in a loop based
on this flag alone.
