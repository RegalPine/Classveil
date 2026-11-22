#!/usr/bin/env python3
"""Deterministic M2 semantic corpus generator (JRX-M2-010 §4, DS-001..012).

Modes:
  generate  - write tests/corpus/m2/synthetic samples + .m2-manifest.json
  finalize  - scan m2 javac outputs, merge metadata, write
              tests/corpus/m2/manifest.json

Reuses the M1 synthetic assembler (Pool/code_payload/build_class) without
modifying it. All samples are self-authored; output is byte-deterministic.
Expected statuses are specification-derived, not recorded from tool output.
"""

import hashlib
import importlib.util
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORPUS = ROOT / "tests" / "corpus" / "m2"
GENERATOR = "classveil-m2-gen-1"

_spec = importlib.util.spec_from_file_location(
    "m1gen", ROOT / "scripts" / "test" / "gen-synthetic-corpus.py"
)
m1 = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(m1)
Pool = m1.Pool
u1, u2, u4 = m1.u1, m1.u2, m1.u4
code_payload = m1.code_payload
build_class = m1.build_class

SAMPLES = []  # (path, bytes, category, expected_status, spec_ref, notes)


def emit(path, data, category, status, spec, notes=""):
    SAMPLES.append((path, data, category, status, spec, notes))


def method(pool, flags, name, desc, max_stack, max_locals, code, exc=(), table=None):
    nested = []
    if table is not None:
        nested.append((pool.utf8("StackMapTable"), table))
    return (flags, name, desc,
            [("Code", code_payload(max_stack, max_locals, code, exc, nested))])


def frames(*entries):
    """StackMapTable payload from raw frame byte sequences."""
    return u2(len(entries)) + b"".join(entries)


def same(delta):
    assert 0 <= delta <= 63
    return u1(delta)


def same1(delta, item):
    assert 0 <= delta <= 63
    return u1(64 + delta) + item


def full(delta, locals_, stack):
    return (u1(255) + u2(delta) + u2(len(locals_)) + b"".join(locals_)
            + u2(len(stack)) + b"".join(stack))


def obj(pool_index):
    return u1(7) + u2(pool_index)


VT_INT = u1(1)
VT_FLOAT = u1(2)
VT_LONG = u1(4)
VT_NULL = u1(5)


def base_class(name, major=52, methods=(), fields=(), interfaces=()):
    pool = Pool()
    this = pool.class_(name)
    sup = pool.class_("java/lang/Object")
    return pool, this, sup


# ---- DS-001: primitive constants, arithmetic, conversions ----
def ds001():
    pool, this, sup = base_class("Ds001Primitives")
    code = bytes([0x04, 0x05, 0x60, 0x85, 0x0A, 0x61, 0x88, 0xAC])
    m = method(pool, 0x0009, "compute", "()I", 4, 0, code)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/ds001_primitives.class", data, "DS-001", "Passed",
         "JRX-M2-010 DS-001; JVMS 6.5 arithmetic/conversion")


# ---- DS-002: stack manipulation forms ----
def ds002():
    pool, this, sup = base_class("Ds002Stack")
    code = bytes([
        0x04, 0x59, 0x57, 0x57,              # iconst_1 dup pop pop
        0x0A, 0x5C, 0x58, 0x58,              # lconst_1 dup2 pop2 pop2
        0x04, 0x05, 0x5F, 0x57, 0x57,        # iconst_1 iconst_2 swap pop pop
        0x04, 0x05, 0x5A, 0x58, 0x57,        # dup_x1 pop2 pop
        0xB1,
    ])
    m = method(pool, 0x0009, "forms", "()V", 6, 0, code)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/ds002_stack.class", data, "DS-002", "Passed",
         "JRX-M2-010 DS-002; JVMS 6.5 dup/swap/pop")


# ---- DS-003: locals, iinc, wide ----
def ds003():
    pool, this, sup = base_class("Ds003Locals")
    code = bytes([
        0x08, 0x3B, 0x84, 0x00, 0x01, 0x1A, 0x57,   # iconst_5 istore_0 iinc iload_0 pop
        0x0A, 0x40, 0x1F, 0x58,                     # lconst_1 lstore_1 lload_1 pop2
        0x03, 0xC4, 0x36, 0x01, 0x2C,               # iconst_0 wide istore 300
        0xC4, 0x84, 0x01, 0x2C, 0x00, 0x01,         # wide iinc 300 by 1
        0xC4, 0x15, 0x01, 0x2C, 0x57,               # wide iload 300 pop
        0xB1,
    ])
    m = method(pool, 0x0009, "locals", "()V", 4, 302, code)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/ds003_locals.class", data, "DS-003", "Passed",
         "JRX-M2-010 DS-003; JVMS 6.5 wide/iinc")


