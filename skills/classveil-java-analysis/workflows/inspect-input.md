# Workflow: Inspect Input

Mode: **Inspect**. Goal: describe an input's structure and safety *without*
decompiling. (§7.2)

## Preconditions

```text
classveil version --output json     # confirm product_version ≥ min_cli_version
classveil doctor  --output json     # confirm data.healthy == true
```

If the version is incompatible, **stop**.

## Steps

1. Ensure a Project exists (inspect registers an input under a project):

   ```text
   Executable: classveil
   Arguments:  project  create  --name  <NAME>  --output  json
   ```
   Save `data.id` as `<PROJECT_ID>`.

2. Inspect the input (path is its own argv element — never shell-interpolated):

   ```text
   Executable: classveil
   Arguments:  input  inspect  --project  <PROJECT_ID>  <PATH>  --output  json
   ```

3. Read the result:

   - `data.input.source_kind` — `ClassFile` | `JarArchive` | `ZipArchive` | `Directory`.
   - `data.input.status` — `Ready` means it can be decompiled.
   - `data.scan.total_entries` / `class_entries` / `rejected_entries`.
   - `data.scan.status` — e.g. `Complete`; anything else ⇒ read `data.scan.diagnostics`
     (each `{ code, message, warning }`).

4. Summarise for the user: type, entry counts, class counts, rejected count and
   any scan warnings.

## Decision

- Inspect **never** submits a decompile task.
- Only proceed to `decompile-class` / `decompile-archive` if the user asked for
  source and the input reached `Ready`.
- If `rejected_entries > 0` or scan warnings exist, mention them before
  recommending a decompile.
