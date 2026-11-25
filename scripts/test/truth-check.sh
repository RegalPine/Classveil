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
#   2. javac errors   - the exported source must compile. Import statements are a
#                       documented non-goal of the decompiler, so the imports
#                       found in the ground-truth source are spliced into the
#                       exported file first; that isolates *body* correctness,
#                       which is what this roadmap changes.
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
cargo run -q -p classveil-cli -- --home "$HOME_DIR" init >/dev/null 2>&1
PID=$(cargo run -q -p classveil-cli -- --home "$HOME_DIR" --output json \
        project create --name truth-check 2>/dev/null \
      | grep -vE "$FILTER" \
      | python3 -c "import sys,json;print(json.load(sys.stdin)['data']['id'])")
ARTIFACTS=$(cargo run -q -p classveil-cli -- --home "$HOME_DIR" --output json \
        decompile "$KIND" --project "$PID" "$TARGET" 2>/dev/null \
      | grep -vE "$FILTER" \
      | python3 -c "import sys,json;print(' '.join(json.load(sys.stdin)['data']['result']['artifact_ids']))")

for A in $ARTIFACTS; do
    NAME=$(cargo run -q -p classveil-cli -- --home "$HOME_DIR" --output json \
            artifact show "$A" 2>/dev/null | grep -vE "$FILTER" \
            | python3 -c "import sys,json;print(json.load(sys.stdin)['data']['display_name'])" 2>/dev/null)
    [ -n "$NAME" ] || continue
    case "$NAME" in *.java);; *) NAME="$NAME.java";; esac
    cargo run -q -p classveil-cli -- --home "$HOME_DIR" artifact export "$A" \
        --output-file "$OUT/$NAME" >/dev/null 2>&1
done

echo "target:    $TARGET ($KIND)"
echo "sources:   $SRC_ROOT"
echo "exported:  $(find "$OUT" -name '*.java' | wc -l | tr -d ' ') files"

# --- metric 1: placeholders ---------------------------------------------
count() { grep -rhoE "$1" "$OUT" 2>/dev/null | wc -l | tr -d ' ' || true; }
printf '%-24s %s\n' "classveil comments"  "$(count 'classveil:')"
printf '%-24s %s\n' "unknown expression"  "$(count 'unknown expression')"
printf '%-24s %s\n' "unrecovered expr"    "$(count 'unrecovered expression')"
printf '%-24s %s\n' "unknown statement"   "$(count 'unknown statement:')"
printf '%-24s %s\n' "unreadable constant" "$(count 'unreadable constant')"
printf '%-24s %s\n' "SSA id leaks"        "$(count 'var:[A-Za-z_$][^ ]*:s[0-9]+@')"
printf '%-24s %s\n' "'?' markers"         "$(count '[?]')"
printf '%-24s %s\n' "arg<N> params"       "$(count 'arg[0-9]+')"

# --- metric 2: javac, with ground-truth imports spliced in --------------
python3 - "$OUT" "$SRC_ROOT" "$JC" <<'PY'
import pathlib, re, shutil, sys
out, src_root, jc = map(pathlib.Path, sys.argv[1:4])
sources = {}
for path in src_root.rglob('*.java'):
    sources.setdefault(path.stem, path)
imports = re.compile(r'^\s*import\s+[^;]+;', re.M)
for java in sorted(out.glob('*.java')):
    text = java.read_text(encoding='utf-8')
    twin = sources.get(java.stem)
    if twin is not None:
        extra = [line for line in imports.findall(twin.read_text(encoding='utf-8'))
                 if '.target/truth-check' not in line]
        if extra:
            lines = text.splitlines()
            at = next((i for i, l in enumerate(lines) if not l.startswith('package ')), 0)
            lines[at:at] = extra
            text = "\n".join(lines) + "\n"
    (jc / java.name).write_text(text, encoding='utf-8')
PY

CP="$TARGET"
[ -d "$TARGET" ] && CP="tests/corpus/truth"
mkdir -p "$JC/classes"
# `javac -d` refuses a missing directory, so an unguarded run would report zero
# errors while having compiled nothing. Capture the status, then count `error:`
# lines, and surface a non-zero exit that produced no error line as its own
# failure - a yardstick must never pass by accident. `-J-Duser.language=en`
# pins the diagnostics in English, because a localized javac (错误:) otherwise
# makes the error count read zero on a machine set to another language.
if JAVAC_OUTPUT=$(javac -J-Duser.language=en -J-Duser.country=US \
    -nowarn -proc:none -d "$JC/classes" -cp "$CP" "$JC"/*.java 2>&1); then
    JAVAC_STATUS=0
else
    JAVAC_STATUS=1
fi
JAVAC_ERRORS=$(printf '%s\n' "$JAVAC_OUTPUT" | grep -cE 'error:|错误:' || true)
[ -n "$JAVAC_ERRORS" ] || JAVAC_ERRORS=0
printf '%-24s %s\n' "javac errors" "$JAVAC_ERRORS"
if [ "$JAVAC_ERRORS" -gt 0 ]; then
    printf '%s\n' "$JAVAC_OUTPUT" | grep -E 'error:|错误:' | sed 's#.*/javac/##' | sort | uniq -c | sort -rn | head -12 || true
elif [ "$JAVAC_STATUS" -ne 0 ]; then
    echo "javac exited non-zero without an error line:"
    printf '%s\n' "$JAVAC_OUTPUT" | head -5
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
