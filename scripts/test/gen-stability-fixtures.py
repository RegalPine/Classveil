#!/usr/bin/env python3
"""Generate the M7 stability fixtures (JRX-TECH-017 §18.4, M7-WF-02).

The tracked corpus has no method that is large or deep enough to make a stage
timing meaningful: the biggest javac sample is a few dozen instructions, so a
regression that only shows up at 10^4 instructions per method or at 10^1 nesting
levels would never be observed. This script produces the two shapes:

* `HugeMethod` — one method whose Code array approaches the JVMS §4.7.3
  65 535-byte method-size ceiling. Straight-line `a += x*k + c;` statements
  keep it frame-free (no StackMapTable growth), so the stress lands on the
  lifting / expression-recovery path rather than on frame parsing.
* `DeepNested` — 24 syntactically nested conditionals and loops, which is what
  the control-flow recovery region stack actually has to unwind.

`javac` is a test-environment tool only; it is never a Classveil runtime
dependency (same rule as build-corpus.sh). The generated `HugeMethod.java` is
written to a scratch directory because it is thousands of near-identical lines;
`DeepNested.java` is small and readable so it is committed under
`tests/fixtures/java-src/m7/` next to the other hand-authored fixtures. The
compiled `.class` files are committed under `tests/corpus/stability/` so the
stability tests run without a JDK.

Usage: python3 scripts/test/gen-stability-fixtures.py [javac-path]
"""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRATCH = ROOT / "target" / "stability-src"
OUT = ROOT / "tests" / "corpus" / "stability"
DEEP_SOURCE = ROOT / "tests" / "fixtures" / "java-src" / "m7" / "DeepNested.java"

# Statements per method. Calibrated so each emitted Code array stays under the
# JVMS 4.7.3 65 535-byte ceiling with margin (~50 KiB per method here).
HUGE_STATEMENTS = 6000
HUGE_METHODS = 4
DEEP_LEVELS = 24


def huge_method_source() -> str:
    methods = []
    for index in range(HUGE_METHODS):
        body = "\n".join(
            f"        a += x * {k % 97 + 1} + {k % 1009};" for k in range(HUGE_STATEMENTS)
        )
        methods.append(
            f"    public static int block{index}(int x) {{\n"
            f"        int a = {index};\n{body}\n        return a;\n    }}"
        )
    return (
        "public class HugeMethod {\n" + "\n".join(methods) + "\n}\n"
    )


def deep_source() -> str:
    """24 levels of alternating conditionals and counted loops."""
    opens: list[str] = []
    closes: list[str] = []
    for level in range(DEEP_LEVELS):
        pad = "    " * (level + 2)
        if level % 2 == 0:
            opens.append(f"{pad}if (acc > {level}) {{")
            opens.append(f"{pad}    acc -= {level + 1};")
        else:
            opens.append(f"{pad}for (int i{level} = 0; i{level} < 2; i{level}++) {{")
            opens.append(f"{pad}    acc += i{level} * {level};")
        closes.append(f"{pad}}}")
    # Innermost block closes first, so the emitted braces stay balanced.
    body = "\n".join(opens) + "\n" + "\n".join(reversed(closes))
    return (
        "public class DeepNested {\n"
        "    public static int run(int acc) {\n"
        f"{body}\n        return acc;\n    }}\n"
        "}\n"
    )


def compile_into(javac: str, sources: list[Path]) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    command = [
        javac,
        "-g",
        "-encoding",
        "UTF-8",
        "-d",
        str(OUT),
        *[str(path) for path in sources],
    ]
    subprocess.run(command, check=True)


def report() -> None:
    for name in ("HugeMethod.class", "DeepNested.class"):
        path = OUT / name
        print(f"{name}: {path.stat().st_size} bytes")


def main() -> int:
    javac = sys.argv[1] if len(sys.argv) > 1 else "javac"
    SCRATCH.mkdir(parents=True, exist_ok=True)
    huge = SCRATCH / "HugeMethod.java"
    huge.write_text(huge_method_source(), encoding="utf-8")
    DEEP_SOURCE.parent.mkdir(parents=True, exist_ok=True)
    DEEP_SOURCE.write_text(deep_source(), encoding="utf-8")
    compile_into(javac, [huge, DEEP_SOURCE])
    report()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
