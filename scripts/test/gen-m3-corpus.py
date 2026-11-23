#!/usr/bin/env python3
"""Deterministic M3 analysis corpus generator (JRX-M3-012 §5).

Modes:
  generate  - write tests/corpus/m3/synthetic samples + .m3-manifest.json
  finalize  - scan m3 javac outputs, merge metadata, write
              tests/corpus/m3/manifest.json

Reuses the M1 synthetic assembler without modifying it. Output is
byte-deterministic. Expected statuses are specification-derived
pipeline results (MethodAnalyzer aggregate), not recorded from tool
output.
"""

import hashlib
import importlib.util
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORPUS = ROOT / "tests" / "corpus" / "m3"
GENERATOR = "classveil-m3-gen-1"

_spec = importlib.util.spec_from_file_location(
    "m1gen", ROOT / "scripts" / "test" / "gen-synthetic-corpus.py"
)
m1 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(m1)
Pool = m1.Pool
u2, u4 = m1.u2, m1.u4
code_payload = m1.code_payload
build_class = m1.build_class

SAMPLES = []


def add(path, name, category, status, spec, methods, major=49):
    pool = Pool()
    this = pool.class_(name)
    sup = pool.class_("java/lang/Object")
    data = build_class(pool, this=this, super_=sup, methods=methods,
                       major=major)
    SAMPLES.append((f"synthetic/{path}", data, category, status, spec, major))


def m(flags, name, desc, stack, locals_, code, exc=()):
    return (flags, name, desc,
            [("Code", code_payload(stack, locals_, code, exc, []))])


# ---- structure samples -------------------------------------------------

# M3-01 linear single block: iconst_1 iconst_2 iadd istore_0 iload_0 ireturn
# (branch-free: full pipeline Complete even without StackMapTable)
add("m3_01_linear.class", "M301Linear", "M3-CFG-BASIC", "Complete",
    "JRX-M3-012 6.1; JRX-M3-002",
    [m(0x0009, "compute", "(II)I", 4, 2,
       bytes([0x04, 0x05, 0x60, 0x3B, 0x1A, 0xAC]))], major=52)

# M3-02 diamond with locals join at 11 (major 49: structural stages run,
# semantic stages Unsupported per frozen plan decision 7)
add("m3_02_diamond.class", "M302Diamond", "M3-CFG-BRANCH", "Unsupported",
    "JRX-M3-003 7; JRX-M3-007 (join phi); plan decision 7",
    [m(0x0009, "branch", "(I)V", 4, 4, bytes([
        0x1A, 0x99, 0x00, 0x08,           # iload_0; ifeq +8 -> 9 (else)
        0x04, 0x3C,                        # 4: iconst_1; istore_1
        0xA7, 0x00, 0x05,                  # 6: goto +5 -> 11
        0x05, 0x3C,                        # 9: iconst_2; istore_1
        0x1B, 0x3D, 0xB1,                  # 11 join: iload_1; istore_2; return
    ]))])

# M3-03 do-while loop (irreducible-tolerant shape, back edge 10 -> 5)
add("m3_03_loop.class", "M303Loop", "M3-LOOP", "Unsupported",
    "JRX-M3-005 back edge / natural loop; plan decision 7",
    [m(0x0009, "loop", "(I)V", 4, 2, bytes([
        0x03, 0x3B,                         # 0: iconst_0; istore_0
        0xA7, 0x00, 0x06,                   # 2: goto +6 -> 8 (test)
        0x84, 0x00, 0x01,                   # 5: iinc 0 by 1
        0x1A, 0x06,                         # 8: iload_0; iconst_3
        0xA1, 0xFF, 0xFB,                   # 10: if_icmplt -> 5 (off -5)
        0xB1,                               # 13: return
    ]))])

