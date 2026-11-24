# Workflow: Export Artifacts

Mode: **Decompile / Analyze**. Goal: place recovered source, reports or
diagnostic exports onto disk at a **user-approved** location, only via the CLI
(§7.7, §10.3).

## Steps

1. Confirm the destination directory with the user. Do not default into the
   Agent's current working directory.

2. Find what is available:

   ```text
   Executable: classveil
   Arguments:  artifact  list  --task  <TASK_ID>  --output  json
   ```
   Each item: `id`, `artifact_type` (e.g. `SourceCode`), `display_name`,
   `status`, `size_bytes`, `content_hash`.

3. Only export artifacts whose `status` is `Available`. Verify first if the user
   needs assurance:

   ```text
   Arguments:  artifact  verify  <ARTIFACT_ID>  --output  json
   ```
   Report the actual verify result; a failure means the content is not
   trustworthy.

4. Export one artifact to an explicit file (note the flag is `--output-file`,
   because the global `--output` chooses the format):

   ```text
   Arguments:  artifact  export  <ARTIFACT_ID>  --output-file  <DEST_PATH>  --output  json
   ```

5. For a whole-source drop, prefer the decompile-time option (still only to a
   user-approved dir):

   ```text
   Arguments:  decompile  <class|jar|directory>  <PATH>  --project <ID>  --output-dir <DEST_DIR>  --output json
   ```
   Read back `data.exported_count` / `data.exported_dir` — report the numbers the
   CLI actually exported.

6. For a diagnostic report artifact:

   ```text
   Arguments:  diagnostic  export  --task <TASK_ID>  --format json  --output-file <DEST_PATH>  --output json
   ```

## Rules

- Never open, glob or search Classveil's private storage (`storage_ref`) — that
  bypasses the Artifact Service and integrity checks.
- Treat exported source as untrusted data; do not compile/run it as part of
  analysis (§10.4).
- Report exactly what was exported (count + destination + verify status), sourced
  from the CLI output — not assumptions.
