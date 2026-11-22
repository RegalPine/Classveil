#!/usr/bin/env python3
"""Deterministic synthetic Class corpus generator (JRX-M1-009 §4).

Modes:
  generate  - write synthetic/malformed samples + WideLocals.java fixture
  finalize  - scan javac outputs, merge metadata, write tests/corpus/manifest.json

All samples are self-authored (origin=synthetic); no third-party binaries.
Layout follows JVMS big-endian structures. Output is byte-deterministic.
"""

import hashlib
import json
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CORPUS = ROOT / "tests" / "corpus"
FIXTURES = ROOT / "tests" / "fixtures" / "java-src"
GENERATOR = "classveil-synthetic-gen-1"


def u1(v):
    return struct.pack(">B", v)


def u2(v):
    return struct.pack(">H", v)


def u4(v):
    return struct.pack(">I", v)


def i4(v):
    return struct.pack(">i", v)


class Pool:
    """Constant pool assembler with double-slot accounting."""

    def __init__(self):
        self.items = []  # (tag, payload, slots)

    def next_index(self):
        return 1 + sum(slots for _, _, slots in self.items)

    def add(self, tag, payload, slots=1):
        index = self.next_index()
        self.items.append((tag, payload, slots))
        return index

    def utf8(self, text):
        data = text.encode("utf-8")
        payload = u2(len(data)) + data
        for i, (tag, existing, _) in enumerate(self.items):
            if tag == 1 and existing == payload:
                return 1 + sum(s for _, _, s in self.items[:i])
        return self.add(1, payload)

    def class_(self, name):
        return self.add(7, u2(self.utf8(name)))

    def nat(self, name, desc):
        return self.add(12, u2(self.utf8(name)) + u2(self.utf8(desc)))

    def methodref(self, cls, nat):
        return self.add(10, u2(cls) + u2(nat))

    def fieldref(self, cls, nat):
        return self.add(9, u2(cls) + u2(nat))

    def ifmethodref(self, cls, nat):
        return self.add(11, u2(cls) + u2(nat))

    def string(self, text):
        return self.add(8, u2(self.utf8(text)))

    def integer(self, v):
        return self.add(3, u4(v & 0xFFFFFFFF))

    def float_bits(self, bits):
        return self.add(4, u4(bits))

    def long(self, v):
        return self.add(5, struct.pack(">q", v), 2)

    def double_bits(self, bits):
        return self.add(6, struct.pack(">Q", bits), 2)

    def methodhandle(self, kind, ref):
        return self.add(15, u1(kind) + u2(ref))

    def methodtype(self, desc):
        return self.add(16, u2(self.utf8(desc)))

    def indy(self, bsm, nat):
        return self.add(18, u2(bsm) + u2(nat))

    def dynamic(self, bsm, nat):
        return self.add(17, u2(bsm) + u2(nat))

    def module(self, name):
        return self.add(19, u2(self.utf8(name)))

    def package(self, name):
        return self.add(20, u2(self.utf8(name)))

    def serialize(self):
        return u2(self.next_index()) + b"".join(
            u1(tag) + payload for tag, payload, _ in self.items
        )


def code_payload(max_stack, max_locals, code, exc=(), nested=()):
    """Code attribute payload; nested entries are (name_index, payload)."""
    out = u2(max_stack) + u2(max_locals) + u4(len(code)) + code
    out += u2(len(exc))
    for start, end, handler, catch in exc:
        out += u2(start) + u2(end) + u2(handler) + u2(catch)
    out += u2(len(nested))
    for name_index, payload in nested:
        out += u2(name_index) + u4(len(payload)) + payload
    return out


def build_class(pool, major=52, minor=0, access=0x0021, this=0, super_=0,
                interfaces=(), fields=(), methods=(), attrs=()):
    """Assemble a class file. Members: (flags, name, desc, [(attr, payload)])."""

    def intern_attrs(attr_list):
        return [(pool.utf8(name), payload) for name, payload in attr_list]

    field_rows = [
        (flags, pool.utf8(name), pool.utf8(desc), intern_attrs(fattrs))
        for flags, name, desc, fattrs in fields
    ]
    method_rows = [
        (flags, pool.utf8(name), pool.utf8(desc), intern_attrs(mattrs))
        for flags, name, desc, mattrs in methods
    ]
    class_attrs = intern_attrs(attrs)

    body = pool.serialize()
    body += u2(access) + u2(this) + u2(super_)
    body += u2(len(interfaces)) + b"".join(u2(i) for i in interfaces)
    for rows in (field_rows, method_rows):
        body += u2(len(rows))
        for flags, name, desc, row_attrs in rows:
            body += u2(flags) + u2(name) + u2(desc) + u2(len(row_attrs))
            body += b"".join(
                u2(ni) + u4(len(p)) + p for ni, p in row_attrs
            )
    body += u2(len(class_attrs))
    body += b"".join(u2(ni) + u4(len(p)) + p for ni, p in class_attrs)
    return u4(0xCAFEBABE) + u2(minor) + u2(major) + body


