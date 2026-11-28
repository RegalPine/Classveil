# Workflow: Inspect Diagnostics

Mode: **Analyze**. Goal: explain *why* a run, class or generated file is Partial,
Unsupported or Failed, using diagnostics (§7.6). Diagnostics travel **inside the
run's own envelope** — `data.diagnostics` — because a one-shot run stores nothing
that could be queried afterwards.

## Steps

1. Run the command whose outcome you are explaining and read
   `data.diagnostics[]`:

   ```text
   Executable: classveil
   Arguments:  decompile  class  <PATH>  --output  json
   ```

   Each entry is
   `{ code, severity, message, class_id, method_id, stage, bytecode_offset }`.

   - `severity` — `Fatal` | `Error` | `Warning` | `Info` | `Trace`;
   - `class_id` / `method_id` — may be `null`, and the same finding can appear once
     at class level and once at method level: count *findings*, not rows;
   - `stage` — which recovery stage raised it (`var` = local-variable recovery);
   - `bytecode_offset` — the instruction it was raised at, when the stage reports one.

2. Filter to what matters yourself: `Warning` and above explain a `Partial`,
   `Info`/`Trace` usually do not. There is no `--severity`/`--limit` flag any more,
   so select in the JSON you already have.

3. Tie each finding to the source it affects: `class_id` → the matching entry in
   `data.units[]` (`file`, `package`, `lines`); `method_id` → the method signature
   inside that file; `bytecode_offset` → the bytecode position.

4. Read the findings together with `data.classes`: `partial > 0` alongside a
   `CV-RCV-VAR-006`-style warning is the honest shape of *"the code is readable,
   the names are inferred"*.

5. Explain each problem with the exact diagnostic `code`/`message` and what it does
   *not* claim — see
   [diagnostic-reference.md](../references/diagnostic-reference.md).

## Rules

- `data.diagnostics` is complete for the run: no page, no `has_more`. If it is
  empty while the run is still `Partial`, say the run reported no explanation
  rather than inventing one.
- Quote the diagnostic; do not paraphrase a `warning` into "some issues".
- Missing debug information (`LocalVariableTable`) means names are **inferred** —
  an inference, not a recovered original.
- With `--output jsonl` each diagnostic is also streamed as its own
  `{ "type": "diagnostic", … }` line between `task_started` and `task_completed`,
  so a long run can be explained while it works.
- A durable record means keeping the run's JSON (`--output json` on stdout) or the
  exported sources under `--output-dir`; there is no `diagnostic export`.
