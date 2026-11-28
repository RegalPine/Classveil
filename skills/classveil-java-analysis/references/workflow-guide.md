# Workflow Guide

How to pick and run a Classveil workflow. Each numbered workflow file under
`workflows/` is the executable form of one row here.

## Choosing a workflow

| User goal | Mode | Workflow file |
|---|---|---|
| Verify the installation / first use | Environment | [environment-check.md](../workflows/environment-check.md) |
| Look at a class file | Inspect | [inspect-input.md](../workflows/inspect-input.md) |
| Look at a JAR / ZIP / directory | Inspect | [inspect-input.md](../workflows/inspect-input.md) |
| Recover source for one class | Decompile | [decompile-class.md](../workflows/decompile-class.md) |
| Recover source for a JAR / directory | Decompile | [decompile-archive.md](../workflows/decompile-archive.md) |
| Explain results / structure | Analyze | [analyze-results.md](../workflows/analyze-results.md) |
| Troubleshoot a failed or partial run | Analyze | [inspect-diagnostics.md](../workflows/inspect-diagnostics.md) |
| Get the source onto disk | Decompile | [export-artifacts.md](../workflows/export-artifacts.md) |

## Common analysis template (§12.1)

1. Confirm the CLI is present and the version is compatible (`version`).
2. Inspect the input; read the entry/class/warning counts before promising anything.
3. Match the mode to what the user asked for — do **not** silently escalate to a
   full archive decompilation.
4. State the scope and cost of a large run and get confirmation before starting it.
5. Run `decompile … -o <DIR>` (source wanted) or `analyze … --profile …`
   (explanation wanted). One command, one envelope, one terminal state.
6. Read `data.classes` first, then the units and diagnostics that matter.
7. Explain Fidelity and Quality separately, with the numbers just read.
8. Write an evidence-backed report.

## Cost & scope discipline

- Before a large archive/directory run, tell the user the expected scope (entry
  count, class count, warnings from the inspect step) and its cost, and get
  confirmation. Never widen the scope the user specified (§7.3, §10.5).
- Inspect never decompiles, never writes and never costs a recovery run.
- Size `--timeout` to the input: the bound is tested **between classes**, so a
  budget shorter than one class's work produces exit 6 and no output at all.
- Prefer `data.classes` summaries over dumping every unit's text into context.

## Run lifecycle rules

A decompilation is a command, not a job:

- **No submission step.** There is no project to create, no input to register and
  no task to wait for. The command blocks until the run is terminal, so a poll loop
  is impossible by construction.
- **No cross-process memory.** Nothing survives the process: `run_id` correlates the
  streamed events of *this* run, it is not a handle for a later query. Re-running
  the same command is how you "look up the previous result" — say so honestly.
- **Stopping** means `--timeout`; the CLI cancels the run and exits 6. There is no
  `task cancel` request whose success must be double-checked, and no `Cancelling`
  limbo: `data.status` is `Cancelled` or the command already returned an error.
- **Retry** only when the failure was transient (an unreadable path, a too-small
  `--timeout`). Re-running a `Failed` run unchanged produces the same answer; get
  user confirmation before re-running something expensive. Never auto-loop retries.
- **Nothing is persisted** by a decompilation: no data root is opened or created, so
  `--home` has no effect on `inspect`/`decompile`/`analyze`.

## Reporting template (§12.2)

A final report should follow this section order; every number, status and
diagnostic must come from a real run, never from the template:

```
1. Analysis Scope
2. Input Summary
3. Command & Options (the exact argv, plus run_id)
4. Recovery Summary (classes roll-up)
5. Generated Files (units: file, package, status, lines)
6. Fidelity Assessment
7. Source Quality Assessment
8. Diagnostics
9. Partial Areas and What Was Not Recovered
10. Conclusions
11. Recommended Next Steps
```

Tag each conclusion with its evidence (`run_id`, `class_id`, unit file, diagnostic
code, bytecode offset where present, exported file path) and label whether it is an
objective CLI fact, a Classveil conclusion, an Agent interpretation, or an
unconfirmed inference (§12.3).
