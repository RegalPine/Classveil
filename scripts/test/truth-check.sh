#!/usr/bin/env bash
# Decompile-vs-source yardstick for the quality roadmap.
#
#   scripts/test/truth-check.sh                      # repo fixtures (tests/corpus/truth)
#   scripts/test/truth-check.sh <jar|dir> <src-root>  # any artifact plus its Java source
#
# It reports three numbers per run, in the order a regression would show up:
#
#   1. placeholders   - `classveil:` comments, `?` markers, `arg<N>` parameter
#                       declarations and leaked `var:`/`s65535` SSA identifiers.
#                       A `?` only counts when no operand sits around it: a
#                       recovered ternary is real Java, so `a ? b : c` must not
#                       be reported as a placeholder.
#                       Each placeholder comment spells the engine's own reason,
#                       so the counts are followed by a breakdown of the distinct
#                       reasons: a shrinking count with a changing mix is still a
#                       regression report, and the reasons say what to fix next.
#   2. javac errors   - the exported source must compile as it stands, imports
#                       included: the engine reconstructs them, so a missing or
#                       wrong `import` is an engine error and is counted here.
#                       Each file is compiled on its own, and `TRUTH_CHECK_CP`
#                       lists the sibling artifacts the target refers to, so an
#                       unavailable dependency is not counted as engine damage.
#                       Third-party jars (`~/.m2/repository`) belong there too.
#   3. signature diff - method signatures present in the source but absent from
#                       the output (a lost body renders as nothing).
#
# A silent semantic error (self-assignment: `this.x = x` with the parameter
# declared as `arg0`) compiles clean, so it is caught by metric 1's `arg<N>`
# counter and by the Rust `truth_*` assertions in
# crates/classveil-engine/tests/recovery_corpus.rs, never by javac alone.
#
# `arg<N>` residue is expected on interfaces: an interface method has no `Code`
# attribute, so without `-parameters` its parameter names are absent from the
# class file entirely and cannot be recovered. Only an implementation class that
# still reports `arg<N>` means the LocalVariableTable lookup regressed.
#
# javac is a test-environment tool only, never a Classveil runtime dependency.
#
# The run needs a writable `target/` inside this repository, so two concurrent
# runs collide (they share `target/truth-check`): run one at a time.
set -euo pipefail
cd "$(dirname "$0")/../.."

FILTER='deprecated in favor|cargo 1.38|help: if you'
WORK="$PWD/target/truth-check"
HOME_DIR="$WORK/home"
OUT="$WORK/src"
JC="$WORK/javac"

TARGET="${1:-tests/corpus/truth}"
SRC_ROOT="${2:-tests/fixtures/java-src/truth}"

case "$TARGET" in
    *.jar) KIND="jar";;
    *)     KIND="directory";;
esac

rm -rf "$WORK"; mkdir -p "$HOME_DIR" "$OUT" "$JC/classes"

# --- drive the CLI -------------------------------------------------------
cargo build -q -p classveil-cli 2>/dev/null || true
# `set -e` plus a silent redirect used to end the run with an empty report: one
# artifact whose export failed (a stale id, a wiped --home) stopped the script
# between the CLI calls and nothing was printed at all. Export failures are
# counted and named instead, so a short export is visible as such.
if ! cargo run -q -p classveil-cli -- --home "$HOME_DIR" init >/dev/null 2>&1; then
    echo "classveil init failed (is --home $HOME_DIR usable?)" >&2
    exit 1
fi
PID=$(cargo run -q -p classveil-cli -- --home "$HOME_DIR" --output json \
        project create --name truth-check 2>/dev/null \
      | grep -vE "$FILTER" \
      | python3 -c "import sys,json;print(json.load(sys.stdin)['data']['id'])")
if [ -z "$PID" ]; then
    echo "project create returned no id" >&2
    exit 1
fi
# `decompile` returns as soon as the task reaches a terminal status, while the
# result record is published by a step of its own. On a loaded machine that row
# can still be absent in the first read, which used to end this script with a
# traceback on `result.artifact_ids` - a yardstick that fails because it asked
# too early is not measuring the engine. The artifact list keyed by the task is
# the same data, it also carries each file's display name (so no second lookup
# per artifact), and it is re-read until it answers.
DECOMPILE=$(cargo run -q -p classveil-cli -- --home "$HOME_DIR" --output json \
        decompile "$KIND" --project "$PID" "$TARGET" 2>/dev/null \
      | grep -vE "$FILTER")
TASK=$(printf '%s' "$DECOMPILE" \
      | python3 -c "import sys,json;print(json.load(sys.stdin)['data']['task']['id'])" 2>/dev/null)
