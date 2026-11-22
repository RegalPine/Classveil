#!/usr/bin/env bash
# Differential testing against javap (JRX-M1-009 §14, auxiliary verification).
#
# Compares Classveil parse results with `javap -v -p` for every local javac
# sample: version, class flags, this/super names, constant pool count,
# field/method names+descriptors and per-method instruction sequences.
# JVMS remains the final authority; javap differences are recorded for review.
#
# Requires: local JDK (javap), cargo. Writes docs/engineering/m1-differential-report.md.
set -euo pipefail
cd "$(dirname "$0")/../.."

JAVAP="${JAVAP:-javap}"
cargo build -p classveil-engine --example dump_class --quiet

python3 - "$JAVAP" <<'PYEOF'
import json
import re
import subprocess
import sys
from pathlib import Path

javap = sys.argv[1]
root = Path(".")
corpus = root / "tests/corpus/java8"
dump = root / "target/debug/examples/dump_class"

WIDE_MNEMONICS = {
    0x15: "iload_w", 0x16: "lload_w", 0x17: "fload_w", 0x18: "dload_w",
    0x19: "aload_w", 0x36: "istore_w", 0x37: "lstore_w", 0x38: "fstore_w",
    0x39: "dstore_w", 0x3A: "astore_w", 0xA9: "ret_w", 0x84: "iinc_w",
}


def utf8(slots, index):
    entry = slots[index]
    if isinstance(entry, dict) and "Utf8" in entry:
        return entry["Utf8"]["value"]
    return None


def class_name(slots, index):
    entry = slots[index]
    if isinstance(entry, dict) and "Class" in entry:
        return utf8(slots, entry["Class"]["name_index"])
    return None


def our_instructions(method, slots):
    result = []
    for attribute in method["attributes"]:
        kind = attribute["kind"]
        if isinstance(kind, dict) and "Known" in kind and "Code" in kind["Known"]:
            code = kind["Known"]["Code"]
            bytecode = code.get("bytecode")
            if bytecode:
                for instruction in bytecode["instructions"]:
                    mnemonic = instruction["mnemonic"]
                    if instruction["opcode"] == 0xC4:
                        operands = instruction["operands"]
                        if "WideLocal" in operands:
                            mnemonic = WIDE_MNEMONICS[operands["WideLocal"]["modified_opcode"]]
                        elif "WideIinc" in operands:
                            mnemonic = "iinc_w"
                    result.append((instruction["offset"], mnemonic))
    return result


CLASS_FLAG_BITS = {
    "ACC_PUBLIC": 0x0001, "ACC_FINAL": 0x0010, "ACC_SUPER": 0x0020,
    "ACC_INTERFACE": 0x0200, "ACC_ABSTRACT": 0x0400, "ACC_SYNTHETIC": 0x1000,
    "ACC_ANNOTATION": 0x2000, "ACC_ENUM": 0x4000, "ACC_MODULE": 0x8000,
}


def parse_javap(text):
    info = {"fields": [], "methods": []}
    major = re.search(r"major version: (\d+)", text)
    minor = re.search(r"minor version: (\d+)", text)
    info["major"] = int(major.group(1)) if major else None
    info["minor"] = int(minor.group(1)) if minor else None
    flags = re.search(r"^  flags: (.+)$", text, re.M)
    info["flags"] = sum(CLASS_FLAG_BITS.get(name.strip(), 0)
                        for name in flags.group(1).split(",")) if flags else None
    # JDK 8 javap has no this_class/super_class lines; use the declaration.
    declaration = re.search(
        r"^(?:public |final |abstract |strictfp |static )*"
        r"(class|interface|enum|@interface)\s+([\w.$]+)(?:<(?:[^<>]|<[^<>]*>)*>)?"
        r"(?:\s+extends\s+([\w.$]+)(?:<(?:[^<>]|<[^<>]*>)*>)?)?(?:\s+implements\s+[^{]+)?$",
        text, re.M)
    info["kind"] = declaration.group(1) if declaration else None
    info["this"] = declaration.group(2).replace(".", "/") if declaration else None
    if declaration and declaration.group(3):
        info["super"] = re.sub(r"<.*", "", declaration.group(3)).replace(".", "/")
    elif info["kind"] == "class":
        info["super"] = "java/lang/Object"
    else:
        info["super"] = None  # interfaces/enums: super not shown by javap 8
    cp_indices = [int(m) for m in re.findall(r"^\s+#(\d+) =", text, re.M)]
    info["cp_count"] = max(cp_indices) + 1 if cp_indices else 0

    lines = text.splitlines()
    current = None
    in_body = False
    in_code = False
    skip_switch = False
    member_re = re.compile(r"^  \S.*;$")
    desc_re = re.compile(r"^\s+descriptor: (.+)$")
    insn_re = re.compile(r"^\s+(\d+): ([a-z_0-9]+)")
    simple_name = info["this"].split("/")[-1] if info["this"] else None
    for line in lines:
        if not in_body:
            if line.strip() == "{":
                in_body = True
            continue
        if skip_switch:
            if "}" in line:
                skip_switch = False
            continue
        if (member_re.match(line) and " = " not in line
                and not re.match(r"^  \d+:", line)):
            signature = line.strip().rstrip(";")
            if signature == "static {}":
                current = {"kind": "method", "name": "<clinit>",
                           "descriptor": None, "instructions": []}
                info["methods"].append(current)
                in_code = False
                continue
            name_match = re.search(r"([\w$<>]+)\(", signature)
            if name_match:
                name = name_match.group(1)
                if name == simple_name:
                    name = "<init>"
                current = {"kind": "method", "name": name,
                           "descriptor": None, "instructions": []}
                info["methods"].append(current)
            else:
                field_name = signature.split()[-1]
                current = {"kind": "field", "name": field_name, "descriptor": None}
                info["fields"].append(current)
            in_code = False
            continue
        if current is not None:
            desc = desc_re.match(line)
            if desc and current["descriptor"] is None:
                current["descriptor"] = desc.group(1)
                continue
            if line.strip() == "Code:":
                in_code = True
                continue
            if in_code and current["kind"] == "method":
                insn = insn_re.match(line)
                if insn:
                    offset, mnemonic = int(insn.group(1)), insn.group(2)
                    current["instructions"].append((offset, mnemonic))
                    if mnemonic in ("tableswitch", "lookupswitch"):
                        skip_switch = True
                elif line.strip() and not line.startswith("      "):
                    in_code = False
    return info


