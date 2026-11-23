#!/usr/bin/env bash
# Fuzz gate for M1/M2 security acceptance (JRX-M1-009 §15, JRX-M2-010 §15,
# TECH-017 §11).
#
# Runs each cargo-fuzz target on nightly for FUZZ_BUDGET seconds (default
# 120s per target). Seeds come from the tracked corpus (M1 + M2 + M3).
# Crashes land in fuzz/artifacts/<target>/ and must become regression samples.
#
# Usage: scripts/test/fuzz.sh [target ...]   (default: all 22 targets)
set -euo pipefail
cd "$(dirname "$0")/../.."

BUDGET="${FUZZ_BUDGET:-120}"
TARGETS=("$@")
if [ ${#TARGETS[@]} -eq 0 ]; then
    TARGETS=(class_parser constant_pool bytecode_decoder descriptor_parser \
             semantic_validation operand_stack local_ops type_compat \
             frame_transition stackmap_rebuild \
             cfg_builder exceptional_cfg dominance loop ir_lifter ssa \
             defuse dataflow type_lattice type_hierarchy type_propagation \
             orchestrator)
fi

# Idempotent seeding from corpus + golden data.
python3 - <<'PY'
import json
import shutil
from pathlib import Path

corpus = Path("tests/corpus")
golden = Path("tests/golden/classfile")
manifest = json.loads((corpus / "manifest.json").read_text())
valid = [s for s in manifest if s["expected"] != "error"]

for target in ("class_parser", "constant_pool"):
    seed_dir = Path("fuzz/corpus") / target
    seed_dir.mkdir(parents=True, exist_ok=True)
    for sample in valid:
        dest = seed_dir / sample["path"].replace("/", "__")
        if not dest.exists():
            shutil.copyfile(corpus / sample["path"], dest)

decoder_dir = Path("fuzz/corpus/bytecode_decoder")
decoder_dir.mkdir(parents=True, exist_ok=True)
descriptor_dir = Path("fuzz/corpus/descriptor_parser")
descriptor_dir.mkdir(parents=True, exist_ok=True)
seen_desc = set()
for golden_file in sorted(golden.glob("*.json")):
    model = json.loads(golden_file.read_text())["class_file"]
    slots = model["constant_pool"]["slots"]
    for method in model["methods"]:
        for attribute in method["attributes"]:
            kind = attribute["kind"]
            if isinstance(kind, dict) and "Known" in kind and "Code" in kind["Known"]:
                code = bytes(kind["Known"]["Code"]["code"])
                dest = decoder_dir / (golden_file.stem + "__" + method["name_index"].__str__() + ".bin")
                if not dest.exists():
                    dest.write_bytes(code)
    for entry in slots:
        if isinstance(entry, dict) and "Utf8" in entry:
            text = entry["Utf8"]["value"]
            if text and text[0] in "(L[B CDFIJSZV" and len(text) < 512 and text not in seen_desc:
                seen_desc.add(text)
                dest = descriptor_dir / f"d{len(seen_desc):04d}.txt"
                if not dest.exists():
                    dest.write_text(text)

# M2 semantic targets: seed whole-class targets from the m2 corpus, and
# the model-level targets from m2 code bodies / frame tables.
m2 = Path("tests/corpus/m2")
if (m2 / "manifest.json").exists():
    m2_manifest = json.loads((m2 / "manifest.json").read_text())
    m2_samples = [s["path"] for s in m2_manifest]
    for target in ("semantic_validation", "frame_transition", "stackmap_rebuild"):
        seed_dir = Path("fuzz/corpus") / target
        seed_dir.mkdir(parents=True, exist_ok=True)
        for rel in m2_samples:
            dest = seed_dir / rel.replace("/", "__")
            if not dest.exists():
                shutil.copyfile(m2 / rel, dest)
    # operand_stack / local_ops / type_compat consume raw byte streams;
    # seed them with m2 code bodies so mutations stay near real bytecode.
    code_dir = Path("fuzz/corpus/operand_stack")
    code_dir.mkdir(parents=True, exist_ok=True)
    for rel in m2_samples:
        data = (m2 / rel).read_bytes()
        dest = code_dir / rel.replace("/", "__")
        if not dest.exists():
            dest.write_bytes(data)
    for target in ("local_ops", "type_compat"):
        seed_dir = Path("fuzz/corpus") / target
        seed_dir.mkdir(parents=True, exist_ok=True)
        for rel in m2_samples:
            dest = seed_dir / rel.replace("/", "__")
            if not dest.exists():
                shutil.copyfile(m2 / rel, dest)

# M3 analysis targets: every m3 corpus sample seeds the class-level
# pipeline targets; type_lattice gets 2-byte merge pairs derived from
# the m3 code bodies so mutations stay near meaningful type facts.
m3 = Path("tests/corpus/m3")
if (m3 / "manifest.json").exists():
    m3_manifest = json.loads((m3 / "manifest.json").read_text())
    m3_samples = [s["path"] for s in m3_manifest]
    for target in ("cfg_builder", "exceptional_cfg", "dominance", "loop",
                   "ir_lifter", "ssa", "defuse", "dataflow",
                   "type_hierarchy", "type_propagation", "orchestrator"):
        seed_dir = Path("fuzz/corpus") / target
        seed_dir.mkdir(parents=True, exist_ok=True)
        for rel in m3_samples:
            dest = seed_dir / rel.replace("/", "__")
            if not dest.exists():
                shutil.copyfile(m3 / rel, dest)
    lattice_dir = Path("fuzz/corpus/type_lattice")
    lattice_dir.mkdir(parents=True, exist_ok=True)
    for rel in m3_samples:
        code = (m3 / rel).read_bytes()
        for pair in range(0, min(len(code) - 1, 200), 1):
            dest = lattice_dir / f"{rel.replace('/', '__')}-{pair:03d}"
            if not dest.exists():
                dest.write_bytes(bytes([code[pair], code[pair + 1]]))
print("fuzz seeds ready")
PY

for target in "${TARGETS[@]}"; do
    echo "== fuzz ${target}: ${BUDGET}s budget"
    cargo +nightly fuzz run "$target" -- \
        -max_total_time="$BUDGET" -timeout=10 -rss_limit_mb=2048
done
echo "fuzz gate complete: no crashes"