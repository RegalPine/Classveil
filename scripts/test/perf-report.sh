#!/usr/bin/env bash
# Stage-level performance baseline generator (JRX-TECH-017 §18.4, M7-WF-02).
#
# §18.4 forbids a baseline that only records the total decompile latency, so this
# script measures two independent views of the same input and reports per stage:
#
#   1. engine stage timings — `classveil-engine/examples/stage_timing` drives each
#      core stage through its own public entry point (M1 parse, M2 adapt/validate,
#      M3 CFG/dominance/post-dominance/loops/lifting/SSA/def-use/data-flow/type
#      propagation, M4 model/adapt/expressions/statements/control/exception/
#      variables/method/class) and emits one JSON record per stage.
#   2. CLI task timings — `classveil decompile --output json` reports the task's
#      created_at / started_at / completed_at, giving the end-to-end latency of
#      the same input through the shipped binary.
#
# Results land in target/perf/ (never committed). The curated numbers live in
# docs/engineering/m7-performance-baseline.md, which records the exact command.
#
# Usage:
#   scripts/test/perf-report.sh [--repeat N] [--tiers "small medium large stress"]
#   CLASSVEIL_STRESS_JAR=/path/to/rt.jar scripts/test/perf-report.sh --tiers stress
set -euo pipefail
cd "$(dirname "$0")/../.."

REPEAT="${PERF_REPEAT:-5}"
TIERS="small medium large stress"
while [ $# -gt 0 ]; do
    case "$1" in
        --repeat) REPEAT="$2"; shift 2 ;;
        --tiers)  TIERS="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done

OUT=target/perf
mkdir -p "$OUT"
CORPUS=tests/corpus

# CLI-side input per tier: the shipped binary's ingestion path for each size.
tier_dir() {
    case "$1" in
        small)  echo "$CORPUS/m3/java8/LoopFor.class" ;;
        medium) echo "$CORPUS/m3/java8" ;;
        large)  echo "$CORPUS/m3" ;;
        stress) echo "$CORPUS/stability/DeepNested.class" ;;
        *) echo "" ;;
    esac
}

# Engine-side input per tier. The Stress tier deliberately excludes
# `HugeMethod.class` here: one oversized method costs tens of minutes of CPU per
# pass (ST-003 is `#[ignore]`d for the same reason), which the nightly job cannot
# afford. `PERF_HUGE=1` adds it back for a dedicated local run.
tier_probe_input() {
    case "$1" in
        stress) echo "$CORPUS/stability/DeepNested.class" ;;
        *) tier_dir "$1" ;;
    esac
}

# The Stress tier also needs a large archive. `$CLASSVEIL_STRESS_JAR` is used when
# it points at a readable file (rt.jar locally); otherwise the same 2 000-entry
# archive ST-001/ST-012 builds is packed here so the row always exists.
synthetic_stress_jar() {
    python3 - "$OUT/stress.jar" "$CORPUS" <<'PY'
import sys, zipfile
from pathlib import Path

dest, corpus = Path(sys.argv[1]), Path(sys.argv[2])
seeds = sorted((corpus / "m3/java8").glob("*.class"))
assert seeds, "no corpus classes to pack"
with zipfile.ZipFile(dest, "w", zipfile.ZIP_STORED) as zf:
    for index in range(2000):
        zf.writestr(f"com/stress/pkg/Cls{index:05}.class", seeds[index % len(seeds)].read_bytes())
print(f"synthetic stress archive: 2000 entries, {dest.stat().st_size} B")
PY
}

echo "== building the release probe and CLI"
cargo build --release -p classveil-engine --example stage_timing >/dev/null
cargo build --release -p classveil-cli >/dev/null
PROBE=./target/release/examples/stage_timing
CLI=./target/release/classveil
: > "$OUT/stages.jsonl"
: > "$OUT/cli.jsonl"

tag_tier() {
    # Reads probe JSONL on stdin, adds the tier label, writes to stdout. The probe
    # stays tier-agnostic, and `large` recurses into `medium`'s classes, so the run
    # that produced a record cannot be recovered from its path alone.
    python3 -c 'import json, sys
for line in sys.stdin:
    line = line.strip()
    if line:
        record = json.loads(line)
        record["tier"] = sys.argv[1]
        print(json.dumps(record))' "$1"
}

for tier in $TIERS; do
    input="$(tier_probe_input "$tier")"
    [ -e "$input" ] || { echo "!! tier $tier input missing: $input" >&2; continue; }
    echo "== stage timings: $tier ($input)"
    "$PROBE" --repeat "$REPEAT" "$input" | tag_tier "$tier" >> "$OUT/stages.jsonl"
done

