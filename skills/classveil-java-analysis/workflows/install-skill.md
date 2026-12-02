# Workflow: Install the Skill into an Agent

Mode: **Delivery**. Goal: place this Skill where an agent actually reads it, using
the CLI that shipped beside it (JRX-TECH-015 §16.3, §16.4). Nothing about a
decompilation depends on this workflow; it exists so a user does not have to know
that `~/.claude/skills` and `~/.qoder/skills` are different paths.

## What the command knows

`classveil skill` maps four agent layouts that were read off real installations,
and treats every other agent as **unmapped rather than unsupported**:

| `--agent` | User scope | Project scope |
|---|---|---|
| `claude` | `~/.claude/skills` | `./.claude/skills` |
| `qoder` | `~/.qoder/skills` | `./.qoder/skills` |
| `kiro` | `~/.kiro/skills` | `./.kiro/skills` |
| `inagent` | `~/.inagent/skills` | `./.inagent/skills` |
| `auto` (default) | every mapped agent whose configuration directory exists | — |
| any other agent | `--dir <SKILLS ROOT>` | `--dir <SKILLS ROOT>` |

`--dir` names the *skills root*, not the skill directory: the command appends
`classveil-java-analysis` itself. Giving `--dir` selects one destination and
collapses a fan-out, because several agents writing one directory is a race.

## Steps

1. Ask what is there before writing anything:

   ```text
   Executable: classveil
   Arguments:  skill  list  --output  json
   ```

   `data.source` says whether the payload was found and where (`found`, `path`,
   `skill_version`, `files`, `bytes`); `data.agents[]` reports each mapped agent's
   `user_dir`, `project_dir`, whether it was `detected` and what each directory
   already holds. `list` creates nothing.

   If `data.source.found` is `false` the release did not ship the payload beside the
   binary. Ask the user for the skill directory and pass it with `--source`.

2. Plan the write and show the plan:

   ```text
   Executable: classveil
   Arguments:  skill  install  --agent  <claude|qoder|kiro|inagent|auto>  --scope  <user|project>  --dir  <SKILLS_DIR>  --source  <SKILL_DIR>  --dry-run  --output  json
   ```

   Drop `--dir` when `--agent` names a mapped agent, and drop `--source` when the
   payload was found. `--dry-run` writes nothing anywhere and answers
   `would_install`, `would_update` or `would_conflict` per target.

3. Get the user's approval for the destination, then run it without `--dry-run`.
   Read `data.targets[]`:

   | `status` | Meaning |
   |---|---|
   | `installed` | The directory did not exist; the payload was written into it. |
   | `updated` | Some files were stale release copies and were replaced. |
   | `unchanged` | Every file already matched byte for byte; nothing was written. |
   | `conflict` | A file differs from the copy this command installed, so **nothing** was written (exit 1, `CV-CLI-SKL-003`). |
   | `failed` | A write or the provenance record failed; the message states how many files landed. |

   `written`, `unchanged`, `retired`, `kept` and `replaced` are per-file counts.
   `retired` is a file this command installed that the new release no longer ships,
   deleted only while it still held the bytes we wrote. `replaced` counts files
   whose content differed and were overwritten because `--force` was given.

4. Never reach for `--force` first. §16.4 forbids overwriting user content, and the
   command enforces it with a marker: `.classveil-install.json` inside the installed
   directory records every file it wrote and each one's SHA-256. A differing file
   that the marker recognises is an old release file and is updated silently; one it
   does not recognise is the user's and stops the run.

   ```text
   Executable: classveil
   Arguments:  skill  install  --dir  <SKILLS_DIR>  --source  <SKILL_DIR>  --force  --output  json
   ```

   Use it only after the user has confirmed the edited file is disposable, and say
   in the reply that it was used.

5. To take the copy back out:

   ```text
   Executable: classveil
   Arguments:  skill  uninstall  --dir  <SKILLS_DIR>  --output  json
   ```

   `uninstall` removes only files the marker can prove it wrote. A directory with no
   marker is reported `refused` and left alone, even with `--force` — deleting a tree
   the command cannot prove it filled is the guess §16.4 exists to prevent. Files the
   user edited are `kept`, and the directory that still holds them survives
   (`partly_removed`). `absent` means there was nothing there.

## Rules

- Report the destination path back to the user, not just "installed": the agent has
  to be restarted or its skill list reloaded before the new Skill is visible, and
  that is the user's action, not the command's.
- Do not copy the tree by hand and do not write the marker yourself. A hand-placed
  directory is invisible to `uninstall`, which is exactly why `refused` exists.
- These commands run without the application's data root; `--home` is accepted and
  ignored, and no run creates `~/.classveil` or any database.
- An `--agent` value outside the table is a parser error (exit 2), never a guess at a
  directory name. For anything not in the table use `--dir`.
