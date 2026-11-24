# Workflow: Inspect Diagnostics

Mode: **Analyze**. Goal: explain *why* a task/class/method is Partial,
Unsupported or Failed, using diagnostics (§7.6).

## Steps

1. Get the shape first — do not pull every diagnostic:

   ```text
   Executable: classveil
   Arguments:  diagnostic  count  --task  <TASK_ID>  --output  json
   ```
   `data` gives `{ total, fatal, error, warning, info, trace }`. If `total` is 0
   there is nothing to cite — do not invent an explanation.

2. Filter to the important severities:

   ```text
   Arguments:  diagnostic  list  --task <TASK_ID>  --severity warning,error  --limit 50  --output json
   ```
   Page with `--limit`; stop when `data.has_more` is false.

3. Open the specific finding:

   ```text
   Arguments:  diagnostic  show  <DIAGNOSTIC_ID>  --output  json
   ```
   Read `category`, `title`, `message`, `context` (task/class/method ids),
   `location` (`bytecode_offset`, `source_span`, `line`), and `evidence[]`
   (with `reference` and `confidence`).

4. If evidence points at an artifact, open it *through the CLI*:
   `artifact show <ID>` / `artifact export <ID> --output-file <PATH>` (see
   [export-artifacts.md](export-artifacts.md)). Never touch `storage_ref`.

5. Use `location.source_span` / `line` to tie the finding to the generated
   source, and `bytecode_offset` to tie it to bytecode.

6. Explain each problem with the exact diagnostic `code`/`message` and its
   `evidence[].confidence` — see
   [diagnostic-reference.md](../references/diagnostic-reference.md).

## Rules

- Never load all diagnostics unfiltered.
- Quote the diagnostic; do not paraphrase a `warning` into "some issues".
- Low-`confidence` evidence is an inference — say so.
- Optionally produce a durable record:
  `diagnostic export --task <TASK_ID> --format json [--output-file <PATH>]`
  and cite the returned `artifact.artifact_id`.