# ---- DS-004: arrays ----
def ds004():
    pool, this, sup = base_class("Ds004Arrays")
    string = pool.class_("java/lang/String")
    matrix = pool.class_("[[I")
    code = bytes([
        0x06, 0xBC, 0x0A, 0x4B,                     # iconst_3 newarray int astore_0
        0x2A, 0x03, 0x08, 0x4F,                     # aload_0 iconst_0 iconst_5 iastore
        0x2A, 0x03, 0x2E, 0x57,                     # aload_0 iconst_0 iaload pop
        0x2A, 0xBE, 0x57,                           # aload_0 arraylength pop
        0x05, 0x05, 0xC5, 0x00, matrix, 0x02, 0x4B,   # iconst_2 iconst_2 multianewarray [[I dim 2 astore_0
        0x05, 0xBD, 0x00, string, 0x4B,             # iconst_2 anewarray String astore_0
        0x2A, 0x03, 0x01, 0x53,                     # aload_0 iconst_0 aconst_null aastore
        0x2A, 0x03, 0x32, 0x57,                     # aload_0 iconst_0 aaload pop
        0xB1,
    ])
    m = method(pool, 0x0009, "arrays", "()V", 4, 1, code)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/ds004_arrays.class", data, "DS-004", "Passed",
         "JRX-M2-010 DS-004; JVMS 6.5 array instructions")


# ---- DS-005: control flow (branch + switch) ----
def ds005():
    pool, this, sup = base_class("Ds005Control")
    # 0 iconst_0; 1 ifeq->8; 4 iconst_1; 5 goto->9; 8 iconst_2; 9 ireturn
    code = bytes([0x03, 0x99, 0x00, 0x07, 0x04, 0xA7, 0x00, 0x04, 0x05, 0xAC])
    table = frames(same(8), same1(0, VT_INT))
    m = method(pool, 0x0009, "branch", "()I", 2, 0, code, table=table)
    # lookupswitch at 1: opcode byte at 1, default must be 4-aligned ->
    # 2 padding bytes (offsets 2,3); operands occupy 4..19; code resumes 20.
    # 20 iconst_3; 21 ireturn (default); 22 iconst_2; 23 ireturn (case 1)
    sw = bytes([0x04, 0xAB]) + b"\x00\x00"
    sw += struct.pack(">i", 19)          # default -> 1+19=20
    sw += struct.pack(">i", 1)           # npairs
    sw += struct.pack(">ii", 1, 21)      # match 1 -> 1+21=22
    assert len(sw) == 20
    sw += bytes([0x06, 0xAC])            # 20: iconst_3 ireturn
    sw += bytes([0x05, 0xAC])            # 22: iconst_2 ireturn
    table_sw = frames(same(20), same(1))
    m_sw = method(pool, 0x0009, "switch", "()I", 1, 0, sw, table=table_sw)
    data = build_class(pool, this=this, super_=sup, methods=[m, m_sw])
    emit("synthetic/ds005_control.class", data, "DS-005", "Passed",
         "JRX-M2-010 DS-005; JVMS 6.5 branch/lookupswitch")


# ---- DS-006: five invocation kinds ----
def ds006():
    pool, this, sup = base_class("Ds006Invoke")
    sb = pool.class_("java/lang/StringBuilder")
    sb_init = pool.methodref(sb, pool.nat("<init>", "()V"))
    append = pool.methodref(sb, pool.nat("append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;"))
    to_string = pool.methodref(sb, pool.nat("toString", "()Ljava/lang/String;"))
    al = pool.class_("java/util/ArrayList")
    al_init = pool.methodref(al, pool.nat("<init>", "()V"))
    list_ = pool.class_("java/util/List")
    size = pool.ifmethodref(list_, pool.nat("size", "()I"))
    helper_nat = pool.nat("helper", "()V")
    helper = pool.methodref(this, helper_nat)
    text = pool.string("x")
    code = bytes([
        0xBB, 0x00, sb, 0x59, 0xB7, 0x00, sb_init, 0x4B,   # new SB dup init astore_0
        0x2A, 0x12, text, 0xB6, 0x00, append, 0x57,        # aload_0 ldc append pop
        0x2A, 0xB6, 0x00, to_string, 0x57,                 # aload_0 toString pop
        0xBB, 0x00, al, 0x59, 0xB7, 0x00, al_init,         # new ArrayList dup init
        0xB9, 0x00, size, 0x01, 0x00, 0x57,                # invokeinterface size count 1 pop
        0xB8, 0x00, helper,                                # invokestatic helper
        0xB1,
    ])
    m = method(pool, 0x0009, "invoke", "()V", 4, 1, code)
    h = method(pool, 0x000A, "helper", "()V", 0, 0, bytes([0xB1]))
    data = build_class(pool, this=this, super_=sup, methods=[m, h])
    emit("synthetic/ds006_invoke.class", data, "DS-006", "Passed",
         "JRX-M2-010 DS-006; JVMS 6.5 invoke*")


