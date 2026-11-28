# Diagnostic Reference

Diagnostics explain *why* a run is what it is. They are the evidence layer for any
Partial / Failed claim. A one-shot run carries its findings **inside its own
envelope** (`data.diagnostics`) — there is nothing stored to query afterwards, so
"inspect the diagnostics" always means "read the run you just made" (or make it
again). (M6-WF-07 revision.)

## Reading order (§7.6)

1. Read `data.status` and `data.classes` — the shape of the outcome.
2. Read `data.diagnostics[]` filtered to `Warning` and `Error` — those are what
   explain a shortfall.
3. Tie each one to its `class_id` and to the generated file in `data.units[]`.
4. Use `bytecode_offset` to point at the instruction when the stage reports one, and
   the exported `.java` text to point at the code the user will read.
5. Quote the `code` and the `message`; add your own reading only as a labelled
   inference (§12.3).

## The record (real, from `data.diagnostics[]`)

```jsonc
{
  "code": "CV-RCV-VAR-006",     // stable CV-RCV-* rule id (never invented here)
  "severity": "Warning",        // Trace | Info | Warning | Error | Fatal
  "message": "Color.values:()[LColor; has no LocalVariableTable; local variables are left unrecovered (§11.1, AC-021)",
  "class_id": "Color",          // always present
  "method_id": null,            // set only when the finding is method-scoped
  "stage": "var",               // the recovery stage that raised it
  "bytecode_offset": null       // set only when the stage recorded one
}
```

These seven keys are the whole record. There is no `id`, no `category`, no
`evidence[]` with a confidence field and no `status: active|resolved|suppressed` —
an earlier version of this document described stored diagnostic rows, and the
one-shot surface does not emit them. Do not cite fields that are not there.

## Severity

| Severity | Meaning | Handling |
|---|---|---|
| `Trace` | auxiliary analysis detail | ignore in the summary |
| `Info` | normal but noteworthy | mention when it explains a gap |
| `Warning` | a risk or an incomplete result | surface it; usually the reason for `Partial` |
| `Error` | this unit could not complete normally | surface it; blocks any "complete" claim |
| `Fatal` | the run cannot continue | escalate; the run is usually `Failed` |

Severity is **per finding, not per code**: `CV-RCV-VAR-006` appears as `Warning`
when a whole method has no `LocalVariableTable` and as `Info` when one slot lacks an
entry. Never hard-code "code X is a warning".

## Codes seen in this project's corpus

| Code | Stage | What it says |
|---|---|---|
| `CV-RCV-VAR-006` | `var` | locals are unrecovered / a slot has no name, so names are **inferred** |
| `CV-RCV-VAR-002` | `var` | a slot's lifetime overlaps two variables — binding is ambiguous |
| `CV-RCV-EXC-003` | `exc` | a catch-all handler was preserved, not inferred as `finally` |
| `CV-RCV-EXC-010` | `exc` | re-throw and wrapped throw cannot be distinguished |
| `CV-RCV-CTRL-001` | `ctrl` | control flow of a region is inconsistent/incomplete, so it could not be structured |
| `CV-RCV-GEN-001` | `gen` | source was generated with unknown nodes preserved as comments |
| `CV-RCV-ORCH-002` | `orch` | class parsing failed (carries the upstream reason verbatim) |
| `CV-RCV-ORCH-003` | `orch` | one method has no recoverable body (abstract/native); declaration preserved |
| `CV-RCV-ORCH-006` | `orch` | the class recovered with approximate content and no stage finding was recorded — the aggregation says so instead |

`CV-RCV-ORCH-006` is the clearest case of the status trap: its message literally
reads *"AST Partial, generation Complete"*, which is why a unit can be `Completed`
while the class is `Partial`. The authoritative code list lives in
`docs/engineering/error-codes.md`; new codes are additive.

## Interpretation rules

- A `Warning` on a class is usually the concrete reason its status is `Partial`.
  Quote it — do not paraphrase it into "some issues".
- An `Error`/`Fatal` means you cannot claim success for that unit; say so.
- `data.diagnostics` is complete for the run; no page, no `has_more`, no `--limit`.
- Never invent a diagnostic code, message or count. If `data.diagnostics` is empty
  and the run is still `Partial`, the run reported **no** explanation — say that
  rather than fabricating one.
- Findings repeat: the same rule can fire once per method and once for the class.
  Report distinct causes, not row counts.

## Streaming and keeping a record

Under `--output jsonl`, each finding is also one stdout line as
`{"type":"diagnostic","code":…,"severity":…,"message":…}` while the run works, so a
long job can be explained before it finishes; the full record is still the final
envelope's `data.diagnostics`.

There is no `diagnostic export`. To keep a durable record, save the run's JSON, or
export the sources with `-o` and cite `run_id` plus the codes in the report.
