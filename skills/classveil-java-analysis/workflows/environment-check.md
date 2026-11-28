# Workflow: Environment Check

Mode: **Environment**. Goal: verify the local Classveil installation is usable
and its data environment resolves, and report the resolved environment honestly.
(M6-WF-05, JRX-TECH-014 §4.2)

This is the only workflow that concerns the persisted environment. Decompilation
runs one-shot: `inspect`, `decompile` and `analyze` never open or create the data
root. For a plain "give me the Java for this class" request, step 1 is enough.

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
   `data.schema_version` and `data.paths`. `doctor` — like every `config`
   subcommand — boots the full application and **performs first-run setup on
   demand**: it creates the data root, migrates the schema and opens
   `classveil.sqlite`. There is no `classveil init` any more, so re-running this
   step *is* the idempotent re-confirmation the old command claimed to provide.

   `data.schema_version` is the **storage migration level** (an integer); the
   output contract version is the envelope's own top-level `schema_version`
   (`"1"`). Never treat the two as the same number. A non-zero exit or
   `status: "error"` here means the installation is broken — report the
   `error.code` and stop.

3. Verify configuration resolves and is valid:

   ```text
   Executable: classveil
   Arguments:  config  validate  --output  json
   ```

   ```text
   Executable: classveil
   Arguments:  config  path  --output  json
   ```

   `config path` reports `data_root`, `config_dir`, `database`, `artifacts`,
   `logs`. If the user asked for a non-default data root, every step above must
   have carried `--home <DIR>` — re-run with it rather than mixing roots.

4. Summarise for the user: CLI version + build identifier + target, storage
   schema level, data root, health, and any mismatch between `--home` and the
   paths actually resolved.

## Decision

- The machine is **ready** for environment work when steps 1–3 all returned
  `status: "success"` with exit code 0 and the version satisfies
  `min_cli_version`. For a one-shot decompilation, step 1 plus a readable input
  path is sufficient.
- Exit code 4 (`CONFIGURATION_ERROR`) ⇒ report the config problem; do not
  proceed. Exit code 12 (`INTERNAL_ERROR`) ⇒ stop and surface `error.code`
  verbatim; never retry in a loop.
- Never bypass this check by touching the SQLite file, the artifact directory
  or Rust APIs directly — the CLI is the only contract (§13.1).
- After a successful check, continue with the goal-matched workflow
  (`inspect-input`, `decompile-class`, `decompile-archive`, …).