# ---- DS-007: field access ----
def ds007():
    pool, this, sup = base_class("Ds007Fields")
    sf = pool.fieldref(this, pool.nat("sf", "I"))
    f = pool.fieldref(this, pool.nat("f", "I"))
    obj_init = pool.methodref(sup, pool.nat("<init>", "()V"))
    test_init = pool.methodref(this, pool.nat("<init>", "()V"))
    code = bytes([
        0xB2, 0x00, sf, 0x04, 0x60, 0xB3, 0x00, sf,        # getstatic sf iconst_1 iadd putstatic
        0xBB, 0x00, this, 0x59, 0xB7, 0x00, test_init, 0x4B,  # new Test dup init astore_0
        0x2A, 0x08, 0xB5, 0x00, f,                         # aload_0 iconst_5 putfield f
        0x2A, 0xB4, 0x00, f, 0x57,                         # aload_0 getfield f pop
        0xB1,
    ])
    m = method(pool, 0x0009, "fields", "()V", 3, 1, code)
    ctor = bytes([0x2A, 0xB7, 0x00, obj_init, 0xB1])
    c = method(pool, 0x0001, "<init>", "()V", 1, 1, ctor)
    fields = [(0x0009, "sf", "I", []), (0x0001, "f", "I", [])]
    data = build_class(pool, this=this, super_=sup, methods=[m, c], fields=fields)
    emit("synthetic/ds007_fields.class", data, "DS-007", "Passed",
         "JRX-M2-010 DS-007; JVMS 6.5 get/put field/static")


# ---- DS-008: object lifecycle ----
def ds008():
    pool, this, sup = base_class("Ds008Lifecycle")
    sb = pool.class_("java/lang/StringBuilder")
    sb_init = pool.methodref(sb, pool.nat("<init>", "()V"))
    append = pool.methodref(sb, pool.nat("append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;"))
    to_string = pool.methodref(sb, pool.nat("toString", "()Ljava/lang/String;"))
    string = pool.class_("java/lang/String")
    text = pool.string("a")
    code = bytes([
        0xBB, 0x00, sb, 0x59, 0xB7, 0x00, sb_init,         # new SB dup init
        0x12, text, 0xB6, 0x00, append,                    # ldc append
        0xB6, 0x00, to_string, 0x4B,                       # toString astore_0
        0x2A, 0xC0, 0x00, string,                          # aload_0 checkcast String
        0x2A, 0xC1, 0x00, string, 0x57,                    # aload_0 instanceof String pop
        0xB0,                                              # areturn (String still on stack)
    ])
    m = method(pool, 0x0009, "lifecycle", "()Ljava/lang/String;", 3, 1, code)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/ds008_lifecycle.class", data, "DS-008", "Passed",
         "JRX-M2-010 DS-008; JVMS 6.5 new/checkcast/instanceof")


# ---- DS-009: exception handling ----
def ds009():
    pool, this, sup = base_class("Ds009Exceptions")
    exc = pool.class_("java/lang/Exception")
    exc_init = pool.methodref(exc, pool.nat("<init>", "()V"))
    code = bytes([
        0xBB, 0x00, exc, 0x59, 0xB7, 0x00, exc_init,       # new Exception dup init
        0xBF,                                              # athrow
        0x4B, 0x2A, 0x57, 0xB1,                            # handler: astore_0 aload_0 pop return
    ])
    table = frames(same1(8, obj(exc)))
    m = method(pool, 0x0009, "throw", "()V", 2, 1, code,
               exc=((0, 8, 8, exc),), table=table)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/ds009_exceptions.class", data, "DS-009", "Passed",
         "JRX-M2-010 DS-009; JVMS 6.5 athrow, 4.7.3 exception table")