if [ -z "$TASK" ]; then
    echo "decompile of $TARGET reported no task" >&2
    exit 1
fi
LISTED=""
for _ in 1 2 3 4 5; do
    LISTED=$(cargo run -q -p classveil-cli -- --home "$HOME_DIR" --output json \
            artifact list --task "$TASK" 2>/dev/null | grep -vE "$FILTER" \
          | python3 -c "import sys,json;[print(i['id']+'\t'+i['display_name']) for i in json.load(sys.stdin)['data']['items']]" 2>/dev/null)
    if [ -n "$LISTED" ]; then break; fi
    sleep 1
done
if [ -z "$LISTED" ]; then
    echo "task $TASK published no artifacts" >&2
    exit 1
fi
EXPECTED=$(printf '%s\n' "$LISTED" | wc -l | tr -d ' ')

FAILED=""
while IFS=$'\t' read -r A NAME; do
    [ -n "$A" ] || continue
    case "$NAME" in *.java);; *) NAME="$NAME.java";; esac
    if ! cargo run -q -p classveil-cli -- --home "$HOME_DIR" artifact export "$A" \
            --output-file "$OUT/$NAME" >/dev/null 2>&1; then
        FAILED="$FAILED $A($NAME)"
    fi
done <<< "$LISTED"

echo "target:    $TARGET ($KIND)"
echo "sources:   $SRC_ROOT"
echo "exported:  $(find "$OUT" -name '*.java' | wc -l | tr -d ' ')/$EXPECTED artifacts"
if [ -n "$FAILED" ]; then
    echo "export failed for:$FAILED"
fi

# --- metric 1: placeholders ---------------------------------------------
count() { grep -rhoE "$1" "$OUT" 2>/dev/null | wc -l | tr -d ' ' || true; }
printf '%-24s %s\n' "classveil comments"  "$(count 'classveil:')"
printf '%-24s %s\n' "unknown expression"  "$(count 'unknown expression')"
printf '%-24s %s\n' "reasonless exprs"    "$(count 'unknown expression: unrecovered expression')"
printf '%-24s %s\n' "unknown statement"   "$(count 'unknown statement:')"
printf '%-24s %s\n' "unreadable constant" "$(count 'unreadable constant')"
printf '%-24s %s\n' "SSA id leaks"        "$(count 'var:[A-Za-z_$][^ ]*:s[0-9]+@')"
printf '%-24s %s\n' "'?' placeholders"    "$(count 'for \(\?|\? :')"
printf '%-24s %s\n' "arg<N> params"       "$(count 'arg[0-9]+')"

# A placeholder only says "not recovered" once per line, which stops being a
# worklist the moment the reasons differ per site. Group them, numbers folded
# away so `v18` and `v19` are one finding, most frequent first.
echo
echo "placeholder reasons (most frequent first):"
grep -rhoE 'classveil: unknown (expression|statement): [^*]*' "$OUT" 2>/dev/null \
  | sed -E 's/ *$//; s/\bb[0-9]+\b/bN/g; s/\bv[0-9]+\b/vN/g; s/offset [0-9]+/offset N/g; s/[0-9]+ (>|<|=)/N \1/g' \
  | sort | uniq -c | sort -rn | head -12 || true

