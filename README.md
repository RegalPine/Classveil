# Classveil

Java Reverse Engineering & Decompilation Workbench.

Classveil is a local-first Java reverse engineering and decompilation
workbench built with Rust.

## Components

- Classveil Desktop
- Classveil CLI
- Classveil Core Engine
- Classveil Agent Skill

## Technology

- Rust (Edition 2024, pinned toolchain via `rust-toolchain.toml`)
- gpui (Desktop; migrated from egui/eframe, JRX-TECH-013 ADR-013)
- clap (CLI, introduced in later milestones)
- In-memory session state (no persistence: no SQLite, no artifact files, no log
  files — JRX-TECH-010 ADR-012)

## Workspace Layout

```text
crates/classveil-domain          Domain concepts and rules
crates/classveil-engine          Core decompilation engine
crates/classveil-application     Application services and use cases
crates/classveil-infrastructure  Runtime, logging and in-memory repository adapters
crates/classveil-platform        OS capability abstraction
apps/classveil-cli               CLI entry (binary: classveil)
apps/classveil-desktop           Desktop entry (binary: classveil-desktop)
skills/classveil-java-analysis   Agent Skill assets (not a Cargo member)
```

Dependency direction follows JRX-TECH-003. Run
`python3 scripts/architecture-check.py` to verify crate boundaries.

## Development

### Check

```bash
cargo check --workspace --locked
```

### Test

```bash
cargo test --workspace --locked
```

### Format

```bash
cargo fmt --all -- --check
```

### Lint

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

### Full local quality gate (same as CI)

```bash
./scripts/check.sh        # macOS / Linux
./scripts/check.ps1       # Windows (PowerShell)
```

### Build and package

```bash
cargo build --release --locked    # target/release/classveil[.exe], classveil-desktop[.exe]
python scripts/package.py         # release packages under dist/ (JRX-TECH-018)
```

`scripts/package.py` builds the workspace in release mode and lays out the
§12.3 release directory: the §5.2 CLI package, the portable Desktop package,
the Skill archive, `NOTICE` generated from the locked dependency graph (§15.2),
`SHA256SUMS` (§12.2) and `release-manifest.json` (§14.1). Useful switches:
`--components cli,desktop,skill`, `--target <triple>`, `--gates`, `--skip-build`,
`--channel`, `--source-date-epoch`, `--installer`, `--icon`, `--sign-cmd`,
`--require-clean`.

One merged §6.2 native installer per release carries the CLI, the Desktop and the
Skill payload: a per-machine `.msi` authored with WiX v3 (`candle` / `light` on
PATH), or a Debian `.deb` written from the standard library alone. It installs the
programs into `<root>/bin` and the skill into the sibling `<root>/skills`
(`/usr/share/classveil/skills` on Linux), so the installed binary finds its own
payload and no agent directory is touched until you ask:

```bash
classveil skill list
classveil skill install --agent claude      # or qoder | kiro | inagent | auto
classveil skill install --dir <SKILLS ROOT>  # an agent this build does not map
```

`.dmg` and `.AppImage` still need macOS/Linux tooling this repository does not
carry, and signing (§12.4) needs a key that must never live here — both are
recorded as `pending` / `unsigned` in the manifest instead of being pretended past.

## Architecture

See the JRX architecture specifications in `docs/`.