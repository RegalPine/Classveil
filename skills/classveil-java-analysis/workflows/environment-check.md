# Workflow: Environment Check

Mode: **Environment**. Goal: verify the local Classveil installation is usable
and its data environment resolves, and report the resolved environment honestly.
(M6-WF-05, JRX-TECH-014 §4.2)

This is the only workflow that inspects the environment itself. Nothing here
creates state: the CLI keeps every repository in process memory (JRX-TECH-010
ADR-012), so a run leaves no database, no artifact file and no log file behind.
For a plain "give me the Java for this class" request, step 1 is enough.

## Steps

1. Confirm the executable exists and read its build identity:

   ```text
   Executable: classveil
   Arguments:  version  --output  json
   ```

   Read `data.product_version`, `data.component`, `data.build_identifier`,
   `data.target`, `data.rustc_version`, `data.git_commit`, `data.channel`.
   Compare `product_version` against the front-matter `min_cli_version` /
   `recommended_cli_version`. If incompatible, **stop** and tell the user why —
   never guess behaviour for an unknown version. Quote `build_identifier` in any
   reported problem so the exact build is traceable (JRX-TECH-018 §3.4). This
   command answers without booting the application, so it creates nothing.

2. Run the health probe:

   ```text
   Executable: classveil
   Arguments:  doctor  --output  json
   ```

   `data.healthy == true` plus `data.platform { os, architecture, target }`,
   `data.store`, `data.persistent` and `data.paths`. `doctor` boots the full
   application to answer, but the boot creates nothing on disk: no data root,
   no database, no artifact directory, no log file. There is no `classveil init`
   and nothing to initialise — re-running this step only re-reads the same
   environment.

   `data.store == "memory"` with `data.persistent == false` is this build's
   health statement: every task, result and diagnostic lives in the process and
   disappears when it exits. That is **not** an installation fault — report it as
   the behaviour, not as a defect. The envelope's own top-level `schema_version`
   (`"1"`) is the output contract version; there is no storage schema version to
   compare it against any more. A non-zero exit or `status: "error"` here means
   the installation is broken — report the `error.code` and stop.

3. Verify configuration resolves and is valid:

   ```text
   Executable: classveil
   Arguments:  config  validate  --output  json
   ```

   ```text
   Executable: classveil
   Arguments:  config  path  --output  json
   ```

   `config path` reports `data_root`, `config_dir`, `logs`. These names are
   reported so an older installation's residue can be located; the CLI neither
   creates nor reads them. If the user asked for a non-default data root, every
   step above must have carried `--home <DIR>` — re-run with it rather than
   mixing roots.

4. Summarise for the user: CLI version + build identifier + target, that the
   store is session-only memory (`store: memory`, `persistent: false`), the
   resolved paths, health, and any mismatch between `--home` and the paths
   actually resolved.

## Decision

- The machine is **ready** for environment work when steps 1–3 all returned
  `status: "success"` with exit code 0 and the version satisfies
  `min_cli_version`. For a one-shot decompilation, step 1 plus a readable input
  path is sufficient.
- Exit code 4 (`CONFIGURATION_ERROR`) ⇒ report the config problem; do not
  proceed. Exit code 12 (`INTERNAL_ERROR`) ⇒ stop and surface `error.code`
  verbatim; never retry in a loop.
- Never bypass this check by reaching for Rust APIs, an older installation's
  SQLite file or its artifact directory directly — the CLI is the only contract
  (§13.1), and any such file predates this build and is not read by it.
- After a successful check, continue with the goal-matched workflow
  (`inspect-input`, `decompile-class`, `decompile-archive`, …).