# --- metric 2: javac, on the source as the engine wrote it --------------
# The exported files are compiled verbatim. Nothing is patched in from the
# ground-truth source: an `import` the engine failed to reconstruct has to show
# up as the `cannot find symbol` it really is.
cp "$OUT"/*.java "$JC"/ 2>/dev/null || true

CP="$TARGET"
[ -d "$TARGET" ] && CP="tests/corpus/truth"
# A real artifact almost never stands alone: `hmmp-client-core` refers to
# `hmmp-protocol`, and an unresolved import makes javac report `cannot find
# symbol` for every use of that type. Those are yardstick errors, not decompiler
# errors, and they would drown the body-level ones. `TRUTH_CHECK_CP` adds the
# sibling artifacts so the number counts what the engine lost.
[ -n "${TRUTH_CHECK_CP:-}" ] && CP="$CP:$TRUTH_CHECK_CP"
mkdir -p "$JC/classes"
# One javac run per exported file, not one run over all of them. javac parses
# every input before it attributes any, so the first *parse* error aborts the
# batch and the remaining files report nothing: a method whose body was dropped
# (`head;`) in one file used to hide every semantic error in the whole export,
# which made this number read lower than the output really is. Per-file
# compilation keeps a file's damage inside that file. `-Xmaxerrs` lifts javac's
# default 100-error cap, and `-J-Duser.language=en` pins the diagnostics in
# English, because a localized javac (错误:) otherwise makes the count read zero
# on a machine set to another language. `-d` refuses a missing directory, so an
# unguarded run could report zero errors while having compiled nothing; a run
# that exits non-zero without an `error:` line is surfaced as its own failure.
LOGS="$JC/logs"
rm -rf "$LOGS"; mkdir -p "$LOGS"
cat > "$WORK/javac-one.sh" <<'SH'
#!/bin/bash
# xargs appends the file it feeds, so the fixed arguments shift left by one and
# the source arrives last. Reading them by name keeps that visible: a swapped
# pair makes `-d` point at a .java file and every compile then dies in the shell
# while the metric still reports zero errors.
classes="$1"; cp="$2"; logs="$3"; java="$4"
name=$(basename "${java%.java}")
if ! javac -J-Duser.language=en -J-Duser.country=US -nowarn -proc:none \
        -Xmaxerrs 100000 -d "$classes" -cp "$cp" "$java" > "$logs/$name.log" 2>&1; then
    if ! grep -qE 'error:|错误:' "$logs/$name.log"; then
        printf '%s: javac exited non-zero without an error line\n' "$java" >> "$logs/$name.log"
    fi
fi
exit 0
SH
chmod +x "$WORK/javac-one.sh"
find "$JC" -maxdepth 1 -name '*.java' -print0 \
    | xargs -0 -P 8 -n 1 "$WORK/javac-one.sh" "$JC/classes" "$CP" "$LOGS"
# Every exported file must have produced a log; a compile that never started
# would otherwise leave the error count silently low.
EXPECTED_LOGS=$(find "$JC" -maxdepth 1 -name '*.java' | wc -l | tr -d ' ')
COUNTED_LOGS=$(find "$LOGS" -name '*.log' | wc -l | tr -d ' ')
if [ "$EXPECTED_LOGS" != "$COUNTED_LOGS" ]; then
    printf 'javac ran on %s of %s exported files\n' "$COUNTED_LOGS" "$EXPECTED_LOGS" >&2
    exit 1
fi
JAVAC_OUTPUT=$(cat "$LOGS"/*.log 2>/dev/null || true)
JAVAC_ERRORS=$(printf '%s\n' "$JAVAC_OUTPUT" | grep -cE 'error:|错误:' || true)
[ -n "$JAVAC_ERRORS" ] || JAVAC_ERRORS=0
printf '%-24s %s\n' "javac errors" "$JAVAC_ERRORS"
# `missing method body, or declare abstract` is the one javac message that
# proves a recovered body was thrown away: the method is spelled as a prototype
# in a class, which is never legal. It is called out separately because it is
# damage of a different class than the `cannot find symbol` lines a lost type or
# import produces. A file that fails to parse never reaches attribution, so this
# count is a floor, not a total - `illegal start of expression` has to go to zero
# before it can be read.
DROPPED=$(printf '%s\n' "$JAVAC_OUTPUT" | grep -c 'missing method body' || true)
printf '%-24s %s\n' "bodies dropped" "${DROPPED:-0}"
if [ "$JAVAC_ERRORS" -gt 0 ]; then
    printf '%s\n' "$JAVAC_OUTPUT" | grep -E 'error:|错误:' | sed "s#$JC/##" | sort | uniq -c | sort -rn | head -12 || true
fi

# --- metric 3: method signatures lost ----------------------------------
if [ -d "$SRC_ROOT" ]; then
    python3 - "$OUT" "$SRC_ROOT" <<'PY'
import pathlib, re, sys
out, src_root = map(pathlib.Path, sys.argv[1:3])
SIG = re.compile(r'^\s*(?:public|private|protected|static|final|synchronized|abstract)[\w\s<>,\[\]?.]*?\s(\w+)\s*\(')
def names(root, glob):
    found = set()
    for path in sorted(root.rglob(glob)):
        for line in path.read_text(encoding='utf-8', errors='replace').splitlines():
            if line.lstrip().startswith('//') or line.lstrip().startswith('*'):
                continue
            match = SIG.match(line)
            if match and match.group(1) not in ('if', 'for', 'while', 'switch', 'return', 'catch'):
                found.add(match.group(1))
    return found
src = names(src_root, '*.java')
dec = names(out, '*.java')
missing = sorted(src - dec)
print(f"{'methods in source':<24} {len(src)}")
print(f"{'methods recovered':<24} {len(src & dec)}")
print(f"{'methods missing':<24} {len(missing)}" + (f"  <- {', '.join(missing[:8])}" if missing else ''))
PY
fi

echo "artifacts kept in $OUT for inspection"
