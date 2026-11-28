# Result Interpretation

The rules for explaining what Classveil recovered. The overriding principle:
**an explanation is only as strong as the CLI field it cites.** Never let a
command's `success` be read as "the source is complete and correct".

## The four axes (§9.1)

| Axis | Where | Values |
|---|---|---|
| Command | envelope `status` | `success` \| `partial` \| `error` |
| Run | `data.status` | `Completed` \| `CompletedWithWarnings` \| `Partial` \| `Failed` \| `Cancelled` \| `ResourceLimited` |
| Class | `data.classes` | `{ total, completed, partial, failed }` |
| Unit | `data.units[].status` | `Completed` \| `Partial` \| `Failed` \| `Cancelled` |

Each axis answers a different question, and every one of them can disagree with the
one above:

- `status: success` + `data.status: Partial` is normal — the command did its job and
  the recovery fell short. You must still name what is missing.
- A **unit** `Completed` means its Java text was *generated*, not that the class
  recovered cleanly. The **class** count is the fidelity signal.
- `Unsupported` and `Approximate` recovery **collapse into `Partial`** in this
  envelope: there is no `unsupported` bucket in `data.classes` and a unit never
  reports `Unsupported`. So never say "nothing was unsupported" because the word is
  absent — read the diagnostics.
- `ResourceLimited` and `Cancelled` are not failures of the input; report the ceiling
  or the stop, and never present either as a complete result.

## Reading counts faithfully

`data.classes` is the only whole-input figure: `total`, `completed`, `partial`
(including unsupported), `failed`. Quote them verbatim. Do not:

- collapse Partial into Failed (they are different — Partial recovered something),
- promote Unsupported into a success, or treat its absence as proof none existed,
- infer the whole JAR is fine because one file recovered,
- infer a whole class is fine because one method looks right,
- divide `units.length` by `classes.total` to get a "rate": the two count different
  populations (`java8` reports 18 classes and 19 units).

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

A high Quality result does **not** imply high Fidelity. A generated file that
compiles is **not** proof of semantic equivalence with the original program. The
one-shot envelope carries no numeric quality score at all — quality claims must cite
the source text and the diagnostics, not a number that is not there.

## Variable names & source truthfulness (§9.3)

Distinguish, and say which is which:

- names kept from original Debug Metadata (trustworthy),
- names inferred from bytecode/context (Classveil's invention),
- synthetic-structure display names.

A `CV-RCV-VAR-006` diagnostic (stage `var`) is the CLI telling you the second
category is in play: the input carried no `LocalVariableTable`, so those locals are
**not** the original identifiers. Never present an inferred name as if it were the
source name; if the output does not evidence debug info, call it inferred.

## Conclusion template (§9.4)

Use a structure like this, but every value must come from a real run:

```
Run status:    Partial   (classes: total 18 / completed 8 / partial 10 / failed 0)

Source Fidelity: <result + evidence, citing class_id and diagnostic codes>
Source Quality:  <result + evidence, from the generated text itself>

Key limitations:
- <e.g. some control flow could not be reliably structured>
- <e.g. several local variable names are inferred (CV-RCV-VAR-006)>
- <e.g. two classes produced no generated file at all>

Suggested next steps:
- re-run the affected classes alone with a larger --timeout
- read the exported source against the bytecode offsets the diagnostics name
```

This is a phrasing template only; it is invalid unless each line is backed by actual
`data.classes` / `data.units` / `data.diagnostics` output from the run cited.
