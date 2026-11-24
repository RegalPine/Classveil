# Workflow: Analyze Results

Mode: **Analyze**. Goal: read and explain a finished task's recovery along the
Task → Class → Method → Source → Diagnostics → Quality hierarchy (§7.5).

## Steps

1. You need a `<TASK_ID>` (from a prior decompile, or `task list --project
   <PROJECT_ID>`).

2. Read the authoritative structured summary:

   ```text
   Executable: classveil
   Arguments:  result  inspect  --task  <TASK_ID>  --output  json
   ```

   From `data`:
   - `status` — overall result status (Complete / Partial / Unsupported / …);
   - `summary` — class-level and method-level counts; quote them verbatim;
   - `class_results[]` — per class: `class_name`, `status`,
     `method_summary`, `diagnostics`, `quality`, `artifacts`.

3. Expand on demand, never all at once:
   - `result list --task <TASK_ID> --output json` for a lighter class view;
   - open a specific class/method only when the summary flags it.

4. For source of a class, use [export-artifacts.md](export-artifacts.md) or the
   artifact reference; source is a `SourceCode` artifact.

5. For anything Partial / Unsupported / Failed, cross-read diagnostics:
   [inspect-diagnostics.md](inspect-diagnostics.md).

6. Assess Fidelity and Quality **separately** and explain each with the numbers
   and evidence you just read — see
   [result-interpretation.md](../references/result-interpretation.md).

## Rules

- Command `status: success` ≠ complete recovery. The result `status` and
  `summary` are what describe completeness.
- Do not infer whole-class or whole-archive recovery from one method.
- Report counts exactly: never collapse Partial into Failed, never promote
  Unsupported to success.
- Cite the evidence (Task/Class/Method/Diagnostic/Artifact ids) behind every
  claim, and label objective facts vs. Classveil conclusions vs. your own
  inference (§12.3).