if [ -n "${PERF_HUGE:-}" ] && [ -f "$CORPUS/stability/HugeMethod.class" ]; then
    echo "== stage timings: oversized method (PERF_HUGE, tens of minutes)"
    "$PROBE" --repeat 1 "$CORPUS/stability/HugeMethod.class" | tag_tier huge >> "$OUT/stages.jsonl"
fi

# The CLI view needs a data root and a project; it is created fresh per run so no
# cached artifact row short-circuits a measured decompile.
HOME_ABS="$PWD/target/perf-home"
rm -rf "$HOME_ABS"
"$CLI" --home "$HOME_ABS" init >/dev/null
PROJECT=$("$CLI" --home "$HOME_ABS" --output json project create --name perf-baseline \
    | python3 -c 'import json,sys; print(json.load(sys.stdin)["data"]["id"])')

cli_tier() {
    # $1 = tier, $2 = subcommand (class|directory|jar), $3 = path
    local tier="$1" sub="$2" path="$3" started finished payload
    started=$(python3 -c 'import time; print(time.time_ns()//1000)')
    payload=$("$CLI" --home "$HOME_ABS" --output json decompile "$sub" "$path" \
        --project "$PROJECT" 2>/dev/null)
    finished=$(python3 -c 'import time; print(time.time_ns()//1000)')
    TIER="$tier" WALL_US=$((finished - started)) PAYLOAD="$payload" python3 - <<'PY'
import json, os
payload = json.loads(os.environ["PAYLOAD"])
data = payload.get("data") or {}
task = data.get("task") or {}
result = data.get("result") or {}
created, started_at, completed = (
    task.get("created_at"), task.get("started_at"), task.get("completed_at"))
print(json.dumps({
    "source": os.environ["TIER"],
    "status": payload.get("status"),
    "task_status": task.get("status"),
    # process wall clock, includes startup and SQLite round trips
    "wall_us": int(os.environ["WALL_US"]),
    # task span as the persisted record reports it
    "task_us": (completed - started_at) * 1000 if created and started_at is not None
               and completed is not None else None,
    "queue_us": (started_at - created) * 1000 if created and started_at is not None else None,
    "class_count": result.get("class_count"),
    "successful_class_count": result.get("successful_class_count"),
    "partial_class_count": result.get("partial_class_count"),
    "failed_class_count": result.get("failed_class_count"),
    "artifact_count": len(result.get("artifact_ids") or []),
}))
PY
}

echo "== CLI task timings"
for tier in $TIERS; do
    input="$(tier_dir "$tier")"
    [ -e "$input" ] || continue
    if [ -d "$input" ]; then
        cli_tier "$tier" directory "$input" >> "$OUT/cli.jsonl"
    else
        cli_tier "$tier" class "$input" >> "$OUT/cli.jsonl"
    fi
done

# A real archive is the only Large/Stress input that exercises the JAR path.
if [ -n "${CLASSVEIL_STRESS_JAR:-}" ] && [ -f "${CLASSVEIL_STRESS_JAR:-}" ]; then
    ARCHIVE="$CLASSVEIL_STRESS_JAR"
    ARCHIVE_KIND="environment jar"
else
    ARCHIVE="$OUT/stress.jar"
    ARCHIVE_KIND="synthetic jar"
    synthetic_stress_jar
fi
echo "== CLI task timings: $ARCHIVE_KIND $ARCHIVE"
cli_tier stress-jar jar "$ARCHIVE" >> "$OUT/cli.jsonl"
if [ -n "${CLASSVEIL_STRESS_JAR:-}" ] && [ -f "${CLASSVEIL_STRESS_JAR:-}" ]; then
    echo "== stage timings: archive contents (extracted to $OUT/jar-classes)"
    rm -rf "$OUT/jar-classes"
    mkdir -p "$OUT/jar-classes"
    # Only a bounded slice of an environment archive is timed per stage.
    python3 - "$CLASSVEIL_STRESS_JAR" "$OUT/jar-classes" "${PERF_ARCHIVE_LIMIT:-400}" <<'PY'
import sys, zipfile
archive, dest, limit = sys.argv[1], sys.argv[2], int(sys.argv[3])
with zipfile.ZipFile(archive) as zf:
    names = [n for n in zf.namelist() if n.endswith(".class")][:limit]
    for name in names:
        with open(f"{dest}/{name.replace('/', '__')}", "wb") as out:
            out.write(zf.read(name))
print(f"extracted {len(names)} entries")
PY
    "$PROBE" --repeat 1 "$OUT/jar-classes" | tag_tier archive >> "$OUT/stages.jsonl"
else
    echo "   CLASSVEIL_STRESS_JAR unset: per-stage archive sampling skipped"
