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

## Architecture

See the JRX architecture specifications in `docs/`.