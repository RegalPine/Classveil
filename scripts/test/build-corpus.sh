#!/usr/bin/env bash
# Build the M1 class corpus (JRX-M1-009 §4, JRX-TECH-017 §9).
#
# 1. Generate deterministic synthetic + malformed samples (and WideLocals.java).
# 2. Compile self-authored Java 8 fixtures with the local JDK (javac -g).
# 3. Compile a -g:none variant for no-debug-attribute coverage.
# 4. Finalize tests/corpus/manifest.json with SHA-256 and version metadata.
#
# javac is a test-environment tool only, never a Classveil runtime dependency.
set -euo pipefail
cd "$(dirname "$0")/../.."

JAVAC="${JAVAC:-javac}"

python3 scripts/test/gen-synthetic-corpus.py generate

mkdir -p tests/corpus/java8 tests/corpus/java8-nodebug
"$JAVAC" -g -encoding UTF-8 -d tests/corpus/java8 tests/fixtures/java-src/*.java
"$JAVAC" -g:none -encoding UTF-8 -d tests/corpus/java8-nodebug \
    tests/fixtures/java-src/Minimal.java

python3 scripts/test/gen-synthetic-corpus.py finalize
echo "corpus ready: tests/corpus/manifest.json"

# M2 semantic corpus (JRX-M2-010 §4). Independent of the M1 manifest:
# synthetic DS-001..012 samples plus dedicated javac semantic fixtures.
python3 scripts/test/gen-m2-corpus.py generate
mkdir -p tests/corpus/m2/java8
"$JAVAC" -g -encoding UTF-8 -d tests/corpus/m2/java8 tests/fixtures/java-src/m2/*.java
python3 scripts/test/gen-m2-corpus.py finalize
echo "m2 corpus ready: tests/corpus/m2/manifest.json"

# M3 analysis corpus (JRX-M3-012 §5). Synthetic CFG/loop/exception shapes
# plus dedicated javac analysis fixtures; independent manifest.
python3 scripts/test/gen-m3-corpus.py generate
mkdir -p tests/corpus/m3/java8
"$JAVAC" -g -encoding UTF-8 -d tests/corpus/m3/java8 tests/fixtures/java-src/m3/*.java
python3 scripts/test/gen-m3-corpus.py finalize
echo "m3 corpus ready: tests/corpus/m3/manifest.json"