# M3-04 nested loops (inner back edge 17 -> 9; outer 23 -> 2)
add("m3_04_nested.class", "M304Nested", "M3-LOOP-NEST", "Unsupported",
    "JRX-M3-005 9 (nesting forest)",
    [m(0x0009, "nested", "(I)V", 4, 2, bytes([
        0x03, 0x3B,                         # 0..1 outer init
        0x1A, 0x06,                         # 2..3 outer test pushes
        0xA2, 0x00, 0x16,                   # 4..6 if_icmpge -> 26 (exit)
        0x03, 0x3C,                         # 7..8 inner init
        0x1B, 0x08,                         # 9..10 inner test pushes
        0xA2, 0x00, 0x09,                   # 11..13 if_icmpge -> 20
        0x84, 0x01, 0x01,                   # 14..16 iinc 1
        0xA7, 0xFF, 0xF8,                   # 17..19 goto -> 9 (off -8)
        0x84, 0x00, 0x01,                   # 20..22 iinc 0
        0xA7, 0xFF, 0xEB,                   # 23..25 goto -> 2 (off -21)
        0xB1,                               # 26: return
    ]))])

# M3-05 tableswitch fan-out (switch @1 occupies 1..27)
_SW = u4(34) + u4(0) + u4(2) + u4(27) + u4(31) + u4(34)
add("m3_05_tableswitch.class", "M305Table", "M3-SWITCH", "Unsupported",
    "JRX-M3-003 15 (tableswitch)",
    [m(0x0009, "switched", "(I)I", 4, 2,
       bytes([0x1A, 0xAA, 0x00, 0x00]) + _SW + bytes([
           0x00,                            # 28: nop (arm0)
           0xA7, 0x00, 0x06,                # 29: goto -> 35
           0xA7, 0x00, 0x03,                # 32: goto -> 35
           0x04, 0xAC,                      # 35: iconst_1; ireturn
       ]))])

# M3-06 lookupswitch (default -> 35, keys 7 -> 28, 9 -> 32)
_LK = u4(34) + u4(2) + u4(7) + u4(27) + u4(9) + u4(31)
add("m3_06_lookupswitch.class", "M306Lookup", "M3-SWITCH", "Unsupported",
    "JRX-M3-003 15 (lookupswitch)",
    [m(0x0009, "lookup", "(I)I", 4, 2,
       bytes([0x1A, 0xAB, 0x00, 0x00]) + _LK + bytes([
           0x00,
           0xA7, 0x00, 0x06,
           0xA7, 0x00, 0x03,
           0x04, 0xAC,
       ]))])

# M3-07 guarded athrow with handler popping the exception
add("m3_07_trycatch.class", "M307TryCatch", "M3-EXCEPTION", "Unsupported",
    "JRX-M3-003 9; JRX-M3-007 handler frame",
    [m(0x0009, "guarded", "()V", 2, 2, bytes([
        0x01, 0xBF,                         # 0: aconst_null; athrow
        0x00, 0x00,                         # 2,3 dead nops past the guard
        0x4C, 0xB1,                         # 4: handler astore_1; return
    ]), exc=[(0, 2, 4, 0)])])

# M3-08 finally: handler rethrows inside the second guard
add("m3_08_finally.class", "M308Finally", "M3-EXCEPTION", "Unsupported",
    "JVMS 2.6.4.1; JRX-M3-003 9",
    [m(0x0009, "fin", "()V", 2, 3, bytes([
        0x01, 0xBF,                         # 0..1 guarded throw
        0x4C,                               # 2 handler1 stores it
        0x2B, 0xBF,                         # 3..4 rethrow (inside guard 2)
        0x4D, 0xB1,                         # 5 handler2; return
    ]), exc=[(0, 2, 2, 0), (3, 5, 5, 0)])])

# M3-09 overlapping guards, first match wins. The guarded region covers
# only the leading return; both handlers sit on otherwise unreachable
# offsets, testing unreachable-handler modelling.
add("m3_09_overlap.class", "M309Overlap", "M3-EXCEPTION", "Unsupported",
    "JRX-M3-003 9 first match",
    [m(0x0009, "overlap", "()V", 2, 3, bytes(
        [0xB1] + [0x00] * 5 + [0x4C, 0xB1, 0x4D, 0xB1]
    ), exc=[(0, 3, 6, 0), (1, 4, 8, 0)])])

