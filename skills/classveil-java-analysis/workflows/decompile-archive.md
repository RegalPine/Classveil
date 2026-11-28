# Workflow: Decompile an Archive / Directory

Mode: **Decompile**. Goal: recover source for a JAR/ZIP or a class directory —
a potentially high-cost, high-output operation that must be scoped and confirmed
first. (§7.4, §10.5)

## Steps

1. Preconditions — `version`.
2. **Inspect before you spend** — [inspect-input.md](inspect-input.md). Read:
   - `data.class_entries` — the scale of the job;
   - `data.rejected_entries` and `data.warnings` — invalid or damaged entries;
   - archive-specific concerns to surface to the user: duplicate entries,
     multi-release JAR layout, compression-ratio / ZIP-bomb safety warnings.
3. **Confirm scope with the user** before running if the input is large or will
   generate many files. State the class count and expected cost. Do not widen
   beyond what the user asked (§10.5). Never extract the archive into the user's
   working directory as a side effect — `--output-dir` writes only `.java` files
   into the tree the user approved.
4. Run — choose the subcommand by input shape:

   ```text
   Executable: classveil
   Arguments:  decompile  jar        <PATH.jar>   --timeout 600 --output json
   ```

   ```text
   Executable: classveil
   Arguments:  decompile  directory  <PATH-dir>   --timeout 600 --output json
   ```

   Add `-o <DEST_DIR>` (user-approved) to drop the recovered sources there and
   `--require-complete` only if the user explicitly needs all-or-nothing. Size
   `--timeout` to the class count: the bound is honoured **between classes**, so a
   budget shorter than one class's work yields exit 6 with nothing written.

5. The command returns `data.status`, `data.classes`, `data.units` and the
   `data.exported_*` fields exactly as in
   [decompile-class.md](decompile-class.md). Branch on run status the same way.

6. Continue into [analyze-results.md](analyze-results.md) — for an archive, read
   the `classes` roll-up first; only drill into the classes whose units are
   missing or whose diagnostics say Partial/Unsupported/Failed. A single recovered
   class is **not** evidence the whole archive recovered.

## Safety

- Honour `ResourceLimited` (exit 7) — reduce the scope rather than retrying the
  same input unchanged.
- Report `rejected_entries` and scan warnings as part of the result, not silently.
- `data.export_skipped` is where a name collision shows up: two classes that
  collapse onto the same file name mean one file was **not** written. Quote the
  count and the names.
- `units` is complete but can be long; summarise the counts first and name files
  only for the classes the user cares about.
