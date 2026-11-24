# Workflow: Decompile an Archive / Directory

Mode: **Decompile**. Goal: recover source for a JAR/ZIP or a class directory —
a potentially high-cost, high-output operation that must be scoped and confirmed
first. (§7.4, §10.5)

## Steps

1. Preconditions — `version` + `doctor`.
2. **Inspect before you spend** — [inspect-input.md](inspect-input.md). Read:
   - `data.scan.total_entries`, `data.scan.class_entries` — scale of the job;
   - `data.scan.rejected_entries` and `data.scan.diagnostics` — invalid or
     damaged entries;
   - archive-specific concerns to surface to the user: duplicate entries,
     multi-release JAR layout, compression-ratio / ZIP-bomb safety warnings.
3. **Confirm scope with the user** before submitting if the input is large or
   will generate many artifacts. State the class count and expected cost. Do not
   widen beyond what the user asked (§10.5). Never extract the archive into the
   user's working directory as a side effect.
4. Submit — choose the subcommand by input shape:

   ```text
   Executable: classveil
   Arguments:  decompile  jar        <PATH.jar>   --project <PROJECT_ID> --output json
   # or
   Arguments:  decompile  directory  <PATH-dir>   --project <PROJECT_ID> --output json
   ```

   Add `--output-dir <DIR>` (user-approved) to drop recovered sources, and
   `--timeout <SECONDS>` sized to the job. Use `--require-complete` only if the
   user explicitly needs all-or-nothing.

5. The command returns `data.task`, `data.result` and `data.exported_*` exactly
   as in [decompile-class.md](decompile-class.md). Branch on Task status the same
   way.

6. Continue into [analyze-results.md](analyze-results.md) — for an archive, read
   the `result inspect` `summary` first; only drill into individual classes that
   are Partial/Unsupported/Failed. A single recovered class is **not** evidence
   the whole archive recovered.

## Safety

- Honour input limits surfaced as `ResourceLimited` (exit 7) — reduce scope
  rather than retrying the same input.
- Report `rejected_entries` and scan warnings as part of the result, not silently.
