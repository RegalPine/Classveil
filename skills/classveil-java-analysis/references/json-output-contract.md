# JSON Output Contract

Under `--output json` each command prints **exactly one** JSON document on
stdout and nothing else. Progress, logs and human error text go to stderr. This
is what makes stdout safe to parse mechanically (§5.3, §14.2).

## The envelope

Every command — success, partial or error — uses this single shape:

```json
{
  "schema_version": "1",
  "command": "decompile.class",
  "status": "success",
  "data": {},
  "error": null,
  "meta": { "request_id": "req-7bb8-1a20bbf1683" }
}
```

| Field | Type | Notes |
|---|---|---|
| `schema_version` | string | Envelope schema version. Currently `"1"`. Additive-only within a major version. |
| `command` | string | Dotted command label: `version`, `doctor`, `inspect`, `decompile.class`, `decompile.jar`, `decompile.directory`, `analyze.class`, `analyze.jar`, `analyze.directory`, `config.show`, `config.validate`, `config.path`. |
| `status` | string | `success` \| `partial` \| `error`. |
| `data` | object/array/null | Command payload. `null` on error. |
| `error` | object/null | `{ "code", "message", "retryable" }` on error; `null` otherwise. |
| `meta.request_id` | string | Correlation id for this invocation; useful in reports. |

> The real envelope carries `meta.request_id` and does **not** have top-level
> `diagnostics` or `pagination` fields. Diagnostics live inside `data` per
> command. Do not assume fields that the CLI does not emit.

## status semantics

`status` describes the **command**, not the decompilation outcome:

- `success` — the command did its job. A `decompile` can be `success` while
  `data.status` inside is `Partial`.
- `partial` — the command intentionally signals a partial outcome (a `decompile`
  whose run ended `Partial`). Exit code stays 0 unless `--require-complete` was
  passed (then 9).
- `error` — the command failed; `data` is `null` and `error` is populated. A run
  stopped by `--timeout` lands here, and its `error.message` names the files
  already written to `--output-dir` when the run got a chance to report them.

Pair `status` with the process exit code (see cli-command-reference). Never
decide success/failure from whether stderr is empty.

## The JSONL event stream (`--output jsonl`)

For the streaming commands (`decompile *`, `analyze *`) `--output jsonl` streams
**one independently valid JSON object per stdout line**. The `type`
discriminator is a closed set, frozen in
`docs/engineering/contracts/jsonl-event.schema.json`:

```json
{"type":"task_started","task_id":"run-1a2218b4285","input":"/path/to/App.jar"}
{"type":"diagnostic","code":"CV-RCV-VAR-006","severity":"Warning","message":"Minimal.<init>:()V has no LocalVariableTable; local variables are left unrecovered (§11.1, AC-021)"}
{"type":"task_completed","task_id":"run-1a2218b4285","status":"Partial","success":true}
```

Stream rules:

- First line is `task_started`; last event line is `task_completed`; between
  them only `diagnostic` occurs.
- A one-shot run emits **no** `progress` line. `progress` is still part of the
  frozen schema, but a one-shot decompilation reports nothing until it finishes,
  and inventing an interim count is forbidden (§7.6). Do not wait for one.
- The streamed `task_id` is the same value as the envelope's `data.run_id`; it is
  a correlation label, **not** a key for a follow-up query.
- A streamed run emits **no** final envelope — the event lines carry the
  outcome. On command failure the stream ends with `task_completed` (when the run
  reported) followed by one single-line error envelope.
- `task_completed.success` mirrors the *run* status, never the process exit code.
  Non-stream commands under `jsonl` print exactly one compact envelope line (the
  same keys as §The envelope).

## Four distinct status axes

Keep these separate in any explanation:

1. **Command status** — envelope `status` (`success` / `partial` / `error`).
2. **Run status** — `data.status`
   (`Completed` / `CompletedWithWarnings` / `Partial` / `Failed` / `Cancelled` /
   `ResourceLimited`).
3. **Class status** — the `data.classes { total, completed, partial, failed }`
   roll-up: how much of each class was recovered.
4. **Unit status** — `data.units[].status`
   (`Completed` / `Partial` / `Failed` / `Cancelled`): whether that file's Java text
   was *generated*. An unsupported construct is reported as `Partial` here — a unit
   never says `Unsupported`, and `CompletedWithWarnings` never appears at this axis.
   So a unit can be `Completed` while its class is `Partial`: read axis 3 for
   fidelity, axis 4 only for "this file has Java text in it".

## No pagination

A one-shot command returns its whole answer:

- `data.units` and `data.diagnostics` are complete lists — there is no `limit`,
  `offset`, `total` or `has_more` anywhere in the contract, and no follow-up call
  to "get the rest".
- The only bounded field is `inspect`'s `data.entries`, which lists at most 25
  entries while `data.listed`, `data.class_entries` and `data.total_entries`
  describe the whole input. Summarise counts first; do not re-run to page.