failures = []
checked = 0
for class_file in sorted(corpus.glob("*.class")):
    javap_text = subprocess.run(
        [javap, "-v", "-p", str(class_file)],
        capture_output=True, text=True, check=True).stdout
    reference = parse_javap(javap_text)
    dumped = subprocess.run([str(dump), str(class_file)],
                            capture_output=True, text=True, check=True).stdout
    model = json.loads(dumped)["class_file"]
    slots = model["constant_pool"]["slots"]

    problems = []
    if model["version"]["major"] != reference["major"]:
        problems.append("major version")
    if model["version"]["minor"] != reference["minor"]:
        problems.append("minor version")
    if model["access_flags"] != reference["flags"]:
        problems.append(f"class flags {model['access_flags']} != {reference['flags']}")
    our_this = class_name(slots, model["this_class"])
    if our_this != reference["this"]:
        problems.append(f"this {our_this} != {reference['this']}")
    our_super = class_name(slots, model["super_class"]) if model["super_class"] else None
    if reference["kind"] == "class" and our_super != reference["super"]:
        problems.append(f"super {our_super} != {reference['super']}")
    if len(slots) != reference["cp_count"]:
        problems.append(f"cp count {len(slots)} != {reference['cp_count']}")

    our_fields = {(utf8(slots, f["name_index"]), utf8(slots, f["descriptor_index"]))
                  for f in model["fields"]}
    ref_fields = {(f["name"], f["descriptor"]) for f in reference["fields"]}
    if our_fields != ref_fields:
        problems.append(f"fields differ: only-ours={our_fields - ref_fields} "
                        f"only-javap={ref_fields - our_fields}")

    our_methods = {}
    for m in model["methods"]:
        key = (utf8(slots, m["name_index"]), utf8(slots, m["descriptor_index"]))
        our_methods[key] = our_instructions(m, slots)
    ref_methods = {(m["name"], m["descriptor"]): m["instructions"]
                   for m in reference["methods"]}
    if set(our_methods) != set(ref_methods):
        problems.append(f"method sets differ: only-ours={set(our_methods) - set(ref_methods)} "
                        f"only-javap={set(ref_methods) - set(our_methods)}")
    else:
        for key, instructions in our_methods.items():
            if instructions != ref_methods[key]:
                ours_only = [x for x in instructions if x not in ref_methods[key]]
                ref_only = [x for x in ref_methods[key] if x not in instructions]
                problems.append(f"instructions differ for {key}: "
                                f"only-ours={ours_only[:5]} only-javap={ref_only[:5]}")
    checked += 1
    if problems:
        failures.append((class_file.name, problems))

report = ["# M1 差分测试报告（javap 交叉对照）", "",
          "依据 JRX-M1-009 §14：差分测试为辅助验证，JVMS 为最终依据。",
          f"工具：{javap}（本地 JDK 8）vs classveil-engine dump_class。",
          f"样本：tests/corpus/java8 全部 {checked} 个真实编译样本。", "",
          "对照项：major/minor 版本、类访问标志、this/super 类名、常量池计数、",
          "字段/方法名称+描述符集合、逐方法指令 (offset, mnemonic) 序列",
          "（wide 指令按 javap 的 `*_w` 记法归一化）。", ""]
if failures:
    report.append(f"## 差异（{len(failures)} 个样本，需人工确认）")
    report.append("")
    for name, problems in failures:
        report.append(f"### {name}")
        for problem in problems:
            report.append(f"- {problem}")
        report.append("")
else:
    report.append(f"## 结果：{checked}/{checked} 样本全部一致，无未解释差异。")
report.append("")
Path("docs/engineering/m1-differential-report.md").write_text("\n".join(report))
print(f"differential: {checked} samples, {len(failures)} with differences")
if failures:
    sys.exit(1)
PYEOF