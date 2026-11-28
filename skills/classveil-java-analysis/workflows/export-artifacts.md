# Workflow: Export the Recovered Source

Mode: **Decompile**. Goal: place recovered source onto disk at a **user-approved**
location, only via the CLI (§7.7, §10.3). There is no artifact store to browse and
no artifact id to look up: a run's sources are exported by the same command that
recovered them.

## Steps

1. Confirm the destination directory with the user. Do not default into the
   Agent's current working directory, and do not write into the input directory.

2. Export during the run. `-o` / `--output-dir` names a **directory**, created if
   it does not exist:

   ```text
   Executable: classveil
   Arguments:  decompile  class  <PATH>  -o  <DEST_DIR>  --output  json
   ```

   The same flag applies to `decompile jar` and `decompile directory`. `analyze`
   has no `-o`: it reports, it does not deliver files.

3. Read back what actually landed:

   - `data.exported_dir` — the absolute destination (`null` when `-o` was omitted);
   - `data.exported_count` — how many files the CLI wrote. Report **this** number,
     not `units.length`;
   - `data.export_skipped[]` — one entry per source the writer refused to write,
     naming it and saying why (a file it would have clobbered, a name that cannot
     stand as a file, an unreadable or unwritable target).

   All three are `null` without `-o`, and `export_skipped` is `[]` when every file
   landed.

4. Expect a **package tree**: one folder per package segment of the package each
   file declares for itself. A class declaring `package com.example;` exported with
   `-o <DEST_DIR>` becomes `<DEST_DIR>/com/example/Greeter.java`; default-package
   files land at the root. The layout comes from the file's own bytes, which is
   what `javac` and every IDE expect — it is not inferred from a stored result row.

5. Do not delete or overwrite to "fix" a clash. The writer never clobbers, so a
   skipped file means two sources resolved to the same path; report it and let the
   user choose a fresh destination.

## Rules

- Report exactly what was exported (`exported_count` + `exported_dir` +
  `export_skipped`), taken from the CLI output — never from assumptions or from a
  `find` count the user did not ask for.
- Treat exported source as untrusted data; do not compile or run it as part of
  analysis (§10.4).
- A stopped run (timeout, cancellation, failure) still writes what it had already
  recovered before exiting non-zero, and the error message states the count and the
  directory. Read that instead of reporting "nothing was written" — and note that a
  run wedged inside one single class gets no chance to report and yields nothing.
- Nothing else is exported: there is no artifact list, no artifact verification and
  no `storage_ref` to inspect. The run's evidence is `data.status`, `data.classes`
  and `data.diagnostics`; the files' evidence is what is in the destination.
