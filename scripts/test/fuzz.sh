#!/usr/bin/env bash
# Fuzz gate for M1 security acceptance (JRX-M1-009 §15, TECH-017 §11).
#
# Runs each cargo-fuzz target on nightly for FUZZ_BUDGET seconds (default
# 120s per target per the M1 plan). Seeds come from the tracked corpus.
# Crashes land in fuzz/artifacts/<target>/ and must become regression samples.
#
# Usage: scripts/test/fuzz.sh [target ...]   (default: all four targets)
set -euo pipefail
cd "$(dirname "$0")/../.."

BUDGET="${FUZZ_BUDGET:-120}"
TARGETS=("$@")
if [ ${#TARGETS[@]} -eq 0 ]; then
    TARGETS=(class_parser constant_pool bytecode_decoder descriptor_parser)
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
print("fuzz seeds ready")
PY

for target in "${TARGETS[@]}"; do
    echo "== fuzz ${target}: ${BUDGET}s budget"
    cargo +nightly fuzz run "$target" -- \
        -max_total_time="$BUDGET" -timeout=10 -rss_limit_mb=2048
done
echo "fuzz gate complete: no crashes"