# M3-10 dead code after return (unreachable self loop)
add("m3_10_dead_code.class", "M310Dead", "M3-REACH", "Unsupported",
    "JRX-M3-002 11 (reachability)",
    [m(0x0009, "dead", "()V", 2, 1, bytes([
        0xB1,                               # 0: return
        0xA7, 0x00, 0x00,                   # 1: goto -> 1 (dead self loop)
        0xB1,                               # 4: return (dead)
    ]))])

# M3-11 irreducible two-entry cycle (stack consistent (I)V)
add("m3_11_irreducible.class", "M311Irreducible", "M3-IRREDUCIBLE",
    "Unsupported", "JRX-M3-005 10 (irreducible flagged); plan decision 7",
    [m(0x0009, "irred", "(I)V", 4, 2, bytes([
        0x1A, 0x99, 0x00, 0x07,             # 0..3 entry -> {b1@4, b2@8}
        0x1A, 0x99, 0x00, 0x07,             # 4..7 b1 -> {b2@8, b3@12}
        0x1A, 0x99, 0xFF, 0xFB,             # 8..11 b2 -> {b3@12, b1@4}
        0x1A, 0x99, 0xFF, 0xF7,             # 12..15 b3 -> {b1@4? off -9 -> 4?}
        0xB1,                               # 16: return (entry)
    ]))])

# M3-12 back edge to the entry block (goto 0 loop)
add("m3_12_backedge_entry.class", "M312Backedge", "M3-LOOP", "Unsupported",
    "JRX-M3-003 7 (entry predecessors legal)",
    [m(0x0009, "spin", "(I)V", 4, 2, bytes([
        0x1A, 0x99, 0x00, 0x06,             # 0..3 header test
        0xA7, 0xFF, 0xFC,                   # 4..6 goto -> 1? back edge to hdr
        0x1A, 0x57,                         # 7: body reload+pop
        0xA7, 0xFF, 0xF7,                   # 9..11 goto -> 0
        0xB1,                               # 12: return
    ]))])

# M3-13 large method pressure sample (~5k instructions, JRX-M3-012 §6.7)
add("m3_13_big_method.class", "M313Big", "M3-BIG", "Unsupported",
    "JRX-M3-012 6.7 (pressure shape); plan decision 7",
    [m(0x0009, "big", "(I)V", 4, 3,
       bytes([0x1A, 0x99, 0x00, 0x08])          # 0..3 ifeq -> 9 (else)
       + bytes([0x04, 0x3C])                    # 4..5
       + bytes([0xA7, 0x00, 0x05])               # 6..8 goto 11
       + bytes([0x05, 0x3C])                     # 9..10
       + bytes([0x00] * 5000)                    # 11..5010 nop chain
       + bytes([0x1B, 0x3D])                     # live tail
       + bytes([0xB1]))])

# M3-14 legacy subroutine under major 50: Unsupported
add("m3_14_subroutine.class", "M314Sub", "M3-LEGACY", "Unsupported",
    "JRX-M2-005 8.4 / plan decision 7 (jsr/ret)",
    [m(0x0009, "sub", "()V", 4, 1, bytes([
        0xA8, 0x00, 0x03,                   # 0: jsr -> 3
        0x00,                               # 3: nop (subroutine body start)
        0xA9, 0x00,                         # 4: ret 0
        0xB1,                               # 6: return
    ]), exc=[])], major=50)

# M3-15 structurally invalid branch target: Failed
add("m3_15_invalid_branch.class", "M315Invalid", "M3-INVALID", "Failed",
    "JRX-M3-003 13; plan decision 7 (verdict Failed -> skipped)",
    [m(0x0009, "bad", "()V", 2, 1, bytes([
        0xA7, 0x7F, 0xFF,                   # 0: goto +32767 (outside code)
        0xB1,
    ]))])

