# Workflow: Decompile a Class

Mode: **Decompile**. Goal: recover source for a single `.class` file and report
its true status. (§7.3)

## Steps

1. Preconditions — `version`, and optionally a cheap
   [inspect-input.md](inspect-input.md) of the same path.
2. Run it. One command registers nothing, submits no task and persists nothing;
   the whole answer is in this single envelope:

   ```text
   Executable: classveil
   Arguments:  decompile  class  <PATH>
               --timeout  300
               --output   json
   ```

   Optional flags: `--output-dir <DIR>` (write the recovered sources under a
   user-approved directory), `--target-version <N>` (override the class-file
   major version), `--quality-report false` (skip the quality-assessment stage;
   on by default and it changes no field of this envelope), `--require-complete`
   (exit 9 when the outcome is only partial). The destination flag is
   `--output-dir`, not `--output-file`: the destination is a **directory** and the
   writer builds the package tree inside it.

3. Read the envelope `data`:

   - `run_id` — identifies this run in the streamed events and the diagnostics. It
     is **not** a lookup key for a later query, because nothing was stored.
   - `kind` — `class` | `archive` | `directory`, taken from the input shape.
   - `status` — the run's terminal state: `Completed`,
     `CompletedWithWarnings`, `Partial`, `Failed`, `Cancelled`, `ResourceLimited`.
   - `classes { total, completed, partial, failed }` — per **class** recovery
     fidelity.
   - `units[]` — one entry per generated file: `{ file, package, status, lines }`;
     `package` is `""` for the default package. The list is complete — no page, no
     limit, no follow-up query.
   - `exported_dir` / `exported_count` / `export_skipped` — `null` unless
     `--output-dir` was given.
   - `diagnostics[]` — why anything fell short; see
     [inspect-diagnostics.md](inspect-diagnostics.md).

4. Branch on the **run status**, not on the command status:

   | `data.status` | Action |
   |---|---|
   | Completed / CompletedWithWarnings | read `units` + `classes` ([analyze-results.md](analyze-results.md)) |
   | Partial | read `diagnostics`; do **not** call it complete. A unit can say `Completed` while its class stays `Partial` |
   | Failed | report `classes.failed` and the diagnostics; no result is implied |
   | Cancelled | report the cancellation; anything already written is stated in the message |
   | ResourceLimited | report the ceiling and propose a smaller scope |

5. Explain the recovered source with the honesty rules in
   [result-interpretation.md](../references/result-interpretation.md).

## Notes

- `--timeout` bounds wall-clock time and really stops the run; on expiry the exit
  code is 6 with a `TimedOut` error. When the stopped run gets a chance to report,
  the files it had already written under `--output-dir` are **still reported** in
  the error message ("N recovered file(s) were written to …") — read that, and
  never claim a result the message does not state.
- There is no `task show` / `task cancel` to poll afterwards: the command blocks
  until the run reaches its terminal state, so an unbounded poll loop is
  impossible by construction.
- The engine tests the cancellation bound **between classes**. A run wedged inside
  one oversized class cannot be interrupted mid-class and yields nothing; split the
  input or raise the bound rather than retrying unchanged.
- `--require-complete` still returns the real `data`; it only changes the exit code
  from 0 to 9, so read the envelope either way.
