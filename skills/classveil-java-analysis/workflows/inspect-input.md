# Workflow: Inspect Input

Mode: **Inspect**. Goal: describe an input's structure and safety *without*
decompiling and *without* writing anything. (§7.2)

## Preconditions

```text
classveil version --output json     # confirm product_version ≥ min_cli_version
```

`doctor` is only needed when the user also asks about the installation itself:
`inspect` runs one-shot and never opens the data root. If the version is
incompatible, **stop**.

## Steps

1. Inspect the path. It is its own argv element — never shell-interpolated. The
   shape of the path decides the classification: `.jar`/`.zip` → archive, a
   directory → directory, anything else → class file.

   ```text
   Executable: classveil
   Arguments:  inspect  <PATH>  --output  json
   ```

2. Read the envelope `data`:

   - `input` — the path exactly as the user gave it;
   - `source_hash` `{ algorithm, value }` | `null` — `null` for a directory,
     which has no single content hash;
   - `total_entries` / `class_entries` / `rejected_entries` — counts for the
     **whole** input;
   - `entries[]` — at most 25 items, each
     `{ binary_name, size, status, locator }`;
   - `listed` — how many of the counted entries are shown, so a long manifest is
     never silently truncated in its totals;
   - `warnings[]` — `{ code, message }` scan findings.

   An entry's `status` is `Accepted` or a rejection reason. `locator` says where
   the class came from — `StandaloneFile` for a loose file, an archive entry for
   a JAR/ZIP member.

3. Summarise for the user: input kind, entry counts, class counts, rejected count
   and any warnings.

## Decision

- Inspect **never** decompiles, exports or registers the input anywhere.
- Only proceed to [decompile-class.md](decompile-class.md) /
  [decompile-archive.md](decompile-archive.md) if the user asked for source.
- If `rejected_entries > 0` or `warnings` is non-empty, mention them before
  recommending a decompile — the counts are honest, so quote them.
- Re-running `inspect` costs one scan and is the cheap way to re-check an input
  after the user says they fixed it.