fi

echo
echo "== aggregate"
python3 - "$OUT" <<'PY'
import json, statistics, sys
from collections import defaultdict
from pathlib import Path

out = Path(sys.argv[1])
rows = [json.loads(line) for line in (out / "stages.jsonl").read_text().splitlines() if line]
TIER_ORDER = ["small", "medium", "large", "stress", "huge", "archive"]


def mean(entries):
    """Mean µs per invocation of a stage, given its accumulated [samples, total]."""
    samples, total = entries
    return total / samples if samples else 0.0


# --- per-tier summary: how many classes, what the whole run cost, where it went
class_total = defaultdict(int)
class_wall = defaultdict(int)
stage_by_tier = defaultdict(lambda: defaultdict(lambda: [0, 0]))
for row in rows:
    tier = row.get("tier", "?")
    stage_by_tier[tier][row["stage"]][0] += row["samples"]
    stage_by_tier[tier][row["stage"]][1] += row["total_us"]
    if row["stage"] == "total.class":
        # total.class is recorded once per class per repeat.
        class_total[tier] += row["samples"]
        class_wall[tier] += row["total_us"]

tiers = [tier for tier in TIER_ORDER if tier in stage_by_tier]
print("### Per-tier cost\n")
print("| Tier | Class runs | Engine µs/class | Top-3 stages (µs/invocation) |")
print("|---|---:|---:|---|")
for tier in tiers:
    runs = class_total.get(tier, 0)
    wall = class_wall.get(tier, 0)
    per_class = f"{wall / runs:.0f}" if runs else "n/a"
    # Exclude the aggregate rows when naming the dominant stages.
    named = sorted(
        (stage for stage in stage_by_tier[tier] if not stage.startswith("total")),
        key=lambda stage: -mean(stage_by_tier[tier][stage]),
    )
    top = ", ".join(
        f"`{stage}` {mean(stage_by_tier[tier][stage]):.1f}" for stage in named[:3]
    ) or "n/a"
    print(f"| {tier} | {runs} | {per_class} | {top} |")


by_stage = defaultdict(lambda: [0, 0])
for row in rows:
    # Aggregate by stage over every source, as §18.4 wants per-stage numbers.
    by_stage[row["stage"]][0] += row["samples"]
    by_stage[row["stage"]][1] += row["total_us"]

print("### Engine stage totals (all measured sources)\n")
print("| Stage | Samples | Total µs | Mean µs |")
print("|---|---:|---:|---:|")
for stage in sorted(by_stage):
    samples, total = by_stage[stage]
    avg = total / samples if samples else 0.0
    print(f"| `{stage}` | {samples} | {total} | {avg:.1f} |")

print("\n### Per-source stage distribution (min / median / p95 / max µs)\n")
groups = defaultdict(list)
for row in rows:
    groups[Path(row["source"]).name].append(row)
for source in sorted(groups):
    print(f"\n<details><summary>{source}</summary>\n")
    print("| Stage | Samples | Min | Median | P95 | Max |")
    print("|---|---:|---:|---:|---:|---:|")
    for row in sorted(groups[source], key=lambda r: -r["total_us"]):
        print(
            f"| `{row['stage']}` | {row['samples']} | {row['min_us']} | "
            f"{row['median_us']} | {row['p95_us']} | {row['max_us']} |"
        )
    print("\n</details>")

cli = [json.loads(line) for line in (out / "cli.jsonl").read_text().splitlines() if line]
if cli:
    print("\n### CLI task timings (end-to-end through the shipped binary)\n")
    print("| Tier | Status | Classes | Artifacts | Task ms | Queue ms | Wall ms |")
    print("|---|---|---:|---:|---:|---:|---:|")
    for row in cli:
        task_ms = f"{row['task_us'] / 1000:.1f}" if row.get("task_us") is not None else "n/a"
        queue_ms = f"{row['queue_us'] / 1000:.1f}" if row.get("queue_us") is not None else "n/a"
        print(
            f"| {row['source']} | {row['task_status']} | {row['class_count']} | "
            f"{row['artifact_count']} | {task_ms} | {queue_ms} | "
            f"{row['wall_us'] / 1000:.1f} |"
        )

latencies = [mean([row["samples"], row["total_us"]]) for row in rows if row["samples"]]
if latencies:
    print(
        "\n### Spread\n\n- stages measured: "
        f"{len(by_stage)}\n- records: {len(rows)}\n"
        f"- median per-sample stage cost: {statistics.median(latencies):.1f} µs\n"
        f"- slowest single stage record: {max(latencies):.1f} µs"
    )
PY

echo
echo "raw data: $OUT/stages.jsonl, $OUT/cli.jsonl"
