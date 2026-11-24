#!/usr/bin/env bash
# Line-coverage measurement and gate (M7-WF-01, JRX-TECH-017 §21.2).
#
# Runs the whole workspace test suite under instrumentation once, then
# aggregates per-file line coverage onto the §21.2 module list. The module
# table is what the specification gates on, not the workspace average, so a
# strong `classfile` number can never hide a weak `recovery` one.
#
# Usage: scripts/test/coverage.sh [--no-run]
#   --no-run  reuse target/coverage/coverage.json and only re-render the table
#
# Environment:
#   COVERAGE_DIR  report directory (default target/coverage)
#   COVERAGE_GATE 0 measures without failing the script (default 1)
set -euo pipefail
cd "$(dirname "$0")/../.."

OUT="${COVERAGE_DIR:-target/coverage}"
GATE="${COVERAGE_GATE:-1}"
SKIP_RUN=0
[ "${1:-}" = "--no-run" ] && SKIP_RUN=1

if ! command -v cargo-llvm-cov >/dev/null 2>&1 && ! cargo llvm-cov --version >/dev/null 2>&1; then
    echo "coverage: cargo-llvm-cov is required (cargo install cargo-llvm-cov)" >&2
    exit 2
fi

mkdir -p "$OUT"

# `cargo llvm-cov` prompts to install llvm-tools on first use, which stalls an
# unattended run; install the component for the active toolchain up front.
if command -v rustup >/dev/null 2>&1; then
    ACTIVE_TOOLCHAIN="$(rustup show active-toolchain | cut -d' ' -f1)"
    rustup component add llvm-tools-preview --toolchain "$ACTIVE_TOOLCHAIN" >/dev/null 2>&1 || true
fi

if [ "$SKIP_RUN" = "0" ]; then
    echo "==> instrumented test run (this rebuilds with coverage flags)"
    # Test code, examples and the build script are excluded: instrumenting them
    # would count test helpers as production lines (JRX-TECH-017 §21.3).
    EXCLUDE='((^|/)(tests|examples|benches)/|build\.rs$|/testutil\.rs$)'
    cargo llvm-cov --workspace --all-targets --no-cfg-coverage \
        --ignore-filename-regex "$EXCLUDE" \
        --output-path "$OUT/coverage.json" --json --summary-only
    # Re-render the same profdata as HTML; `report` does not re-run the tests.
    cargo llvm-cov report --ignore-filename-regex "$EXCLUDE" \
        --output-dir "$OUT/html" --html
fi

[ -f "$OUT/coverage.json" ] || { echo "coverage: missing $OUT/coverage.json, run without --no-run" >&2; exit 2; }

python3 - "$OUT/coverage.json" "$GATE" "$OUT/module-summary.md" <<'PY'
import json
import sys
from pathlib import Path

coverage_path, gate, summary_path = sys.argv[1], sys.argv[2] == "1", Path(sys.argv[3])
data = json.loads(Path(coverage_path).read_text())

ENGINE = "crates/classveil-engine/src/"
# JRX-TECH-017 §21.2 module targets; `None` = measured for information only.
TARGETS = [
    ("Domain", 85),
    ("Class Parser", 90),
    ("Bytecode Decoder", 90),
    ("JVM Semantic", 85),
    ("IR", 85),
    ("CFG", 85),
    ("Data Flow", 80),
    ("Type Inference", 80),
    ("Semantic Recovery", 80),
    ("AST", 85),
    ("Code Generator", 85),
    ("Application", 80),
    ("Infrastructure", 75),
    ("CLI", 80),
    ("Desktop", None),
    ("Platform", None),
    ("Engine (shared)", None),
    # Anything unmatched stays visible instead of silently skewing the total.
    ("Other", None),
]


def module(filename: str) -> str:
    f = filename.replace("\\", "/")
    # llvm-cov reports absolute paths; rebase onto the workspace root.
    for root in ("/crates/", "/apps/"):
        index = f.find(root)
        if index >= 0:
            f = f[index + 1:]
            break
    if f.startswith(ENGINE):
        m = f[len(ENGINE):]
        if m.startswith("classfile/bytecode/"):
            return "Bytecode Decoder"
        if m.startswith("classfile/"):
            return "Class Parser"
        if m.startswith("semantic/"):
            return "JVM Semantic"
        if m.startswith("recovery/generator.rs"):
            return "Code Generator"
        if m.startswith("recovery/ast.rs") or m.startswith("recovery/model/"):
            return "AST"
        if m.startswith("recovery/"):
            return "Semantic Recovery"
        if m in ("analysis/ir.rs", "analysis/lifting.rs", "analysis/defuse.rs"):
            return "IR"
        if m in ("analysis/cfg.rs", "analysis/cfg_builder.rs", "analysis/dominance.rs", "analysis/loop_.rs"):
            return "CFG"
        if m in ("analysis/dataflow.rs", "analysis/orchestration.rs"):
            return "Data Flow"
        if m == "analysis/type_analysis.rs":
            return "Type Inference"
        return "Engine (shared)"
    for prefix, name in (
        ("crates/classveil-domain/", "Domain"),
        ("crates/classveil-application/", "Application"),
        ("crates/classveil-infrastructure/", "Infrastructure"),
        ("crates/classveil-platform/", "Platform"),
        ("apps/classveil-cli/", "CLI"),
        ("apps/classveil-desktop/", "Desktop"),
    ):
        if f.startswith(prefix):
            return name
    return "Other"


totals = {name: [0, 0] for name, _ in TARGETS}
for entry in data["data"][0]["files"]:
    name = module(entry["filename"])
    totals.setdefault(name, [0, 0])
    totals[name][0] += entry["summary"]["lines"]["covered"]
    totals[name][1] += entry["summary"]["lines"]["count"]

rows, failures = [], []
for name, target in TARGETS:
    covered, count = totals.get(name, [0, 0])
    if count == 0:
        rows.append((name, target, None, 0, "n/a"))
        continue
    pct = 100.0 * covered / count
    if target is None:
        status = "info"
    elif pct >= target:
        status = "pass"
    else:
        status = "FAIL"
        failures.append(name)
    rows.append((name, target, pct, count, status))

print("module                target   actual   lines   status")
print("-" * 56)
for name, target, pct, count, status in rows:
    shown = f"{pct:6.2f}%" if pct is not None else "      -"
    goal = f"{target:>5}%" if target is not None else "    info"
    print(f"{name:<20s} {goal} {shown} {count:>7d}   {status}")

overall_covered = sum(t[0] for t in totals.values())
overall_count = sum(t[1] for t in totals.values())
print("-" * 56)
print(f"{'workspace overall':<20s}      -  {100.0 * overall_covered / overall_count:6.2f}% {overall_count:>7d}")

summary_path.write_text(
    "| Module | §21.2 target | Line coverage | Lines | Status |\n"
    "|---|---:|---:|---:|---|\n"
    + "".join(
        f"| {name} | {target if target is not None else '—'} | "
        f"{pct:.2f}% | {count} | {status} |\n" if pct is not None else
        f"| {name} | — | — | 0 | n/a |\n"
        for name, target, pct, count, status in rows
    )
    + f"\nWorkspace overall: **{100.0 * overall_covered / overall_count:.2f}%** "
      f"({overall_covered}/{overall_count} lines)\n",
    encoding="utf-8",
)
print(f"\nmodule table written to {summary_path}")

if failures and gate:
    print("coverage gate FAILED for: " + ", ".join(failures), file=sys.stderr)
    sys.exit(1)
PY