## Per-command `data` shapes (real)

These are the actual serialised shapes (ids and timestamps are illustrative):

### version
`data`: `{ product_version, component, component_version, build_identifier, build_timestamp, target, profile, channel, rustc_version, git_commit, git_tag, git_dirty }`
`component` names the running artifact (`classveil-cli` / `classveil-desktop`);
`build_identifier` is the unique per-build id (`yyyymmdd-<short commit>-<target>`
or a release-pipeline override) and `build_timestamp` is UTC RFC 3339
(`YYYY-MM-DDTHH:MM:SSZ`). `channel` is `stable`, `preview` or `nightly` for
release builds and `dev` for non-distributable ones; `git_commit`, `git_tag`,
`git_dirty`, `build_timestamp` and `rustc_version` may be `null` when the build
carried no such metadata. These are the JRX-TECH-018 §3.4 identification fields:
quote them when reporting a defect so the exact build is reproducible.

### doctor
`data`: `{ healthy: true, platform: { os, architecture, target }, store: "memory", persistent: false, paths: { data_root, config_dir, logs } }`
`store`/`persistent` replaced the old storage migration level: there is no database
any more (JRX-TECH-010 ADR-012), so no integer schema version exists to report.
`doctor` boots the application to answer and creates nothing on disk — the data
root is named, not opened.

### inspect
`data`: `{ input, source_hash: { algorithm, value } | null, total_entries, class_entries, rejected_entries, warnings: [ { code, message } ], entries: [ { binary_name, size, status, locator } ], listed }`
`source_hash` is `null` for a directory. `locator` is an object naming where the
class came from (e.g. `{ "StandaloneFile": { "path": … } }`).

### decompile.class | jar | directory
`data`:
```
{ run_id, input, kind: "class"|"archive"|"directory", status,
  classes: { total, completed, partial, failed },
  units: [ { file, package, status, lines } ],
  exported_dir: string|null, exported_count: number|null,
  export_skipped: [ string ]|null,
  diagnostics: [ { code, severity, message, class_id, method_id, stage,
                   bytecode_offset } ] }
```
The envelope `status` is `partial` when the run ended `Partial`. The three
`exported_*` / `export_skipped` fields are `null` **when `--output-dir` was not
passed** (the key is present with a null value, it is not omitted); with an
export they carry the destination, the written count and one string per source
the writer refused to write. `units[].package` is `""` for the default package.

### analyze.class | jar | directory
Identical to `decompile.*` under the profile-mapped options, except `kind`/`input`
describe the same one-shot run and no export happens: `exported_dir`,
`exported_count` and `export_skipped` are always `null`. Under
`--profile quick` no source is generated, so `units` is `[]` while `classes` still
reports the roll-up.

### config.show / config.validate / config.path
`config.show` `data`: `{ application: { name, version, data_directory, workspace_directory }, logging: { level, console_enabled, file_enabled }, runtime: { max_concurrent_tasks, task_queue_capacity, shutdown_timeout_ms }, storage: { maximum_artifact_size, artifact_directory, temporary_directory }, database: { busy_timeout_ms, database_path }, decompiler: { default_target_java_version, maximum_class_size, maximum_archive_entries }`
`config.path` `data`: `{ data_root, config_dir, logs }` — reported locations only;
starting the application creates none of them and a run writes nothing into them.
`config.validate` `data` reports the validation outcome for the same resolved
configuration.

## Error envelope (real)

```json
{
  "schema_version": "1",
  "command": "decompile.class",
  "status": "error",
  "data": null,
  "error": { "code": "CV-APP-NOT-001", "message": "input path '/no/such.class' does not exist", "retryable": false },
  "meta": { "request_id": "req-7bbd-1a20bbf169b" }
}
```

The CLI preserves the underlying `CV-APP-*` / `CV-INF-*` code and never
fabricates one; the message is the shared user-facing text, never a stack trace.
Because `data` is `null` on error, a stopped-but-partially-productive run states
its file count **in `error.message`** ("…; 3 recovered file(s) were written to
/tmp/out") — read the message, do not look for a payload.

## Schema & compatibility

A versioned JSON Schema for the envelope and the key resources lives in
`schemas/`; the frozen CLI contract (command tree, exit codes, envelope and
JSONL schemas) is archived in `docs/engineering/contracts/` —
`cli-contract-v1.md`, `envelope.schema.json`, `jsonl-event.schema.json`.
Version rules (§13.3):

- Adding optional fields or commands is backward compatible.
- Changing a field's type, or the meaning of a status enum, is breaking and
  requires a `schema_version` bump.
- Changing exit-code semantics requires a CLI major-version compatibility plan.

Within `schema_version: "1"` the CLI will not silently rename a field or change
its type (§6.5). Removing whole **command families** is not an envelope-schema
change: it is a command-surface change, registered in `cli-contract-v1.md` §2 and
§8, and it keeps `schema_version` at `"1"` because every remaining document still
has the shape above.
