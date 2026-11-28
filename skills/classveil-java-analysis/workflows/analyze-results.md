# Workflow: Analyze Results

Mode: **Analyze**. Goal: read and explain what a run recovered, along the
Run → Class → Unit (file) → Diagnostics hierarchy (§7.5). A one-shot run carries
its own answer: there is no stored result to re-open, so the evidence you cite is
the envelope you just read.

## Steps

1. Choose the profile. It is a **closed enum** mapped to fixed pipeline options:

   | Profile | Does |
   |---|---|
   | `quick` | analysis only — **no Java source is generated**, so `data.units` comes back empty while `data.classes` still reports the roll-up |
   | `standard` | source + quality report (the default) |
   | `deep` | adds the bytecode-to-source map |

   ```text
   Executable: classveil
   Arguments:  analyze  class  <PATH>  --profile standard --output json
   ```

   For an archive or a directory use `analyze jar` / `analyze directory`, and add
   `--timeout 600` sized to the class count. `analyze` never exports; when the
   user wants the files on disk, use
   [export-artifacts.md](export-artifacts.md) instead. An unknown profile name is
   rejected with exit 2 — never guess one.

2. Read the envelope `data`:

   - `status` — the run's terminal state; quote it verbatim;
   - `classes { total, completed, partial, failed }` — the counts to report, and
     the only whole-input fidelity figure;
   - `units[{ file, package, status, lines }]` — one entry per generated file;
   - `diagnostics[]` — the findings behind anything that is not clean.

3. Expand on demand, never all at once: re-run `analyze` scoped to the single
   class the user is asking about rather than re-running the whole archive.

4. For anything Partial / Unsupported / Failed, cross-read the findings:
   [inspect-diagnostics.md](inspect-diagnostics.md).

5. Assess Fidelity and Quality **separately** and explain each with the numbers
   and evidence you just read — see
   [result-interpretation.md](../references/result-interpretation.md).

## Rules

- Command `status: success` ≠ complete recovery. `data.status` and the `classes`
  counts are what describe completeness.
- A unit `status: "Completed"` means its Java text was **generated**; it does not
  mean the class recovered cleanly. Class status is the fidelity signal, and
  `unit.status` ≠ `class.status`.
- Do not infer whole-class or whole-archive recovery from one file.
- Report counts exactly: never collapse Partial into Failed, never promote
  Unsupported to success.
- `units.length` and `classes.total` are **different populations** and neither
  bounds the other: the `java8` corpus reports 18 classes and 19 units, because
  the engine groups sources per compilation unit while member classes fold into
  their enclosing class. Never divide one count by the other to get a "rate".
- `analyze` stores nothing. Citing "the previous run" means re-running it — state
  that honestly — or reading the sources the user kept from an export.
- Cite the evidence (`run_id`, `class_id`, unit file, diagnostic code) behind every
  claim, and label objective facts vs. Classveil conclusions vs. your own
  inference (§12.3).
