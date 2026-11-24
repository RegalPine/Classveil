# Workflow: Decompile a Class

Mode: **Decompile**. Goal: recover source for a single `.class` file and report
its true status. (§7.3)

## Steps

1. Preconditions — `version` + `doctor` (see [inspect-input.md](inspect-input.md)).
2. Inspect first — run [inspect-input.md](inspect-input.md); confirm
   `data.input.status == "Ready"`. Confirm the target Java language version if
   the user cares (`--target-version`), and whether a quality report is wanted
   (`--quality-report`, default true).
3. Submit (the CLI registers, validates, submits a task, waits for the terminal
   state, and reads the result in one bounded call):

   ```text
   Executable: classveil
   Arguments:  decompile  class  <PATH>
               --project  <PROJECT_ID>
               --timeout  300
               --output   json
   ```

   Optional flags: `--target-version <N>`, `--quality-report <bool>`,
   `--output-dir <DIR>` (export source to a user-approved directory),
   `--require-complete` (fail with exit 11 if the outcome is only partial).

4. Read the envelope `data`:
   - `data.task.id` — **save this** as `<TASK_ID>`; it links every later query.
   - `data.task.status` / `data.task.progress` — the real terminal state.
   - `data.result` — `class_count`, `successful_class_count`,
     `partial_class_count`, `failed_class_count`, `artifact_ids`.
   - `data.exported_count` / `data.exported_dir` — present if `--output-dir`
     was used.

5. Branch on **Task status**, not the command status:

   | Task status | Action |
   |---|---|
   | Completed / CompletedWithWarnings | read result ([analyze-results.md](analyze-results.md)) |
   | Partial | read result **and** diagnostics; do not call it complete |
   | Failed | read diagnostics ([inspect-diagnostics.md](inspect-diagnostics.md)) |
   | Cancelled | report cancellation; not a result |
   | ResourceLimited | report the ceiling and a smaller scope |

6. Explain the recovered source with the honesty rules in
   [result-interpretation.md](../references/result-interpretation.md).

## Notes

- If the task is long, the CLI already polls for you up to `--timeout`; on
  timeout it errors with exit 5 (a `TimedOut` error) — report that, do not claim a
  result.
- To check a task separately later: `classveil task show <TASK_ID> --output json`.
  Never poll in an unbounded loop.
- Cancellation is a *request*: `classveil task cancel <TASK_ID> --output json`,
  then report the returned status.
