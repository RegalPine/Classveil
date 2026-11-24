# Workflow Guide

How to pick and run a Classveil workflow. Each numbered workflow file under
`workflows/` is the executable form of one row here.

## Choosing a workflow

| User goal | Mode | Workflow file |
|---|---|---|
| Inspect a class file | Inspect | [inspect-input.md](../workflows/inspect-input.md) |
| Inspect a JAR / ZIP | Inspect | [inspect-input.md](../workflows/inspect-input.md) |
| Recover source for one class | Decompile | [decompile-class.md](../workflows/decompile-class.md) |
| Recover source for a JAR / directory | Decompile | [decompile-archive.md](../workflows/decompile-archive.md) |
| Explain results / structure | Analyze | [analyze-results.md](../workflows/analyze-results.md) |
| Troubleshoot a failed/partial task | Analyze | [inspect-diagnostics.md](../workflows/inspect-diagnostics.md) |
| Get source / reports onto disk | Decompile/Analyze | [export-artifacts.md](../workflows/export-artifacts.md) |

## Common analysis template (§12.1)

1. Confirm the CLI is present and the version is compatible (`version`, `doctor`).
2. Resolve or create a Project; remember its `id`.
3. Inspect the input; read the scan for entry/class/warning counts.
4. Match the mode to what the user asked for — do **not** silently escalate to a
   full archive decompile.
5. Submit a task only when source/analysis is actually wanted.
6. Save the returned Task ID; poll status with bounded backoff until terminal.
7. Read the result summary first, then drill into specific classes/methods.
8. Read diagnostics for anything Partial/Unsupported/Failed before concluding.
9. Export artifacts only to a user-approved location.
10. Write an evidence-backed report.

## Cost & scope discipline

- Before a large archive/directory decompile, tell the user the expected scope
  (entry count, class count, warnings from the inspect step) and its cost, and
  get confirmation. Never widen the scope the user specified (§7.3, §10.5).
- Inspect never submits a decompilation task.
- Prefer `result inspect` summaries over dumping every method.

## Task lifecycle rules (§8)

- **Submit** → persist `task_id`, input id, option summary, submit time.
- **Query** → poll by task id; only read details on state change; bounded
  backoff; never an unbounded loop.
- **Cancel** → `task cancel` *requests* cancellation; report the status the CLI
  returns, not the request. A `Cancelling` task is not yet `Cancelled`.
- **Retry** → only when the CLI/application policy allows it; a Completed task
  is not retryable. Check the original terminal state, error retryability, input
  validity and duplicate-execution risk first; get user confirmation before
  re-running something expensive. Never auto-loop retries.

## Reporting template (§12.2)

A final report should follow this section order; every number, status, score and
diagnostic must come from a real query, never from the template:

```
1. Analysis Scope
2. Input Summary
3. Task Information
4. Recovery Summary
5. Class and Method Results
6. Fidelity Assessment
7. Source Quality Assessment
8. Diagnostics
9. Unsupported or Partial Areas
10. Conclusions
11. Recommended Next Steps
```

Tag each conclusion with its evidence (Task ID, Class ID, Method ID,
Diagnostic ID, Artifact ID, Source Location, bytecode offset where present) and
label whether it is an objective CLI fact, a Classveil conclusion, an Agent
interpretation, or an unconfirmed inference (§12.3).