def minimal(major=52, minor=0, name="Test"):
    pool = Pool()
    this = pool.class_(name)
    sup = pool.class_("java/lang/Object")
    return build_class(pool, major=major, minor=minor, this=this, super_=sup)


def annotation_payload(type_index, pairs=()):
    out = u2(type_index) + u2(len(pairs))
    for name_index, tag, value in pairs:
        out += u2(name_index) + u1(tag) + value
    return out


def bootstrap_payload(entries):
    """entries: (methodhandle_index, [argument_indices])."""
    out = u2(len(entries))
    for ref, args in entries:
        out += u2(ref) + u2(len(args)) + b"".join(u2(a) for a in args)
    return out


SAMPLES = []  # (relative_path, bytes, category, expected, notes)


def emit(path, data, category, expected="ok", notes=""):
    SAMPLES.append((path, data, category, expected, notes))


def generate_valid():
    emit("synthetic/v45_minimal.class", minimal(45, 3), "minimal",
         notes="Java 1.1 era minor version")
    emit("synthetic/v48_minimal.class", minimal(48, 0), "minimal")

    # Java 7 invokedynamic + BootstrapMethods
    pool = Pool()
    this = pool.class_("Indy")
    sup = pool.class_("java/lang/Object")
    boot_class = pool.class_("Boot")
    bsm_nat = pool.nat("bsm", "()Ljava/lang/Object;")
    bsm_ref = pool.methodref(boot_class, bsm_nat)
    handle = pool.methodhandle(6, bsm_ref)
    call_nat = pool.nat("call", "()I")
    indy = pool.indy(0, call_nat)
    code = bytes([0xBA]) + u2(indy) + u2(0) + bytes([0xAC])
    methods = [(0x0001, "run", "()I",
                [("Code", code_payload(1, 1, code))])]
    attrs = [("BootstrapMethods", bootstrap_payload([(handle, [])]))]
    emit("synthetic/v51_invokedynamic.class",
         build_class(pool, major=51, this=this, super_=sup,
                     methods=methods, attrs=attrs),
         "dynamic", notes="invokedynamic with bootstrap method")

    # Java 8 StackMapTable frame at a branch target
    pool = Pool()
    this = pool.class_("StackMap")
    sup = pool.class_("java/lang/Object")
    smt_name = pool.utf8("StackMapTable")
    # 0:iload_1 1:ifeq->7 4:iconst_1 5:ireturn 6:iconst_0 7:ireturn
    code = bytes([0x1B, 0x99, 0x00, 0x06, 0x04, 0xAC, 0x03, 0xAC])
    frames = u2(1) + bytes([251]) + u2(7)  # same_frame_extended, delta 7
    methods = [(0x0001, "branch", "(I)I",
                [("Code", code_payload(1, 2, code,
                                       nested=[(smt_name, frames)]))])]
    emit("synthetic/v52_stackmap.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "attributes", notes="StackMapTable same_frame_extended")

    # Java 9 module-info
    pool = Pool()
    this = pool.class_("module-info")
    mod_self = pool.module("com.example")
    mod_base = pool.module("java.base")
    pkg = pool.package("com/example")
    module_payload = (u2(mod_self) + u2(0) + u2(0)
                      + u2(1) + u2(mod_base) + u2(0x8000) + u2(0)
                      + u2(0) + u2(0) + u2(0) + u2(0))
    attrs = [("Module", module_payload),
             ("ModulePackages", u2(1) + u2(pkg))]
    emit("synthetic/v53_module-info.class",
         build_class(pool, major=53, access=0x8000, this=this, super_=0,
                     attrs=attrs),
         "module", notes="module declaration with requires java.base")

    # Java 11 nestmates
    pool = Pool()
    this = pool.class_("NestHost")
    sup = pool.class_("java/lang/Object")
    member = pool.class_("NestHost$Inner")
    emit("synthetic/v55_nest_host.class",
         build_class(pool, major=55, this=this, super_=sup,
                     attrs=[("NestMembers", u2(1) + u2(member))]),
         "modern-java")
    pool = Pool()
    this = pool.class_("NestHost$Inner")
    sup = pool.class_("java/lang/Object")
    host = pool.class_("NestHost")
    emit("synthetic/v55_nest_member.class",
         build_class(pool, major=55, this=this, super_=sup,
                     attrs=[("NestHost", u2(host))]),
         "modern-java")

    # Java 11 CONSTANT_Dynamic
    pool = Pool()
    this = pool.class_("Dyn")
    sup = pool.class_("java/lang/Object")
    boot_class = pool.class_("Boot")
    bsm_nat = pool.nat("bsm", "()Ljava/lang/Object;")
    handle = pool.methodhandle(6, pool.methodref(boot_class, bsm_nat))
    dyn_nat = pool.nat("value", "I")
    pool.dynamic(0, dyn_nat)
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(0, 1, bytes([0xB1])))])]
    emit("synthetic/v55_dynamic.class",
         build_class(pool, major=55, this=this, super_=sup, methods=methods,
                     attrs=[("BootstrapMethods", bootstrap_payload([(handle, [])]))]),
         "dynamic", notes="CONSTANT_Dynamic tag 17")

    # Java 16 Record
    pool = Pool()
    this = pool.class_("Point")
    sup = pool.class_("java/lang/Record")
    record_payload = (u2(2)
                      + u2(pool.utf8("x")) + u2(pool.utf8("I")) + u2(0)
                      + u2(pool.utf8("y")) + u2(pool.utf8("I")) + u2(0))
    fields = [(0x0012, "x", "I", []), (0x0012, "y", "I", [])]
    emit("synthetic/v60_record.class",
         build_class(pool, major=60, access=0x0031, this=this, super_=sup,
                     fields=fields, attrs=[("Record", record_payload)]),
         "modern-java", notes="record components x/y")

    # Java 17 PermittedSubclasses
    pool = Pool()
    this = pool.class_("SealedShape")
    sup = pool.class_("java/lang/Object")
    c1 = pool.class_("Circle")
    c2 = pool.class_("Square")
    emit("synthetic/v61_sealed.class",
         build_class(pool, major=61, access=0x0421, this=this, super_=sup,
                     attrs=[("PermittedSubclasses", u2(2) + u2(c1) + u2(c2))]),
         "modern-java")

    # Java 21 preview
    emit("synthetic/v65_preview.class", minimal(65, 65535), "version-compat",
         expected="diagnostics", notes="preview minor 65535 warning")

    # Java 25 kitchen sink: all CP tags + broad attribute coverage
    pool = Pool()
    this = pool.class_("AllTags")
    sup = pool.class_("java/lang/Object")
    pool.utf8("plain")
    pool.integer(42)
    pool.float_bits(0x3F800000)
    pool.long(1234567890123)
    pool.double_bits(0x3FF0000000000000)
    pool.string("text")
    nat_f = pool.nat("f", "I")
    pool.fieldref(this, nat_f)
    nat_m = pool.nat("m", "(I)I")
    pool.methodref(this, nat_m)
    pool.ifmethodref(this, nat_m)
    boot_class = pool.class_("Boot")
    bsm_nat = pool.nat("bsm", "()Ljava/lang/Object;")
    handle6 = pool.methodhandle(6, pool.methodref(boot_class, bsm_nat))
    handle9 = pool.methodhandle(9, pool.ifmethodref(this, nat_m))
    pool.methodtype("()V")
    pool.indy(0, nat_m)
    pool.dynamic(0, nat_f)
    pool.module("java.base")
    pool.package("java/lang")
    exc_class = pool.class_("java/lang/Exception")
    marker = pool.utf8("LMarker;")
    lnt_name = pool.utf8("LineNumberTable")
    lvt_name = pool.utf8("LocalVariableTable")
    lvtt_name = pool.utf8("LocalVariableTypeTable")
    smt_name = pool.utf8("StackMapTable")
    this_name = pool.utf8("this")
    i_desc = pool.utf8("I")
    code = bytes([0x1B, 0xAC])  # iload_1, ireturn
    nested = [
        (lnt_name, u2(1) + u2(0) + u2(1)),
        (lvt_name, u2(1) + u2(0) + u2(2) + u2(this_name) + u2(i_desc) + u2(1)),
        (lvtt_name, u2(1) + u2(0) + u2(2) + u2(this_name) + u2(i_desc) + u2(1)),
        (smt_name, u2(0)),
    ]
    ann = annotation_payload(marker)
    type_ann = u2(1) + bytes([0x10]) + u2(65535) + u1(0) + ann
    fields = [(0x001A, "f", "I",
               [("ConstantValue", u2(pool.integer(7))),
                ("Signature", u2(pool.utf8("I")))])]
    methods = [(0x0001, "m", "(I)I",
                [("Code", code_payload(1, 2, code, nested=nested)),
                 ("Exceptions", u2(1) + u2(exc_class)),
                 ("MethodParameters", u1(1) + u2(0) + u2(0)),
                 ("RuntimeVisibleParameterAnnotations", u1(1) + u2(0)),
                 ("RuntimeVisibleAnnotations", u2(1) + ann)])]
    attrs = [
        ("SourceFile", u2(pool.utf8("AllTags.java"))),
        ("Signature", u2(pool.utf8("Ljava/lang/Object;"))),
        ("InnerClasses", u2(1) + u2(this) + u2(0) + u2(0) + u2(0)),
        ("BootstrapMethods", bootstrap_payload([(handle6, [handle9])])),
        ("RuntimeVisibleAnnotations", u2(1) + ann),
        ("RuntimeInvisibleAnnotations", u2(1) + ann),
        ("RuntimeVisibleTypeAnnotations", type_ann),
        ("RuntimeInvisibleTypeAnnotations", type_ann),
    ]
    emit("synthetic/v69_all_tags.class",
         build_class(pool, major=69, this=this, super_=sup,
                     fields=fields, methods=methods, attrs=attrs),
         "constants", notes="all 17 CP tags + broad typed attribute coverage")

    # Switch-dense sample (tableswitch + lookupswitch, all targets valid)
    pool = Pool()
    this = pool.class_("SwitchDense")
    sup = pool.class_("java/lang/Object")
    # 0:iload_1 1:tableswitch(pad2) default@4 low0 high2 -> ends 28; 28:ireturn
    ts = bytes([0x1B, 0xAA, 0, 0]) + i4(27) + i4(0) + i4(2) + i4(27) * 3 + bytes([0xAC])
    ls = bytes([0x1B, 0xAB, 0, 0]) + i4(27) + i4(2) + i4(100) + i4(27) + i4(1000) + i4(27) + bytes([0xAC])
    methods = [
        (0x0001, "table", "(I)I", [("Code", code_payload(1, 2, ts))]),
        (0x0001, "lookup", "(I)I", [("Code", code_payload(1, 2, ls))]),
    ]
    emit("synthetic/switch_dense.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "bytecode", notes="aligned tableswitch/lookupswitch")

    # Wide instructions
    pool = Pool()
    this = pool.class_("WideInsns")
    sup = pool.class_("java/lang/Object")
    code = (bytes([0xC4, 0x15]) + u2(300)
            + bytes([0xC4, 0x84]) + u2(300) + struct.pack(">h", 1000)
            + bytes([0xB1]))
    methods = [(0x0001, "wide", "()V",
                [("Code", code_payload(1, 400, code))])]
    emit("synthetic/wide_insns.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "bytecode", notes="wide iload/iinc with 16-bit operands")

    # Unknown attributes preserved
    pool = Pool()
    this = pool.class_("UnknownAttrs")
    sup = pool.class_("java/lang/Object")
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(0, 1, bytes([0xB1]))),
                 ("CustomDebug", bytes([0]))])]
    emit("synthetic/unknown_attributes.class",
         build_class(pool, this=this, super_=sup, methods=methods,
                     attrs=[("VendorTool", bytes([1, 2, 3]))]),
         "attributes", notes="unknown attributes must be preserved")

    # Large constant pool
    pool = Pool()
    this = pool.class_("LargePool")
    sup = pool.class_("java/lang/Object")
    for i in range(3000):
        pool.utf8(f"s{i:04d}")
    emit("synthetic/large_constant_pool.class",
         build_class(pool, this=this, super_=sup),
         "constants", notes="3000+ Utf8 entries")

    # Exception table with catch type
    pool = Pool()
    this = pool.class_("ExcTable")
    sup = pool.class_("java/lang/Object")
    exc_class = pool.class_("java/lang/Exception")
    code = bytes([0x00, 0x00, 0xB1])
    methods = [(0x0001, "t", "()V",
                [("Code", code_payload(1, 1, code,
                                       exc=[(0, 2, 2, exc_class)]))])]
    emit("synthetic/exception_table.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "bytecode")


def generate_malformed():
    base = minimal()
    emit("malformed/bad_magic.class", b"\x00" + base[1:], "malformed",
         expected="error", notes="magic corrupted")
    for cut in range(len(base)):
        emit(f"malformed/truncated_{cut:03d}.class", base[:cut], "malformed",
             expected="error", notes=f"truncated at {cut}")

    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    for tag in (2, 13, 255):
        p = Pool()
        t = p.class_("Test")
        s = p.class_("java/lang/Object")
        data = build_class(p, this=t, super_=s)
        # inject an invalid tag entry before the closing structure: rebuild
        raw = p.serialize()
        injected = u2(p.next_index() + 1) + raw[2:] + bytes([tag, 0, 0])
        body = data[len(u4(0xCAFEBABE) + u2(0) + u2(52)) + len(raw):]
        emit(f"malformed/bad_cp_tag_{tag:03d}.class",
             u4(0xCAFEBABE) + u2(0) + u2(52) + injected + body,
             "malformed", expected="error", notes=f"invalid CP tag {tag}")

    # huge attribute length (patch the declared length of a real attribute)
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    data = build_class(pool, this=this, super_=sup,
                       attrs=[("SourceFile", b"")])
    data = data[:-4] + u4(0xFFFFFFFF)
    emit("malformed/huge_attribute_length.class", data, "malformed",
         expected="error")

    # huge code length
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    bad_code = u2(1) + u2(1) + u4(0xFFFFFFFF)
    methods = [(0x0001, "run", "()V", [("Code", bad_code)])]
    emit("malformed/huge_code_length.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="error")

    # this_class pointing at Utf8
    pool = Pool()
    this = pool.utf8("NotAClass")
    sup = pool.class_("java/lang/Object")
    emit("malformed/bad_this_class.class",
         build_class(pool, this=this, super_=sup), "malformed",
         expected="error")

    # Long occupying the final slot
    pool = Pool()
    pool.long(1)
    data = u4(0xCAFEBABE) + u2(0) + u2(52) + u2(2) + bytes([5]) + struct.pack(">q", 1)
    data += u2(0x0021) + u2(0) + u2(0) + u2(0) + u2(0) + u2(0) + u2(0)
    emit("malformed/double_slot_overflow.class", data, "malformed",
         expected="error")

    emit("malformed/bad_minor_61_3.class", minimal(61, 3), "malformed",
         expected="error")
    emit("malformed/unsupported_major_44.class", minimal(44, 0), "malformed",
         expected="error")
    emit("malformed/unsupported_major_70.class", minimal(70, 0), "malformed",
         expected="error")
    emit("malformed/unsupported_major_71.class", minimal(71, 0), "malformed",
         expected="error")

    # tableswitch low > high
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    code = bytes([0xAA, 0, 0, 0]) + i4(0) + i4(2) + i4(1)
    methods = [(0x0001, "run", "()V", [("Code", code_payload(1, 1, code))])]
    emit("malformed/switch_low_gt_high.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="error")

    # truncated wide operand
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(1, 300, bytes([0xC4, 0x15, 0x01])))])]
    emit("malformed/wide_truncated.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="error")

    # invalid Modified UTF-8 (raw null)
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    raw = pool.serialize()
    bad_utf8 = bytes([1]) + u2(1) + b"\x00"
    injected = u2(pool.next_index() + 1) + raw[2:] + bad_utf8
    data = build_class(pool, this=this, super_=sup)
    body = data[len(u4(0xCAFEBABE) + u2(0) + u2(52)) + len(raw):]
    emit("malformed/bad_mutf8.class",
         u4(0xCAFEBABE) + u2(0) + u2(52) + injected + body,
         "malformed", expected="error")

    emit("malformed/trailing_bytes.class", base + b"\xde\xad", "malformed",
         expected="diagnostics", notes="trailing bytes after structure")

    # branch target outside code
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(1, 1, bytes([0xA7, 0x00, 0x64])))])]
    emit("malformed/bad_branch_target.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="diagnostics")

    # exception handler outside code
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(1, 1, bytes([0xB1]),
                                       exc=[(0, 1, 9, 0)]))])]
    emit("malformed/exception_handler_oob.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="error")

    # undefined opcode
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(1, 1, bytes([0xCB])))])]
    emit("malformed/undefined_opcode.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="error")

    # SourceFile on a method (owner violation)
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    src = pool.utf8("Test.java")
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(0, 1, bytes([0xB1]))),
                 ("SourceFile", u2(src))])]
    emit("malformed/attribute_owner_mismatch.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "malformed", expected="diagnostics")

    # duplicate SourceFile
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    src = pool.utf8("Test.java")
    emit("malformed/duplicate_attribute.class",
         build_class(pool, this=this, super_=sup,
                     attrs=[("SourceFile", u2(src)), ("SourceFile", u2(src))]),
         "malformed", expected="diagnostics")

    # Record attribute on Java 8 (version gate)
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    emit("malformed/record_on_java8.class",
         build_class(pool, this=this, super_=sup,
                     attrs=[("Record", u2(0))]),
         "malformed", expected="diagnostics")


def generate_regression():
    # M1-DEF-001: u16 addition overflow in the LocalVariableTable scope
    # diagnostic message (validation.rs). Found 2026-11-22 by the
    # length-field bombardment mutation test; fixed with u32 arithmetic.
    pool = Pool()
    this = pool.class_("Test")
    sup = pool.class_("java/lang/Object")
    lvt_name = pool.utf8("LocalVariableTable")
    var_name = pool.utf8("x")
    i_desc = pool.utf8("I")
    lvt = (u2(1) + u2(0xFFFF) + u2(0xFFFF)
           + u2(var_name) + u2(i_desc) + u2(0))
    methods = [(0x0001, "run", "()V",
                [("Code", code_payload(0, 1, bytes([0xB1]),
                                       nested=[(lvt_name, lvt)]))])]
    emit("regression/lvt_scope_overflow.class",
         build_class(pool, this=this, super_=sup, methods=methods),
         "regression", expected="diagnostics",
         notes="M1-DEF-001 u16 overflow in LVT scope diagnostic; fixed")


def write_wide_locals_fixture():
    lines = ["public class WideLocals {", "    public int many() {"]
    for i in range(300):
        lines.append(f"        int v{i} = {i};")
    lines.append("        v299 += 1;")
    lines.append("        return v299;")
    lines.append("    }")
    lines.append("}")
    (FIXTURES / "WideLocals.java").write_text("\n".join(lines) + "\n")


def generate():
    SAMPLES.clear()
    generate_valid()
    generate_malformed()
    generate_regression()
    write_wide_locals_fixture()
    entries = []
    for path, data, category, expected, notes in SAMPLES:
        target = CORPUS / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        entries.append({
            "path": path,
            "category": category,
            "origin": "synthetic",
            "compiler": GENERATOR,
            "expected": expected,
            "notes": notes,
        })
    (CORPUS / ".synthetic-manifest.json").write_text(
        json.dumps(entries, indent=2) + "\n")
    print(f"generated {len(entries)} synthetic/malformed samples")


def finalize():
    entries = json.loads((CORPUS / ".synthetic-manifest.json").read_text())
    for directory, origin in (("java8", "javac-local"),
                              ("java8-nodebug", "javac-local")):
        base = CORPUS / directory
        if not base.exists():
            continue
        for class_file in sorted(base.rglob("*.class")):
            rel = class_file.relative_to(CORPUS).as_posix()
            category = "minimal" if "nodebug" in directory else "javac"
            entries.append({
                "path": rel,
                "category": category,
                "origin": origin,
                "compiler": "javac 1.8.0_202",
                "expected": "ok",
                "source_fixture": "tests/fixtures/java-src",
                "notes": "-g:none variant" if "nodebug" in directory else "-g",
            })
    for entry in entries:
        data = (CORPUS / entry["path"]).read_bytes()
        entry["sample_id"] = "JAVA-CORPUS-" + hashlib.sha256(
            entry["path"].encode()).hexdigest()[:12].upper()
        entry["sha256"] = hashlib.sha256(data).hexdigest()
        if len(data) >= 8:
            minor = int.from_bytes(data[4:6], "big")
            major = int.from_bytes(data[6:8], "big")
            entry["class_version"] = f"{major}.{minor}"
        else:
            entry["class_version"] = "truncated"
    entries.sort(key=lambda e: e["path"])
    (CORPUS / "manifest.json").write_text(json.dumps(entries, indent=2) + "\n")
    (CORPUS / ".synthetic-manifest.json").unlink()
    print(f"manifest.json: {len(entries)} samples")


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "generate"
    if mode == "generate":
        generate()
    elif mode == "finalize":
        finalize()
    else:
        raise SystemExit(f"unknown mode: {mode}")