# M3-16 descriptor/literal exact facts (branch-free, full pipeline)
add("m3_16_type_facts.class", "M316Types", "M3-TYPE", "Complete",
    "JRX-M3-010 6 (descriptor facts)",
    [m(0x0009, "facts", "(I)I", 4, 2, bytes([
        0x08, 0x3B,                         # 0..1 iconst_5; istore_0
        0x1A, 0x08, 0x60,                   # 2..4 iload_0; iconst_5; iadd
        0xAC,                               # 5: ireturn
    ]))], major=52)

# M3-17 liveness chain (branch-free, full pipeline)
add("m3_17_liveness.class", "M317Live", "M3-DATAFLOW", "Complete",
    "JRX-M3-009 12 (liveness instance facts)",
    [m(0x0009, "live", "(I)V", 4, 3, bytes([
        0x1A, 0x3C,                         # iload_0; istore_1
        0x1B, 0x3D,                         # iload_1; istore_2
        0xB1,
    ]))], major=52)


def generate():
    out = CORPUS / "synthetic"
    out.mkdir(parents=True, exist_ok=True)
    manifest = []
    for path, data, category, status, spec_ref, major in SAMPLES:
        (CORPUS / path).write_bytes(data)
        manifest.append({
            "path": path,
            "test_category": category,
            "expected_status": status,
            "specification_reference": spec_ref,
            "origin": "synthetic-m3",
            "generator": GENERATOR,
        })
    (CORPUS / ".m3-manifest.json").write_text(json.dumps(manifest, indent=2))
    print(f"m3 generate: {len(manifest)} synthetic samples")


def finalize_major(path_str):
    return None


# javac fixtures whose specification-derived aggregate is Partial: the
# caught throwables are outside BuiltinHierarchy, so the M2 verdict is
# Incomplete (CV-SEM-META-001) and the pipeline keeps Partial (R-004:
# missing hierarchy never becomes a silent Complete).
JAVA8_PARTIAL = {
    "TryCatchBasic.class",
    "TryCatchMulti.class",
    "TryFinallyNested.class",
}


def finalize():
    entries = json.loads((CORPUS / ".m3-manifest.json").read_text())
    java8 = CORPUS / "java8"
    if java8.exists():
        for class_file in sorted(java8.rglob("*.class")):
            rel = class_file.relative_to(CORPUS).as_posix()
            partial = class_file.name in JAVA8_PARTIAL
            entries.append({
                "path": rel,
                "test_category": "javac-analysis",
                "expected_status": "Partial" if partial else "Complete",
                "specification_reference": (
                    "JRX-M3-012 6 (javac shapes); R-004 hierarchy gap"
                    if partial else "JRX-M3-012 6 (javac shapes)"),
                "origin": "javac-local",
                "compiler": "javac 1.8.0_202",
                "source_fixture": "tests/fixtures/java-src/m3",
                "notes": "-g",
            })
    for entry in entries:
        data = (CORPUS / entry["path"]).read_bytes()
        entry["case_id"] = "M3-CORPUS-" + hashlib.sha256(
            entry["path"].encode()).hexdigest()[:12].upper()
        entry["sha256"] = hashlib.sha256(data).hexdigest()
        major = int.from_bytes(data[6:8], "big")
        minor = int.from_bytes(data[4:6], "big")
        entry["class_version"] = f"{major}.{minor}"
    entries.sort(key=lambda e: e["path"])
    (CORPUS / "manifest.json").write_text(json.dumps(entries, indent=2) + "\n")
    (CORPUS / ".m3-manifest.json").unlink()
    print(f"m3 manifest.json: {len(entries)} samples")


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "generate"
    if mode == "generate":
        generate()
    elif mode == "finalize":
        finalize()
    else:
        raise SystemExit(f"unknown mode: {mode}")
