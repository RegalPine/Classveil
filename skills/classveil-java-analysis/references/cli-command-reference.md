# CLI Command Reference

This reference mirrors the *installed* `classveil` command tree. It is
authoritative only insofar as it matches the CLI; when in doubt run
`classveil --help` and trust the binary (§13.1). The Skill must never use a
command or flag not listed here.

## Global options

Available on every command (place before or after the subcommand):

| Flag | Type | Meaning |
|---|---|---|
| `--home <DIR>` | path | Classveil data root (SQLite, artifacts, logs). |
| `--output <human\|json\|jsonl>` | enum | Presentation format; default `human`. Agents use `json`; `jsonl` streams one JSON object per line for long tasks. **This selects format, not a destination.** |
| `--quiet` | bool | Reduce non-essential output; never hides the business result. |
| `--no-color` | bool | Disable ANSI colour in human output. |
| `--verbose` | bool | Increase operational verbosity (stderr only). |
| `--config <FILE>` | path | Explicit configuration file. |

> The global `--output` is the format selector. Export commands therefore use
> `--output-file` for their destination so the two never collide.

## Top-level commands

| Command | Purpose |
|---|---|
| `classveil version` | Build/version info. |
| `classveil init` | Initialize the local data environment (dirs + schema); idempotent. |
| `classveil doctor` | Environment & startup health. |
| `classveil project …` | Projects. |
| `classveil import …` | Register + validate + scan an input (no decompile). |
| `classveil input …` | Input inspection & validation. |
| `classveil inspect <PATH> --project <ID>` | One-shot structure inspection of a class/JAR/directory. |
| `classveil decompile …` | Submit a decompilation. |
| `classveil analyze …` | Run the pipeline under a named profile (quick/standard/deep). |
| `classveil task …` | Task query / cancel / retry. |
| `classveil result …` | Result query. |
| `classveil report` | Combined result + diagnostic report (publishes an artifact). |
| `classveil artifact …` | Artifact browse / verify / export. |
| `classveil diagnostic …` | Diagnostic query / count / export. |
| `classveil config …` | Configuration inspect. |

## init

| Command | Arguments | Notes |
|---|---|---|
| `init` | — | Returns `data.initialized`, `data.schema_version`, `data.paths`. Bootstrap already performs the same setup; `init` makes it explicit and checkable. |

## import / inspect

| Command | Arguments | Notes |
|---|---|---|
| `import class <PATH>` | `--project <ID>` (required) | Register + validate + scan; returns `data.input` and `data.scan`. No task is created. |
| `import jar <PATH>` | `--project <ID>` (required) | `.jar` / `.zip` archives. |
| `import directory <PATH>` | `--project <ID>` (required) | Directory of class files. |
| `inspect <PATH> --project <ID>` | — | Same register-validate-scan chain; input kind is classified from the path shape (`.jar/.zip/.war/.ear` → archive, dir → directory, else class file). |

## analyze

| Command | Arguments |
|---|---|
| `analyze class <PATH>` | `--project <ID>` (required) |
| `analyze jar <PATH>` | `--profile <quick\|standard\|deep>` (default `standard`) |
| `analyze directory <PATH>` | `--timeout <SECONDS=300>` |

Profile names are a **closed enum** mapped to fixed pipeline options —
`quick` (quality report only, no source), `standard` (source + report),
`deep` (adds the bytecode-to-source map). Behaviour equals `decompile`
under the mapped options. `--output jsonl` streams the task events.

## report

| Command | Arguments | Notes |
|---|---|---|
| `report` | `--project <ID>` \| `--task <ID>` `--output-file <PATH>` | `--task` wins over `--project` (latest task). Refuses a still-Running task. Returns `data.task`, `data.result`, `data.diagnostic_counts`, `data.artifacts`, `data.report_artifact`; `--output-file` materializes the published report. |

## project

| Command | Arguments | Notes |
|---|---|---|
| `project create` | `--name <NAME>` `--description <DESC>` `--path <DIR>` | Returns the project `data.id`. |
| `project list` | `--limit <N=50>` `--offset <N=0>` | Paginated `data.items`. |
| `project show <ID>` | id positional | Single project. |
| `project delete <ID>` | id positional `--force` | Non-interactive delete refuses without `--force`. |

## input

| Command | Arguments | Notes |
|---|---|---|
| `input inspect` | `--project <ID>` `<PATH>` | Register + validate + scan; returns `data.input` and `data.scan`. Inspect does **not** decompile. |
| `input validate` | `--project <ID>` `<PATH>` | Safety/structure validation only; returns `data` (the validated input). |

`<PATH>` is classified by shape; `data.input.source_kind` reports `ClassFile`,
`JarArchive` (`.jar`), `ZipArchive` (`.zip`) or `Directory`.