# ---- DS-010: all seven StackMapTable encodings ----
# Layouts avoid unreachable gaps after goto: HotSpot requires a frame at
# every basic-block boundary (including offsets following an unconditional
# transfer), so each goto target immediately follows the goto.
def ds010():
    pool, this, sup = base_class("Ds010StackMap")
    methods = []
    # same_frame: (I)V goto@0->3 return@3
    m = method(pool, 0x0009, "m_same", "(I)V", 0, 1,
               bytes([0xA7, 0x00, 0x03, 0xB1]), table=frames(same(3)))
    methods.append(m)
    # same_locals_1_stack_item: iconst_1@0 goto@1->4 pop@4 return@5
    code = bytes([0x04, 0xA7, 0x00, 0x03, 0x57, 0xB1])
    m = method(pool, 0x0009, "m_sl1", "()V", 1, 0, code,
               table=frames(same1(4, VT_INT)))
    methods.append(m)
    # same_locals_1_stack_item_extended: first frame offset 70 (>63).
    # 66 nops (0..65), iconst_1@66, goto@67->70, pop@70, return@71.
    code = b"\x00" * 66 + bytes([0x04, 0xA7, 0x00, 0x03, 0x57, 0xB1])
    assert len(code) == 72
    m = method(pool, 0x0009, "m_ext", "()V", 1, 0, code,
               table=frames(u1(247) + u2(70) + VT_INT))
    methods.append(m)
    # chop_frame k=2: (IJ)V goto@0->3 return@3
    m = method(pool, 0x0009, "m_chop", "(IJ)V", 0, 3,
               bytes([0xA7, 0x00, 0x03, 0xB1]),
               table=frames(u1(249) + u2(3)))
    methods.append(m)
    # append_frame: (I)V lconst_1@0 lstore_1@1 goto@2->5 return@5
    code = bytes([0x0A, 0x40, 0xA7, 0x00, 0x03, 0xB1])
    m = method(pool, 0x0009, "m_append", "(I)V", 2, 3, code,
               table=frames(u1(252) + u2(5) + VT_LONG))
    methods.append(m)
    # full_frame: iconst_1@0 istore_0@1 iconst_2@2 goto@3->6 pop@6 return@7
    code = bytes([0x04, 0x3B, 0x05, 0xA7, 0x00, 0x03, 0x57, 0xB1])
    m = method(pool, 0x0009, "m_full", "()V", 1, 1, code,
               table=frames(full(6, [VT_INT], [VT_INT])))
    methods.append(m)
    # same_frame_extended: first frame offset 70. 67 nops (0..66),
    # goto@67->70, return@70.
    code = b"\x00" * 67 + bytes([0xA7, 0x00, 0x03, 0xB1])
    assert len(code) == 71
    m = method(pool, 0x0009, "m_same_ext", "()V", 0, 0, code,
               table=frames(u1(251) + u2(70)))
    methods.append(m)
    data = build_class(pool, this=this, super_=sup, methods=methods)
    emit("synthetic/ds010_stackmap.class", data, "DS-010", "Passed",
         "JRX-M2-010 DS-010; JVMS 4.7.1.6 all frame encodings")


# ---- DS-011: legacy jsr/ret (Unsupported) ----
def ds011():
    pool, this, sup = base_class("Ds011Legacy", major=50)
    code = bytes([0xA8, 0x00, 0x04, 0xB1, 0x4B, 0xA9, 0x00])
    m = method(pool, 0x0009, "legacy", "()V", 1, 1, code)
    data = build_class(pool, major=50, this=this, super_=sup, methods=[m])
    emit("synthetic/ds011_legacy.class", data, "DS-011", "Unsupported",
         "JRX-M2-010 DS-011; JVMS 6.5 jsr/ret (major 50)")


