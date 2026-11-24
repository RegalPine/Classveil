# JSON Output Contract

Under `--output json` each command prints **exactly one** JSON document on
stdout and nothing else. Progress, logs and human error text go to stderr. This
is what makes stdout safe to parse mechanically (§5.3, §14.2).

## The envelope

Every command — success, partial or error — uses this single shape:

```json
{
  "schema_version": "1",
  "command": "result.inspect",
  "status": "success",
  "data": {},
  "error": null,
  "meta": { "request_id": "req-7bb8-1a20bbf1683" }
}
```

| Field | Type | Notes |
|---|---|---|
| `schema_version` | string | Envelope schema version. Currently `"1"`. Additive-only within a major version. |
| `command` | string | Dotted command label, e.g. `project.create`, `decompile.class`, `diagnostic.count`. |
| `status` | string | `success` \| `partial` \| `error`. |
| `data` | object/array/null | Command payload. `null` on error. |
| `error` | object/null | `{ "code", "message", "retryable" }` on error; `null` otherwise. |
| `meta.request_id` | string | Correlation id for this invocation; useful in reports. |

> The real envelope carries `meta.request_id` and does **not** have top-level
> `diagnostics` or `pagination` fields. Diagnostics and page info live inside
> `data` per command. Do not assume fields that the CLI does not emit.

## status semantics

`status` describes the **command**, not the decompilation outcome:

- `success` — the command did its job. A `decompile` can be `success` yet the
  Task/Result inside are `Partial`.
- `partial` — the command intentionally signals a partial outcome (e.g.
  `decompile` whose final Task status is Partial). Exit code stays 0 unless
  `--require-complete` was passed (then 9).
- `error` — the command failed; `data` is null and `error` is populated.

Pair `status` with the process exit code (see cli-command-reference). Never
decide success/failure from whether stderr is empty.

## The JSONL event stream (`--output jsonl`)

For long-task commands (`decompile *`, `analyze *`) `--output jsonl` streams
**one independently valid JSON object per stdout line**. The `type`
discriminator is a closed set, frozen in
`docs/engineering/contracts/jsonl-event.schema.json`:

```json
{"type":"task_started","task_id":"task-01","input":"/path/to/App.jar"}
{"type":"progress","task_id":"task-01","stage":"decompile","completed":7,"total":12}
{"type":"diagnostic","code":"DEC-001","severity":"warning","message":"Method recovery incomplete"}
{"type":"task_completed","task_id":"task-01","status":"Partial","success":false}
```

Stream rules:

- First line is `task_started`; last event line is `task_completed`; between
  them only `progress` and `diagnostic` occur.
- A streamed run emits **no** final envelope — the event lines carry the
  outcome. On task failure the stream ends with `task_completed` followed by
  one single-line error envelope; exit code 6.
- `progress` carries only real runtime counts; unknown fields are omitted,
  never estimated as percentages.
- `task_completed.success` mirrors the *task* status, never the process exit
  code. Non-stream commands under `jsonl` print exactly one compact envelope
  line (same keys as §The envelope).

## Four distinct status axes

Keep these separate in any explanation:

1. **Command status** — envelope `status`.
2. **Task status** — `data.task.status` / `task show` `data.status`
   (`Pending/Running/Cancelling/Cancelled/Completed/CompletedWithWarnings/Partial/Failed/ResourceLimited`).
3. **Result status** — `result inspect` `data.status`
   (`Complete/CompleteWithWarnings/Partial/Unsupported/Failed/Skipped`).
4. **Method recovery status** — per-method status inside class nodes.

## Pagination

List commands put paging *inside* `data`:

```json
{ "items": [ /* … */ ], "limit": 50, "offset": 0, "total": 120, "has_more": true }
```

Continue while `has_more` is true. Never export every Method, Diagnostic or
Artifact in one unbounded call (§6.4).

## Per-command `data` shapes (real)

These are the actual serialised shapes (ids and timestamps are illustrative;
timestamps are Unix milliseconds as numbers):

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
`data`: `{ healthy: true, platform: { os, architecture, target }, schema_version: <number>, paths: { data_root, config_dir, database, artifacts, logs } }`

### project.create / project.show
`data`: `{ id, name, description, created_at, updated_at }`

### input.inspect
`data`: `{ input: { id, project_id, source_kind, source_name, status, class_count }, scan: { input_id, status, total_entries, class_entries, rejected_entries, diagnostics: [] } }`
`source_kind` is one of `ClassFile` | `JarArchive` | `ZipArchive` | `Directory`.

### decompile.class | jar | directory
`data`: `{ task: { id, project_id, input_id, status, progress: { completed_units, total_units, percentage, current_stage }, created_at, started_at, completed_at }, result: { id, task_id, status, class_count, successful_class_count, partial_class_count, failed_class_count, artifact_ids: [] } | null, exported_dir: string|null, exported_count: number }`
The envelope `status` is `partial` when the task ended Partial.

### task.show
`data`: `{ id, project_id, input_id, status, progress: { completed_units, total_units, percentage, current_stage }, created_at, started_at, completed_at }`

### result.inspect
`data`: `{ id, task_id, status, engine_version, pipeline_version, created_at, completed_at, summary: { total_classes, completed_classes, partial_classes, unsupported_classes, failed_classes, skipped_classes, total_methods, completed_methods, partial_methods, unsupported_methods, failed_methods }, diagnostics: { total, errors, warnings, infos, unsupported }, class_results: [ { id, class_id, class_name, package_name, status, method_summary: { total, completed, partial, unsupported, failed, skipped }, diagnostics: {…}, quality: null|{…}, artifacts: [], methods: [] } ] }`

### artifact.list
`data`: `{ items: [ { id, task_id, publication_id, artifact_type, role, format, display_name, status, size_bytes, content_hash: { algorithm, value }, storage_ref, version, created_at, published_at } ], limit, offset, total, has_more }`
Use `display_name`/`id`; `storage_ref` is internal and must not be opened directly.

### diagnostic.count
`data`: `{ total, fatal, error, warning, info, trace }`

### diagnostic.list
`data`: `{ items: [ { id, severity, code, title, message, context: { task_id, class_id, method_id }, … } ], limit, offset, total, has_more }`

### config.show
`data`: `{ application: { name, version, data_directory, workspace_directory }, logging: { level, console_enabled, file_enabled }, runtime: { max_concurrent_tasks, task_queue_capacity, shutdown_timeout_ms }, storage: { maximum_artifact_size, artifact_directory, temporary_directory }, database: { busy_timeout_ms, database_path }, decompiler: { default_target_java_version, maximum_class_size, maximum_archive_entries } }`

## Error envelope (real)

```json
{
  "schema_version": "1",
  "command": "artifact.show",
  "status": "error",
  "data": null,
  "error": { "code": "CV-APP-NOT-001", "message": "artifact 'art-nonexistent' does not exist", "retryable": false },
  "meta": { "request_id": "req-7bbd-1a20bbf169b" }
}
```

The CLI preserves the underlying `CV-APP-*` / `CV-INF-*` code and never
fabricates one; the message is the shared user-facing text, never a stack trace.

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
its type (§6.5).