## decompile

| Command | Arguments |
|---|---|
| `decompile class <PATH>` | `--project <ID>` (required) |
| `decompile jar <PATH>` | `--output-dir <DIR>` |
| `decompile directory <PATH>` | `--target-version <N>` |
| | `--quality-report <BOOL=true>` |
| | `--require-complete` |
| | `--timeout <SECONDS=300>` |

Shared flags apply to all three. Behaviour: register → validate → submit a Task
→ wait (bounded by `--timeout`) for the terminal state → read the Result. On
timeout it fails with exit code 6 (`CV-APP-OPS-003`), never a fake success.
`--require-complete` turns any Partial outcome into exit code 9 while still
returning the real data. `data` carries `task`, `result`, `exported_dir`,
`exported_count`. With `--output jsonl` the command instead streams
`task_started` / `progress` / `diagnostic` / `task_completed` lines and emits
no final envelope.

## task

| Command | Arguments | Notes |
|---|---|---|
| `task list` | `--project <ID>` `--limit <N=50>` | Paginated tasks. |
| `task show <ID>` | id positional | Task DTO incl. `progress`. |
| `task cancel <ID>` | id positional | **Requests** cancellation; waits briefly for the terminal `Cancelled` state. Report the returned status, not the intent. |
| `task retry <ID>` | id positional | Creates a new execution; only succeeds when the CLI/application policy allows retry. |

## result

| Command | Arguments | Notes |
|---|---|---|
| `result list` | `--task <ID>` | Class summaries. |
| `result show <ID>` | id positional | One result by id. |
| `result inspect` | `--task <ID>` | Structured Task→Class→Method result with `summary` and per-class `method_summary`. Prefer reading the summary first, then drilling in. |

## artifact

| Command | Arguments | Notes |
|---|---|---|
| `artifact list` | `--task <ID>` | Paginated artifact metadata. |
| `artifact show <ID>` | id positional | One artifact. |
| `artifact export <ID>` | `--output-file <PATH>` | Exports one artifact to an explicit file. |
| `artifact verify <ID>` | id positional | Integrity check via the Artifact Service. |

## diagnostic

| Command | Arguments | Notes |
|---|---|---|
| `diagnostic list` | `--task <ID>` `--severity <a,b>` `--limit <N=50>` | Filter by comma-separated severities (trace,info,warning,error,fatal). |
| `diagnostic show <ID>` | id positional | One diagnostic. |
| `diagnostic count` | `--task <ID>` | Counts per severity + total. |
| `diagnostic export` | `--task <ID>` `--format <json\|jsonl\|text>` `--output-file <PATH>` | Publishes a report artifact; optionally writes it to `--output-file`. |

## config

| Command | Arguments | Notes |
|---|---|---|
| `config show` | — | Resolved configuration (logging, runtime, storage, decompiler limits). |
| `config validate` | — | Validates the configuration. |
| `config path` | — | Resolved platform paths (data root, artifacts, logs). |

## Exit codes

Published contract, frozen by M6-WF-04
(`docs/engineering/contracts/cli-contract-v1.md` §5); stable across releases
(§15.3). Always pair the exit code with the stdout `status`.

| Code | Name | Trigger |
|---|---|---|
| 0 | Success | Command succeeded (or partial outcome the user accepts without `--require-complete`). |
| 1 | General Error | Conflict / OperationFailed / PortFailed; still-Running `report`. |
| 2 | Invalid Arguments | clap parse failure; unknown enum values (profile, severity, export format). |
| 3 | Input Error | Domain error; input path missing (`CV-APP-NOT-001`). |
| 4 | Configuration Error | Bootstrap `CV-…-CFG…`. |
| 5 | Storage Error | Storage / artifact export / verify / write failure. |
| 6 | Analysis Error | Terminal Failed; Engine; TimedOut. |
| 7 | Resource Limit | ResourceLimited. |
| 8 | Cancelled | Task reached the terminal `Cancelled` state. |
| 9 | Partial (require-complete) | `--require-complete` set and outcome was Partial. |
| 10 | Not Found | project/task/result/artifact/diagnostic lookup miss (`CV-APP-NOT-001`). |
| 11 | Data Integrity | Repository (persistence / integrity). |
| 12 | Internal Error | Internal; non-CFG bootstrap error. |

## Error object

On failure (`status: "error"`) the envelope's `error` is:

```json
{ "code": "CV-APP-NOT-001", "message": "artifact '…' does not exist", "retryable": false }
```

`code` is a stable `CV-APP-*` / `CV-INF-*` business code (never fabricated by
the CLI); `retryable` hints whether a repeat could plausibly succeed. Do not
auto-retry in a loop based on this flag alone.