# ---- DS-012: invalid semantic family ----
def ds012():
    def invalid(name, code, max_stack=2, max_locals=0, desc="()V",
                table=None, exc=(), note=""):
        pool, this, sup = base_class(name)
        m = method(pool, 0x0009, "bad", desc, max_stack, max_locals, code,
                   exc=exc, table=table)
        data = build_class(pool, this=this, super_=sup, methods=[m])
        emit(f"synthetic/{name.lower()}.class", data, "DS-012", "Failed",
             "JRX-M2-010 DS-012", note)

    invalid("InvTypeMismatch", bytes([0x0C, 0xAC]), desc="()I",
            note="fconst_1 then ireturn")
    invalid("InvUnderflow", bytes([0x60, 0xAC]), desc="()I",
            note="iadd on empty stack")
    invalid("InvOverflow", bytes([0x04, 0x05, 0x57, 0x57, 0xB1]), max_stack=1,
            note="push beyond max_stack")
    invalid("InvDupCategory", bytes([0x0A, 0x59, 0x58, 0x58, 0xB1]), max_stack=4,
            note="dup on category 2 long")
    pool, this, sup = base_class("InvUninitialized")
    string = pool.class_("java/lang/String")
    length = pool.methodref(string, pool.nat("length", "()I"))
    code = bytes([0xBB, 0x00, string, 0xB6, 0x00, length, 0x57, 0xB1])
    m = method(pool, 0x0009, "bad", "()V", 2, 0, code)
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/invuninitialized.class", data, "DS-012", "Failed",
         "JRX-M2-010 DS-012", "invokevirtual on uninitialized new")
    invalid("InvReturn", bytes([0x03, 0xAC]), note="ireturn in void method")
    invalid("InvStackmapType", bytes([0x03, 0x99, 0x00, 0x03, 0xB1]), max_stack=1,
            table=frames(full(4, [], [VT_FLOAT])),
            note="declared Float stack vs derived empty")
    invalid("InvStackmapUninit", bytes([0x00, 0x00, 0xB1]), max_stack=1, max_locals=1,
            table=frames(full(2, [u1(8) + u2(1)], [])),
            note="Uninitialized points at a nop, not new")
    invalid("InvStackmapChop", bytes([0x00, 0x00, 0xB1]),
            table=frames(u1(250) + u2(2)),
            note="chop removes more locals than exist")
    invalid("InvDoubleSlot", bytes([0x0A, 0x3F, 0xB1]), max_locals=1,
            note="lstore_0 needs two slots, max_locals 1")
    invalid("InvMissingFrame", bytes([0x03, 0x99, 0x00, 0x03, 0xB1]), max_stack=1,
            note="major 52 branch target without declared frame")
    # Offset off an instruction boundary: M1 structural validation rejects
    # this at parse time, before semantic analysis can run.
    pool, this, sup = base_class("InvStackmapOffset")
    code = bytes([0x11, 0x00, 0x01, 0xB1])  # sipush at 0 (3 bytes)
    m = method(pool, 0x0009, "bad", "()V", 1, 0, code, table=frames(same(1)))
    data = build_class(pool, this=this, super_=sup, methods=[m])
    emit("synthetic/invstackmapoffset.class", data, "DS-012", "Failed",
         "JRX-M2-010 DS-012; JRX-M1-007 §13",
         "frame offset 1 inside sipush; M1 flags VAL-CODE-002, M2 rebuild rejects")


def generate():
    for fn in (ds001, ds002, ds003, ds004, ds005, ds006, ds007, ds008,
               ds009, ds010, ds011, ds012):
        fn()
    out = CORPUS / "synthetic"
    out.mkdir(parents=True, exist_ok=True)
    entries = []
    for path, data, category, status, spec, notes in SAMPLES:
        target = CORPUS / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        entries.append({
            "path": path,
            "test_category": category,
            "expected_status": status,
            "specification_reference": spec,
            "origin": "synthetic",
            "generator": GENERATOR,
            "notes": notes,
        })
    (CORPUS / ".m2-manifest.json").write_text(json.dumps(entries, indent=2) + "\n")
    print(f"m2 synthetic: {len(entries)} samples")


def finalize():
    entries = json.loads((CORPUS / ".m2-manifest.json").read_text())
    java8 = CORPUS / "java8"
    if java8.exists():
        for class_file in sorted(java8.rglob("*.class")):
            rel = class_file.relative_to(CORPUS).as_posix()
            # A nested interface without methods aggregates to Skipped
            # (empty results never become Passed, JRX-M2-009 §17).
            status = "Skipped" if "$Greeter" in rel else "Passed"
            entries.append({
                "path": rel,
                "test_category": "javac-semantic",
                "expected_status": status,
                "specification_reference": "JRX-M2-010 DS-006/007/008 (javac)",
                "origin": "javac-local",
                "compiler": "javac 1.8.0_202",
                "source_fixture": "tests/fixtures/java-src",
                "notes": "-g",
            })
    for entry in entries:
        data = (CORPUS / entry["path"]).read_bytes()
        entry["case_id"] = "M2-CORPUS-" + hashlib.sha256(
            entry["path"].encode()).hexdigest()[:12].upper()
        entry["sha256"] = hashlib.sha256(data).hexdigest()
        minor = int.from_bytes(data[4:6], "big")
        major = int.from_bytes(data[6:8], "big")
        entry["class_version"] = f"{major}.{minor}"
    entries.sort(key=lambda e: e["path"])
    (CORPUS / "manifest.json").write_text(json.dumps(entries, indent=2) + "\n")
    (CORPUS / ".m2-manifest.json").unlink()
    print(f"m2 manifest.json: {len(entries)} samples")


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "generate"
    if mode == "generate":
        generate()
    elif mode == "finalize":
        finalize()
    else:
        raise SystemExit(f"unknown mode: {mode}")