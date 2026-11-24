# Result Interpretation

The rules for explaining what Classveil recovered. The overriding principle:
**an explanation is only as strong as the CLI field it cites.** Never let a
command's `success` be read as "the source is complete and correct".

## Recovery status → how to explain it (§9.1)

| Status | Where it appears | How to describe it |
|---|---|---|
| `Complete` | task / result / class | The recovery *scope* finished. It does **not** mean the text matches the original source. |
| `CompleteWithWarnings` | task | Completed, but non-fatal issues exist — read the diagnostics. |
| `Partial` | task / result / class | Only part recovered. You **must** name what is missing or uncertain. |
| `Unsupported` | result / class | A construct/semantic this version cannot handle. Not a success. |
| `Failed` | task / result | Recovery failed; investigate via diagnostics before saying anything about the code. |
| `Cancelled` | task | The task was stopped; never present it as a complete result. |
| `Skipped` | class | Deliberately not processed. |

## Reading counts faithfully (§ DT-010 discipline)

From `result inspect`, `summary` separates class-level and method-level counts
(`total_classes`, `completed_classes`, `partial_classes`, `unsupported_classes`,
`failed_classes`, `skipped_classes`, and the parallel `*_methods`). Report them
verbatim. Do not:

- collapse Partial into Failed (they are different — Partial recovered something),
- promote Unsupported into a success,
- infer the whole JAR is fine because one method recovered,
- infer a whole class is fine because one method is `Complete`.

## Fidelity vs Quality — two separate axes (§9.2)

Never present them as one number.

**Source Fidelity** — is the *meaning* preserved:
- control flow, data flow, exception behaviour,
- type and variable binding trustworthiness,
- Java semantics retained,
- bytecode provenance completeness.

**Source Quality** — is the *text* pleasant/maintainable:
- readability, structural completeness, naming quality,
- formatting/layout, compile-verification result, maintainability.

A high Quality score does **not** imply high Fidelity. A generated file that
compiles is **not** proof of semantic equivalence with the original program.

## Variable names & source truthfulness (§9.3)

Distinguish, and say which is which:

- names kept from original Debug Metadata (trustworthy),
- names inferred from bytecode/context (Classveil's invention),
- Class/Method recovery naming,
- synthetic-structure display names.

Never present an inferred name as if it were the original source identifier. If
the CLI output does not evidence that a name came from debug info, call it
inferred.

## Quality conclusion template (§9.4)

Use a structure like this, but every value must come from a real query:

```
Recovery status: Partial

Source Fidelity: <result + evidence summary, citing class/method ids>
Source Quality:  <result + evidence summary>

Key limitations:
- <e.g. some control flow could not be reliably structured>
- <e.g. several local variable names are inferred>
- <e.g. some methods' exception structures are only partly recovered>

Suggested next steps:
- inspect the diagnostics for the affected methods
- cross-check against the bytecode / IR artifacts
```

This is a phrasing template only; it is invalid unless each bullet is backed by
actual `result` / `diagnostic` / `artifact` output.
