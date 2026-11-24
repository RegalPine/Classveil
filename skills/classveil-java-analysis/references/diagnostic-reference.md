# Diagnostic Reference

Diagnostics explain *why* a result is what it is. They are the evidence layer
for any Partial / Unsupported / Failed claim. Query them before you explain a
recovery gap.

## Reading order (§7.6)

1. `diagnostic count --task <ID>` — get the severity distribution first.
2. `diagnostic list --task <ID> --severity warning,error` — filter; never pull
   everything unfiltered into context.
3. `diagnostic show <ID>` — open the specific finding, its `location` and
   `evidence`.
4. Follow `evidence[].reference` / `context.artifact_id` to the relevant
   artifact only when needed.
5. Use `location.source_span` / `location.line` to tie a finding to generated
   source; use `location.bytecode_offset` to tie it to bytecode.

`--severity` accepts comma-separated values: `trace,info,warning,error,fatal`.

## Severity (§9.1 mapping)

| Severity | Meaning | Agent handling |
|---|---|---|
| `trace` | auxiliary analysis detail | usually ignore in the summary |
| `info` | normal but noteworthy | mention only if relevant |
| `warning` | a risk or an incomplete result | surface it; likely explains Partial |
| `error` | the unit could not complete normally | surface it; blocks a "complete" claim |
| `fatal` | the task / critical path cannot continue | escalate; task likely Failed |

## Diagnostic fields (real, from `diagnostic show` / `list`)

```jsonc
{
  "id": "…",
  "code": { "…": "…" },        // the rule that fired (has a stable Display form)
  "severity": "warning",
  "category": "SourceRecovery", // Input | ClassParsing | JvmSemantic | ControlFlow |
                                // DataFlow | TypeAnalysis | SourceRecovery |
                                // SourceGeneration | QualityAssessment | Artifact |
                                // Task | Configuration
  "title": "…",
  "message": "…",
  "origin": { "component": "…", "component_version": "…", "rule_version": "…" },
  "context": {
    "task_id": "…", "result_id": "…", "class_id": "…",
    "method_id": "…", "stage_id": "…", "artifact_id": "…"
  },
  "location": {
    "class_name": "…", "method_name": "…", "method_descriptor": "…",
    "bytecode_offset": 42, "source_span": { "…": "…" }, "line": 17
  },
  "evidence": [
    { "evidence_type": "…", "description": "…", "reference": "…", "confidence": "…" }
  ],
  "status": "active",           // active | resolved | suppressed
  "fingerprint": "…",           // dedup key
  "created_at": 1795493402123,
  "version": 0
}
```

## Interpretation rules

- A `warning` on a class/method is usually the concrete reason the status is
  `Partial`. Quote it — do not paraphrase it into "some issues".
- An `error`/`fatal` means you cannot claim success for that unit; say so.
- `status: resolved/suppressed` diagnostics are historical context, not current
  blockers — reflect that.
- `evidence[].confidence` qualifies how sure Classveil is; a low-confidence
  piece of evidence is an *inference*, label it as such (§12.3).
- Never invent a diagnostic code, message or count. If `count.total` is 0,
  there is nothing to cite — do not fabricate an explanation.

## Exporting

`diagnostic export --task <ID> --format json|jsonl|text [--output-file <PATH>]`
publishes a report artifact (cite its `artifact_id`) and optionally writes it to
a file. Use this for a full record; use `list`/`show` for interactive reading.
