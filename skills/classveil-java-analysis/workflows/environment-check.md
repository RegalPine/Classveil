# Workflow: Environment Check

Mode: **Environment**. Goal: verify the local Classveil installation is usable
and its data environment is initialized *before* any real analysis, and report
the resolved environment honestly. (M6-WF-05, JRX-TECH-014 §4.2)

## Steps

1. Confirm the executable exists and read its build identity:

   ```text
   Executable: classveil
   Arguments:  version  --output  json
   ```

   Read `data.product_version`, `data.component`, `data.build_identifier`,
   `data.target`, `data.rustc_version`, `data.git_commit`, `data.channel`.
   Compare `product_version` against the front-matter
   `min_cli_version` / `recommended_cli_version`. If incompatible, **stop** and
   tell the user why — never guess behaviour for an unknown version. Quote
   `build_identifier` in any reported problem so the exact build is traceable
   (JRX-TECH-018 §3.4).

2. Initialize (or re-confirm) the local data environment. `init` is
   idempotent: bootstrap already creates directories and migrates the schema;
   `init` makes that explicit and inspectable:

   ```text
   Executable: classveil
   Arguments:  init  --output  json
   ```

   Expect `status: "success"` and `data.initialized == true`, plus
   `data.schema_version` and the resolved `data.paths`. `data.schema_version` is
   the **storage migration level** (an integer); the output contract version is
   the envelope's own top-level `schema_version` (`"1"`). Never treat the two as
   the same number.

3. Run the health probe:

   ```text
   Executable: classveil
   Arguments:  doctor  --output  json
   ```

   `data.healthy == true` plus `data.platform { os, architecture, target }`,
   `data.schema_version` (the storage level `init` just reported) and
   `data.paths`. A non-zero exit or `status: "error"`
   here means the installation is broken — report the `error.code` and stop.

4. Verify configuration resolves and is valid:

   ```text
   Executable: classveil
   Arguments:  config  validate  --output  json
   Executable: classveil
   Arguments:  config  path  --output  json
   ```

   `config path` reports `data_root`, `config_dir`, `database`, `artifacts`,
   `logs`. If the user asked for a non-default data root, every step above must
   have carried `--home <DIR>` — re-run with it rather than mixing roots.

5. Summarise for the user: CLI version + build identifier + target, schema
   version, data root, health, and any mismatch between `--home` and the paths
   actually resolved.

## Decision

- The machine is **ready** only when steps 1–4 all returned `status: "success"`
  with exit code 0 and the version satisfies `min_cli_version`.
- Exit code 4 (`CONFIGURATION_ERROR`) ⇒ report the config problem; do not
  proceed. Exit code 12 (`INTERNAL_ERROR`) ⇒ stop and surface `error.code`
  verbatim; never retry in a loop.
- Never bypass this check by touching the SQLite file, the artifact directory
  or Rust APIs directly — the CLI is the only contract (§13.1).
- After a successful check, continue with the goal-matched workflow
  (`inspect-input`, `decompile-class`, `decompile-archive`, …).
