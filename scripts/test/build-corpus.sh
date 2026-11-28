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

# Ground-truth fixtures for the decompile quality roadmap. Compiled with -g and
# deliberately WITHOUT -parameters, so the LocalVariableTable is the only name
# evidence - the exact condition that made a real-world jar render parameters as
# `arg0` while their bodies used the declared names, i.e. silent self-assignment.
# `scripts/test/truth-check.sh` drives this corpus end to end and reports
# placeholder plus `javac` error counts.
mkdir -p tests/corpus/truth
"$JAVAC" -g -encoding UTF-8 -d tests/corpus/truth tests/fixtures/java-src/truth/*.java
echo "truth corpus ready: tests/corpus/truth"

# Packaged fixture for the explorer's package tree (`DT-029`). Every other sample
# in this corpus is compiled from a default-package source, so nothing else can
# say whether a recovered class carries its package out of the class file, into
# the result store and up into the source tree. Two packages, because one folder
# is a grouping a reader can mistake for a flat list.
mkdir -p tests/corpus/pkg
"$JAVAC" -g -encoding UTF-8 -d tests/corpus/pkg \
    tests/fixtures/java-src/pkg/com/example/Greeter.java \
    tests/fixtures/java-src/pkg/com/example/util/Counter.java
echo "packaged fixture ready: tests/corpus/pkg"