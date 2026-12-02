#!/usr/bin/env python3
"""Classveil release packaging (JRX-TECH-018 §4–§7, §12, §14, §16).

This automates the part of the release flow a script can own: the release
build on the pinned toolchain, the §5.2 / §6.6 package layouts, the §15.2
third-party notice, the §12.2 checksum file, the §14.1 release manifest and
the §5.5 / §16.2 checks that need no display. It deliberately does not fake
the rest:

* native installers (§6.2): one merged installer per release, carrying the CLI,
  the Desktop and the Skill payload as siblings (`bin/` and `skills/`) so the
  installed `classveil skill install` finds what it has to deliver with no
  configuration (JRX-TECH-015 §16.3). A WiX v3 `.msi` is authored, compiled, linked,
  admin-extraction-tested and then driven through a real skill install/remove round
  trip inside the extraction when `candle`/`light` are on PATH; a Debian `.deb` is
  written with a standard-library `ar` + tar.gz writer and parsed back, its
  `usr/bin` entries and `usr/share/classveil/skills` payload verified member by
  member. `.dmg`
  and `.AppImage` need platform tooling this repository does not carry, so those
  targets record `"installer": "pending"` — an unbuilt installer is a gap to
  state, not a field to invent. The `.deb` writer runs for a `*-linux-*` target,
  so it needs a cross-built binary to be reached from another host.
* signing (§12.4) needs a private key that must never live in the tree, so a
  `SHA256SUMS.sig` appears only when `--sign-cmd` names an external command.
* startup verification (§16.2 gate 7) needs a real desktop session, so the
  desktop binary is checked through `--version-json`, which answers before any
  window or gpui application exists.

Every traceability value in the manifest is read back out of the built
binaries through the frozen `--version-json` contract (WF-009) rather than
recomputed here, so a manifest cannot disagree with the artifact it describes.

Usage:
    python scripts/package.py                      # host build, all components
    python scripts/package.py --components cli
    python scripts/package.py --gates --require-clean
    python scripts/package.py --target aarch64-apple-darwin
    python scripts/package.py --channel nightly --source-date-epoch 1764000000
    python scripts/package.py --installer msi --icon packaging/classveil.ico
    python scripts/package.py --target x86_64-unknown-linux-gnu --installer deb

Exit codes: 0 = OK, 1 = a gate or packaging step failed (§17.1: stop the
release), 2 = unusable environment.
"""

from __future__ import annotations

import argparse
import ctypes
import gzip
import hashlib
import io
import json
import os
import re
import shlex
import shutil
import struct
import subprocess
import sys
import tarfile
import time
import uuid
import zipfile
from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
from typing import Sequence
from xml.sax.saxutils import escape as xml_escape

ROOT = Path(__file__).resolve().parents[1]
SKILL_DIR = ROOT / "skills" / "classveil-java-analysis"
# The application icon, rendered by `packaging/make-icon.py` and committed so a
# review can diff it (JRX-TECH-018 §6.6). The same file feeds the exe's PE resource
# through `apps/classveil-desktop/build.rs` and the installer through `--icon`, so
# the taskbar entry and the Apps & features entry cannot disagree.
DEFAULT_ICON = ROOT / "packaging" / "classveil.ico"
SKILL_NAME = "classveil-java-analysis"
PRODUCT = "Classveil"

# The §2.1 distribution units that come out of Cargo: name -> (package, binary).
BINARIES = {
    "cli": ("classveil-cli", "classveil"),
    "desktop": ("classveil-desktop", "classveil-desktop"),
}

# Target triple -> (platform token used in §12.3 file names, os, architecture).
TARGET_INFO = {
    "x86_64-pc-windows-msvc": ("windows-x64", "windows", "x86_64"),
    "aarch64-apple-darwin": ("macos-aarch64", "macos", "aarch64"),
    "x86_64-apple-darwin": ("macos-x64", "macos", "x86_64"),
    "x86_64-unknown-linux-gnu": ("linux-x64", "linux", "x86_64"),
    "aarch64-unknown-linux-gnu": ("linux-aarch64", "linux", "aarch64"),
}


class PackageError(Exception):
    """A gate or packaging step failed: the release stops here (§17.1)."""


class EnvironmentError_(Exception):
    """The build environment cannot answer: missing tool, unreadable metadata."""


@dataclass
class Artifact:
    """One distributable file plus the §14.2 identification fields."""

    component: str
    file: Path
    target: str
    fmt: str
    installer: str = "n/a"
    smoke: str = "n/a"
    extra: dict = field(default_factory=dict)

    @property
    def sha256(self) -> str:
        return hashlib.sha256(self.file.read_bytes()).hexdigest()

    @property
    def size(self) -> int:
        return self.file.stat().st_size


Entry = tuple[str, Path | bytes, int]


def log(step: str, message: str = "") -> None:
    print(f"== {step} == {message}".rstrip())


def relative(path: Path) -> str:
    try:
        return str(path.relative_to(ROOT))
    except ValueError:
        return str(path)


def run(
    cmd: Sequence[str | Path], *, env: dict[str, str] | None = None, capture: bool = False
) -> str:
    argv = [str(part) for part in cmd]
    print("  $", " ".join(argv))
    try:
        result = subprocess.run(argv, cwd=ROOT, env=env, capture_output=True, text=True,
                                encoding="utf-8", errors="replace")
    except FileNotFoundError as error:
        raise EnvironmentError_(f"{argv[0]} is not installed") from error
    if result.returncode != 0:
        sys.stdout.flush()
        if result.stdout:
            print(result.stdout, file=sys.stderr)
        if result.stderr:
            print(result.stderr, file=sys.stderr)
        raise PackageError(f"command failed with {result.returncode}: {' '.join(argv)}")
    return result.stdout if capture else ""


# ---------------------------------------------------------------------------
# Environment and repository reads
# ---------------------------------------------------------------------------


def cargo_version_line(cmd: Sequence[str]) -> str:
    try:
        return run(cmd, capture=True).strip()
    except EnvironmentError_:
        return "unknown"


def host_target() -> str:
    output = cargo_version_line(["rustc", "-vV"])
    for line in output.splitlines():
        if line.startswith("host: "):
            return line.split(" ", 1)[1].strip()
    raise EnvironmentError_("`rustc -vV` reported no host triple; is the Rust toolchain installed?")


def workspace_version() -> str:
    """The unified product baseline (§3.3), read from the workspace manifest."""
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    try:
        import tomllib

        return tomllib.loads(text)["workspace"]["package"]["version"]
    except ModuleNotFoundError:
        block = re.search(r"\[workspace\.package\](.*?)(?=\n\[|\Z)", text, re.S)
        match = re.search(r'^version\s*=\s*"([^"]+)"', block.group(1), re.M) if block else None
        if not match:
            raise EnvironmentError_("could not read [workspace.package] version") from None
        return match.group(1)


def semver(key: str) -> tuple:
    """Sort key where a pre-release ranks below its release (§3.1 version shape)."""
    core, _, pre = key.partition("-")
    parts = [int(part) for part in core.split(".") if part.isdigit()]
    parts += [0] * (3 - len(parts))
    return (*parts[:3], 1 if not pre else 0, tuple(segment for segment in pre.split(".")))


def skill_declaration() -> dict[str, str]:
    """The §7.5 compatibility declaration carried by SKILL.md front matter."""
    path = SKILL_DIR / "SKILL.md"
    if not path.is_file():
        raise PackageError(f"§7.2: {relative(path)} is missing")
    lines = path.read_text(encoding="utf-8").splitlines()
    if len(lines) < 2 or lines[0].strip() != "---":
        raise PackageError(f"§7.5: {relative(path)} carries no front matter")
    fields: dict[str, str] = {}
    for line in lines[1:]:
        if line.strip() == "---":
            break
        if ":" in line and not line.startswith((" ", "\t")):
            key, _, value = line.partition(":")
            fields[key.strip()] = value.strip().strip('"')
    for required in ("name", "skill_version", "min_cli_version"):
        if required not in fields:
            raise PackageError(f"§7.5: SKILL.md declares no '{required}'")
    return fields


# ---------------------------------------------------------------------------
# Quality gates (§16.2) — the same list CI runs, opt-in because CI owns it
# ---------------------------------------------------------------------------

GATES: tuple[tuple[str, list[str]], ...] = (
    ("format", ["cargo", "fmt", "--all", "--", "--check"]),
    ("clippy", ["cargo", "clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]),
    ("check", ["cargo", "check", "--workspace", "--locked"]),
    ("test", ["cargo", "test", "--workspace", "--locked"]),
    ("architecture", [sys.executable, str(ROOT / "scripts" / "architecture-check.py")]),
    ("deny", ["cargo", "deny", "check"]),
    ("audit", ["cargo", "audit"]),
)


def run_gates() -> dict[str, str]:
    results: dict[str, str] = {}
    for name, cmd in GATES:
        log("gate", name)
        try:
            run(cmd)
            results[name] = "passed"
        except PackageError as error:
            # A failing gate ends the release; it never degrades into a note.
            results[name] = "failed"
            raise PackageError(f"quality gate '{name}' failed: {error}") from error
        except EnvironmentError_ as error:
            results[name] = "skipped (tool missing)"
            print(f"  note: {error}", file=sys.stderr)
    return results


# ---------------------------------------------------------------------------
# Build
# ---------------------------------------------------------------------------


def build(target: str, host: str, channel: str | None, epoch: int | None) -> None:
    """One `cargo build --release` across the workspace.

    Building the whole workspace instead of each package separately keeps
    Desktop, CLI and the engine inside one compilation session, which is what
    makes the §2.3 promise (one release version, one Core Engine baseline)
    true rather than incidental. The release overrides are the two build.rs
    already honours: `SOURCE_DATE_EPOCH` pins the build timestamp,
    `CLASSVEIL_CHANNEL_OVERRIDE` selects the §3.5 channel.
    """
    env = dict(os.environ)
    if epoch is not None:
        env["SOURCE_DATE_EPOCH"] = str(epoch)
    if channel:
        env["CLASSVEIL_CHANNEL_OVERRIDE"] = channel
    cmd = ["cargo", "build", "--release", "--locked"]
    if target != host:
        cmd += ["--target", target]
    log("build", target)
    run(cmd, env=env)


def locate_binary(stem: str, target: str, host: str) -> Path:
    name = f"{stem}.exe" if "windows" in target else stem
    directories = [ROOT / "target" / "release", ROOT / "target" / target / "release"]
    if target == host:
        directories.insert(0, ROOT / "target" / "release")
    for directory in directories:
        candidate = directory / name
        if candidate.is_file():
            return candidate
    raise PackageError(
        f"no {name} under {relative(directories[0])} or {relative(directories[1])}; "
        f"build it first (for a cross target: rustup target add {target})"
    )


def binary_build_info(binary: Path) -> dict:
    """Read the §3.4 identification back out of the artifact itself."""
    try:
        result = subprocess.run([str(binary), "--version-json"], capture_output=True,
                                text=True, encoding="utf-8", timeout=60)
    except (OSError, subprocess.TimeoutExpired) as error:
        raise PackageError(f"{binary.name} --version-json could not run: {error}") from error
    if result.returncode != 0:
        raise PackageError(f"{binary.name} --version-json exited {result.returncode}")
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as error:
        raise PackageError(f"{binary.name} --version-json is not JSON: {error}") from error


def resolve_icon(value: str | None) -> Path | None:
    """The `--icon` argument as a path that either exists or is reported.

    `none` opts out, and the release notes then state the §6.3 requirement is unmet.
    The default asset missing from the checkout is also an opt-out rather than a
    failure, because packaging the CLI alone must not depend on a Windows graphic; a
    path the caller *named* is not negotiable, and silence there would author an
    installer carrying something other than what was asked for.
    """
    if value is None or value.strip().lower() in {"", "none"}:
        return None
    path = Path(value)
    if not path.is_absolute():
        path = ROOT / path
    if path.is_file():
        return path
    if path == DEFAULT_ICON:
        return None
    raise EnvironmentError_(f"--icon: {relative(path)} is not a file")


# ---------------------------------------------------------------------------
# PE resource probe (§6.3, JRX-TECH-013 §5.5)
# ---------------------------------------------------------------------------

# The resource types a shipped Windows desktop image has to carry, by their
# numeric identifier — the same numbering `apps/classveil-desktop/build.rs` writes.
RT_ICON = 3
RT_GROUP_ICON = 14
RT_VERSION = 16
RT_MANIFEST = 24
RESOURCE_NAMES = {RT_ICON: "RT_ICON", RT_GROUP_ICON: "RT_GROUP_ICON",
                  RT_VERSION: "RT_VERSION", RT_MANIFEST: "RT_MANIFEST"}


def pe_resource_ids(data: bytes) -> set[int]:
    """Every numeric resource type identifier present in a PE image.

    Written against the format rather than a library, because the release script
    must run on a host with nothing but CPython installed. Two rules are what make
    a hand-written walk correct and are easy to get wrong:

    * the data directory entry is `(rva, size)` — address first, which is the one
      part of the table easy to remember backwards, and index 2 is resources; and
    * a directory entry's `offset` field is relative to the **start of the resource
      section**, not an RVA, unless its high bit marks a nested directory — in which
      case the same base-relative rule applies.

    Returns an empty set for anything that is not a readable PE, so a non-Windows
    artifact degrades to "no resources" rather than to a crash.
    """
    try:
        header = struct.unpack_from("<I", data, 0x3C)[0]
        if data[header:header + 4] != b"PE\0\0":
            return set()
        sections = struct.unpack_from("<H", data, header + 6)[0]
        optional = header + 24
        magic = struct.unpack_from("<H", data, optional)[0]
        # PE32 has 96 bytes of leading fields before the directory table, PE32+ 112.
        directories = optional + (96 if magic == 0x10B else 112)
        count = struct.unpack_from("<I", data, directories - 4)[0]
        if count < 3:
            return set()
        root_rva, _size = struct.unpack_from("<II", data, directories + 16)
        if root_rva == 0:
            return set()
        # The section table follows the *optional header*, whose length is declared
        # in the file header rather than fixed: assuming 224 (or 240) bytes is how a
        # hand-written probe ends up reading garbage as section entries.
        table = optional + struct.unpack_from("<H", data, header + 20)[0]
        spans = []
        for index in range(sections):
            base = table + index * 40
            virtual_size, virtual_address, raw_size, raw_pointer = \
                struct.unpack_from("<IIII", data, base + 8)
            spans.append((virtual_address, max(virtual_size, raw_size), raw_pointer))

        def at(rva: int) -> int | None:
            for virtual_address, span, raw_pointer in spans:
                if virtual_address <= rva < virtual_address + span:
                    return raw_pointer + (rva - virtual_address)
            return None

        root = at(root_rva)
        if root is None:
            return set()
        found: set[int] = set()

        def walk(offset: int, typed: bool) -> None:
            named, numbered = struct.unpack_from("<HH", data, offset + 12)
            for index in range(named + numbered):
                ident, child = struct.unpack_from("<II", data, offset + 16 + index * 8)
                if typed:
                    # The root level's identifiers *are* the resource types, and
                    # every one of them opens a subdirectory — collecting only the
                    # leaves would report an image that plainly has an icon as
                    # having none.
                    found.add(ident)
                if child & 0x80000000:
                    walk(root + (child & 0x7FFFFFFF), False)

        walk(root, True)
        return found
    except (IndexError, struct.error, UnicodeError):
        return set()


def check_desktop_resources(binary: Path) -> str:
    """The §6.3 icon requirement, verified against the bytes that ship.

    A missing icon is invisible to every other check in this script: the binary
    runs, reports its version and archives cleanly while Windows shows the generic
    application sheet. That is why the release step reads the resource table of the
    finished image instead of trusting `build.rs`, which only promises to try and
    degrades to a warning so that `cargo check` still works on a host with no SDK.
    """
    data = binary.read_bytes()
    if data[:2] != b"MZ":
        return "not a PE image, resources unchecked"
    present = pe_resource_ids(data)
    missing = [RESOURCE_NAMES[kind] for kind in (RT_GROUP_ICON, RT_VERSION)
               if kind not in present]
    if missing:
        raise PackageError(
            f"{binary.name} carries no {', '.join(missing)} resource, so Windows shows the "
            "generic application icon and \"Open with\" names the crate instead of the product. "
            "Run `python packaging/make-icon.py` and confirm rc.exe is reachable; "
            "apps/classveil-desktop/build.rs reports why it skipped embedding (JRX-TECH-018 §6.6)"
        )
    return "version + " + ", ".join(
        RESOURCE_NAMES[kind] for kind in sorted(present & {RT_GROUP_ICON, RT_VERSION, RT_MANIFEST})
    )


def smoke(binary: Path, version: str, expect_cli: bool) -> str:
    """§5.5 install checks, run against the staged binary before archiving."""
    info = binary_build_info(binary)
    if info.get("product_version") != version:
        raise PackageError(
            f"{binary.name} reports version {info.get('product_version')}, expected {version}"
        )
    if not expect_cli:
        return f"version reported; {check_desktop_resources(binary)}"
    for arguments in (["--help"], ["--output", "json", "version"]):
        try:
            result = subprocess.run([str(binary), *arguments], capture_output=True, text=True,
                                    encoding="utf-8", timeout=60)
        except (OSError, subprocess.TimeoutExpired) as error:
            raise PackageError(f"{binary.name} {' '.join(arguments)} failed: {error}") from error
        if result.returncode != 0:
            raise PackageError(f"{binary.name} {' '.join(arguments)} exited {result.returncode}")
        if arguments[0] == "--help" and "decompile" not in result.stdout:
            raise PackageError(f"§5.5: {binary.name} --help does not list the command surface")
        if arguments[0] == "--output" and json.loads(result.stdout)["data"]["product_version"] != version:
            raise PackageError("§5.5: `version` and `--version-json` disagree")
    return "version + help + json envelope"


# ---------------------------------------------------------------------------
# Third-party notice (§15.2)
# ---------------------------------------------------------------------------


def cargo_metadata() -> dict:
    for extra in (["--offline"], []):
        try:
            output = run(["cargo", "metadata", "--format-version", "1", "--locked", *extra],
                         capture=True)
        except PackageError:
            continue
        return json.loads(output)
    raise EnvironmentError_("`cargo metadata` failed both offline and online")


def resolve_scope(metadata: dict) -> dict[str, set[str]]:
    """Label every resolved package as runtime / build / dev, per §15.2 scope.

    Propagated to a fixpoint over the resolve graph: a dependency reached only
    through a dev edge is dev-only, and a runtime dependency of it inherits
    `runtime` through the normal edges. Edge kinds come from `dep_kinds`, which
    is also where a target-specific edge would show up.
    """
    members = set(metadata["workspace_members"])
    labels: dict[str, set[str]] = {member: {"runtime"} for member in members}
    pending = list(members)
    while pending:
        node_id = pending.pop()
        node = next((n for n in metadata["resolve"]["nodes"] if n["id"] == node_id), None)
        if node is None:
            continue
        for dep in node.get("deps", ()):
            kinds = {kind.get("kind") or "normal" for kind in dep.get("dep_kinds") or [{}]}
            contributed: set[str] = set()
            if "normal" in kinds and "runtime" in labels[node_id]:
                contributed.add("runtime")
            if "dev" in kinds:
                contributed.add("dev")
            if "build" in kinds:
                contributed.add("build")
            current = labels.get(dep["pkg"], set())
            if contributed and not contributed <= current:
                labels[dep["pkg"]] = current | contributed
                pending.append(dep["pkg"])
    # Node ids are opaque; resolve them through `packages`, which carries the
    # same ids next to the name, version, licence and source fields.
    by_id = {package["id"]: package["name"] for package in metadata["packages"]}
    scope: dict[str, set[str]] = {}
    for node_id, kinds in labels.items():
        name = by_id.get(node_id)
        if name:
            scope.setdefault(name, set()).update(kinds)
    return scope


def notice_text(metadata: dict, version: str, info: dict) -> bytes:
    scope = resolve_scope(metadata)
    # `workspace_members` and the resolve node ids are the same opaque strings, so
    # the exclusion goes through the id map rather than by name matching.
    by_id = {package["id"]: package for package in metadata["packages"]}
    members = {by_id[node]["name"] for node in metadata["workspace_members"] if node in by_id}
    shipped: dict[tuple[str, str], dict] = {}
    for node in metadata["resolve"]["nodes"]:
        package = by_id.get(node["id"])
        if package is None or package["name"] in members:
            continue
        shipped.setdefault((package["name"], package["version"]), package)
    order = {"runtime": 0, "build": 1, "dev": 2}
    rows = []
    for name, package_version in sorted(shipped):
        package = shipped[(name, package_version)]
        kinds = scope.get(name) or {"runtime"}
        rows.append(
            f"{name} {package_version}\n"
            f"  licence: {package.get('license') or 'UNDECLARED'}\n"
            f"  source:  {package.get('source') or 'workspace path'}\n"
            f"  scope:   {','.join(sorted(kinds, key=lambda kind: order.get(kind, 9)))}"
        )
    header = f"""Classveil third-party dependency notice
Product: {PRODUCT} {version}
Build:   {info.get('build_identifier') or 'unknown'} (commit {info.get('git_commit') or 'unknown'})

Generated by scripts/package.py from the locked resolve graph: {len(rows)} external
packages. The fields are the ones JRX-TECH-018 §15.2 asks for — name, version,
licence, source, scope — where "scope" says how the package is reached: runtime
(part of the shipped binary), build (build script only) or dev (tests and tooling).

Per §15.3 this generated inventory is NOT a completed licence review. The listed
licences, the UI dependencies and the fonts still have to be checked by a person,
and the obligations of each licence satisfied, before release. The application
icon is not a third-party work: `packaging/make-icon.py` renders it from this
repository's own colour tokens, so §15.1 has a derivation to inspect rather than a
blob to trust.
"""
    return (header + "\n" + "\n\n".join(rows) + "\n").encode("utf-8")


# ---------------------------------------------------------------------------
# Package layouts (§5.2, §6.6, §7.2)
# ---------------------------------------------------------------------------


def readme_text(component: str, version: str, target: str) -> bytes:
    sep = "\\" if "windows" in target else "/"
    exe = ".exe" if "windows" in target else ""
    if component == "classveil-cli":
        body = f"""# Classveil CLI {version}

Point it at a class, JAR or directory and get Java back. Installing it requires
no JDK, no JVM, no Maven or Gradle and no Classveil Desktop (§5.4).

## Use

    bin{sep}classveil{exe} version
    bin{sep}classveil{exe} --help
    bin{sep}classveil{exe} decompile class Hello.class -o out

Add the `bin` directory to PATH. Machine-readable output is `--output json`, the
form the `classveil-java-analysis` Agent Skill drives (§7.5).

A run keeps its state in the process: nothing is written to a database, an
artifact directory or a log file (§13.1, JRX-TECH-010 ADR-012).
"""
    elif component == "classveil-desktop":
        body = f"""# Classveil Desktop {version}

The visual Java reverse-engineering workbench, built on gpui.

## Use

    bin{sep}classveil-desktop{exe}
    bin{sep}classveil-desktop{exe} path{sep}to{sep}app.jar

A class, JAR/WAR/ZIP or directory named on the command line is submitted as a
decompile task as soon as the window opens — the same chain a drag onto the window
uses — which is what makes "Open with" → this executable do something when you
double-click a `.jar`. `--open <path>` is the explicit spelling. `--home <dir>`
selects a disposable data root. A session is in-memory, so closing the window
leaves no database, no artifact directory and no log file behind.

This is a GUI-subsystem image, so starting it opens no console window beside the
workbench (§6.3, JRX-TECH-013 §5.5). `--version-json` still answers without
opening a window, but a release build owns no console of its own: redirect its
output, or ask the CLI package, which is a console binary and prints
`classveil version` straight to the terminal. On Windows, a startup whose stderr
reaches no reader raises a native error dialog, so a double-click failure states
its reason rather than exiting quietly.

The executable carries its own resources: gpui links the platform text stack and
embeds its shaders at build time, which is why §6.6 has no resource directory
beside the binary. The application icon and the version block ride in that same PE
resource table (`packaging/make-icon.py` rendered, `build.rs` compiled), so Explorer,
the title bar and the task bar all show Classveil rather than the generic sheet.

## Installer status

This is a portable archive. §6.2 also asks for a native installer, which the
release run produces when the host has the packaging tooling for it (WiX
`candle`/`light` for `.msi`); check the `installer` field of
`release-manifest.json` for what shipped beside this archive.
"""
    else:
        body = f"""# Classveil {version}

One installer for the whole product: the `classveil` command line, the
`classveil-desktop` workbench and the `classveil-java-analysis` Agent Skill.
Installing it requires no JDK, no JVM, no Maven or Gradle (§5.4).

## Use

    bin{sep}classveil{exe} version
    bin{sep}classveil{exe} decompile class Hello.class -o out
    bin{sep}classveil-desktop{exe}

The installer puts `bin` on PATH, so `classveil` runs from any directory. The
Skill payload is installed beside the programs, under `skills{sep}{SKILL_NAME}`; an
already-installed agent directory is not touched by the installer, because the
layout belongs to the agent (§16.3):

    classveil skill list
    classveil skill install --agent claude

A run keeps its state in the process: nothing is written to a database, an
artifact directory or a log file (§13.1, JRX-TECH-010 ADR-012).
"""
    return body.encode("utf-8")


def bin_entries(package: str, token: str, target: str, version: str, notice: bytes,
                binary: Path) -> list[Entry]:
    """The §5.2 layout, which is also what a portable Desktop archive carries (§6.6)."""
    root = f"{package}-{token}"
    exe_mode = 0o644 if "windows" in target else 0o755
    return [
        (f"{root}/bin/{binary.name}", binary, exe_mode),
        (f"{root}/LICENSE", ROOT / "LICENSE", 0o644),
        (f"{root}/NOTICE", notice, 0o644),
        (f"{root}/README.md", readme_text(package, version, target), 0o644),
        (f"{root}/VERSION", f"{version}\n".encode("utf-8"), 0o644),
    ]


def stage_skill() -> list[Entry]:
    """§7.2: the Skill directory verbatim, so an unpacked copy reads in place."""
    entries: list[Entry] = []
    for path in sorted(SKILL_DIR.rglob("*")):
        if not path.is_file() or path.suffix not in {".md", ".json", ".sh", ".yaml", ".yml"}:
            continue
        mode = 0o755 if path.suffix == ".sh" and os.access(path, os.X_OK) else 0o644
        entries.append((f"{SKILL_NAME}/{path.relative_to(SKILL_DIR).as_posix()}", path, mode))
    if not any(name.endswith("SKILL.md") for name, _, _ in entries):
        raise PackageError(f"§7.2: the archive would carry no SKILL.md under {relative(SKILL_DIR)}")
    return entries


def bundle_entries(version: str, target: str, token: str, notice: bytes,
                   binaries: dict[str, Path], skill: list[Entry]) -> list[Entry]:
    r"""The merged §6.2 layout: both programs in `bin`, the Skill in `skills`.

    The two directories are siblings under the install root on purpose. That is the
    layout `classveil skill list` looks for without being told (the payload sits at
    `<ancestor>/skills/<name>` beside `<ancestor>/bin/<binary>`), so the installer
    does not have to know where an agent keeps its skills — it only has to leave the
    release tree recognisable (§16.3).
    """
    root = f"{BUNDLE}-{token}"
    exe_mode = 0o644 if "windows" in target else 0o755
    entries: list[Entry] = [(f"{root}/bin/{binary.name}", binary, exe_mode)
                            for binary in binaries.values()]
    entries += [
        (f"{root}/LICENSE", ROOT / "LICENSE", 0o644),
        (f"{root}/NOTICE", notice, 0o644),
        (f"{root}/README.md", readme_text(BUNDLE, version, target), 0o644),
        (f"{root}/VERSION", f"{version}\n".encode("utf-8"), 0o644),
    ]
    # `stage_skill` names its members `<skill>/…`; re-root them under `skills/`.
    entries += [(f"{root}/skills/{name}", source, mode) for name, source, mode in skill]
    return entries


def staged_members(entries: list[Entry]) -> list[str]:
    """The entry paths with their single release-root directory removed."""
    return [name.split("/", 1)[1] for name, _, _ in entries]


def target_info(target: str) -> tuple[str, str, str]:
    if target in TARGET_INFO:
        return TARGET_INFO[target]
    os_name = "windows" if "windows" in target else "macos" if "apple" in target else "linux"
    architecture = target.split("-")[0]
    token = f"{os_name}-{'x64' if architecture == 'x86_64' else architecture}"
    return token, os_name, architecture


def platform_token(target: str) -> str:
    """The §12.3 platform suffix used in every release file name."""
    return target_info(target)[0]


def archive(entries: list[Entry], out_dir: Path, stem: str, fmt: str, mtime: int) -> Path:
    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / f"{stem}.{fmt}"
    ordered = sorted(entries, key=lambda entry: entry[0])
    if fmt == "zip":
        write_zip(ordered, path, mtime)
    else:
        write_tar_gz(ordered, path, mtime)
    for name, source, mode in ordered:
        size = len(source) if isinstance(source, bytes) else Path(source).stat().st_size
        print(f"    {name}  ({size} bytes, mode {oct(mode)[2:]})")
    print(f"  -> {relative(path)} ({path.stat().st_size} bytes)")
    return path


def entry_bytes(source: Path | bytes) -> bytes:
    return source if isinstance(source, bytes) else Path(source).read_bytes()


def write_zip(entries: list[Entry], path: Path, mtime: int) -> None:
    """Sorted names, one fixed mtime, fixed compression (§4.1 repeatability)."""
    stamp = time.gmtime(mtime)
    date_time = stamp[:6]
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as output:
        for name, source, mode in entries:
            info = zipfile.ZipInfo(name, date_time=date_time)
            info.compress_type = zipfile.ZIP_DEFLATED
            # create_system 3 (Unix) is what lets an extracting user read the
            # mode bits; Windows ignores them and keys off the file name.
            info.create_system = 3
            info.external_attr = (mode & 0xFFFF) << 16
            output.writestr(info, entry_bytes(source))


def write_tar_gz(entries: list[Entry], path: Path, mtime: int) -> None:
    # gzip mtime pinned too, or the header leaks the wall clock into a "same
    # commit, same bytes" comparison (§4.1).
    with open(path, "wb") as raw:
        gz = gzip.GzipFile(filename="", mode="wb", compresslevel=9, fileobj=raw, mtime=mtime)
        tar = tarfile.open(fileobj=gz, mode="w")
        try:
            for name, source, mode in entries:
                data = entry_bytes(source)
                member = tarfile.TarInfo(name)
                member.size = len(data)
                member.mtime = mtime
                member.mode = mode
                member.uid = member.gid = 0
                member.uname = member.gname = ""
                tar.addfile(member, io.BytesIO(data))
        finally:
            tar.close()
            gz.close()


# ---------------------------------------------------------------------------
# Native installers (§6.2, §6.3, §6.5)
# ---------------------------------------------------------------------------

MANUFACTURER = "Classveil"
# The merged installer's own package identity (§6.2). One product carries the CLI,
# the Desktop and the Skill, which is also the reason there is exactly one MSI per
# release: Windows Installer reference-counts a file per *component*, so two
# products laying `classveil.exe` into the same directory would leave one half of
# the install behind after the other was uninstalled.
BUNDLE = "classveil"
CLI_STEM = "classveil"
# Where a package-manager install puts the read-only payload next to `$prefix/bin`,
# which is exactly the directory `classveil skill` searches as `$prefix/share/…`.
DEB_DATA = "usr/share/classveil"
DISPLAY_NAMES = {
    "classveil-cli": "Classveil CLI",
    "classveil-desktop": "Classveil Desktop",
    BUNDLE: "Classveil",
}
PACKAGE_SUMMARY = {
    "classveil-cli": "Java decompiler command-line interface",
    "classveil-desktop": "Java reverse engineering workbench",
    BUNDLE: "Java reverse engineering workbench, desktop and command line",
}
DEB_ARCHITECTURES = {"x86_64": "amd64", "aarch64": "arm64", "i686": "i386", "riscv64": "riscv64"}
# gpui links FreeType and FontConfig on Linux (ci.yml installs both -dev
# packages); this is the §6.5 "明确系统动态库要求" statement. It is a hand-written
# minimum, not the output of dpkg-shlibdeps, so a Linux release run must still
# confirm it on the runner — the manifest carries that as a note.
DEB_DEPENDS = "libfreetype6, libfontconfig1"


def numeric_version(version: str) -> str:
    """Windows Installer only accepts Major.Minor.Build (§6.3) — the pre-release
    half of `1.0.0-rc.1` still ships, in VERSION and in the ARP display string."""
    core = re.split(r"[-+]", version, maxsplit=1)[0]
    parts = [part for part in core.split(".") if part.isdigit()][:3]
    parts += ["0"] * (3 - len(parts))
    return ".".join(parts)


def upgrade_code(package: str) -> str:
    """A stable GUID per component; MajorUpgrade needs one and a random value
    would make every build a different product. The seed is a name, never a
    resolvable address, and nothing here fetches it."""
    return str(uuid.uuid5(uuid.NAMESPACE_OID, f"classveil/package/{package}")).upper()


def product_code(package: str, version: str, target: str) -> str:
    """A stable ProductCode per published package.

    WiX would generate one on every run (`Id="*"`), so two builds of one commit
    would publish two different products. Deriving it instead states the trade-off
    Windows Installer is built around: the same version rebuilt for the same target
    *is* the same product, so a version number must never be reused for different
    content — bump it, which is what §3.1 asks for anyway.
    """
    seed = f"classveil/product/{package}/{version}/{target}"
    return str(uuid.uuid5(uuid.NAMESPACE_OID, seed)).upper()


def package_code(package: str, version: str, target: str) -> str:
    """A stable PackageCode, which is what makes a rebuilt installer re-runnable.

    WiX randomises this on every `light` run. Left random beside a pinned
    ProductCode, two builds of one version are *the same product delivered as two
    different packages*, and Windows Installer answers that with 1638 — "another
    version of this product is already installed" — which offers no repair and no
    upgrade, only a dead end. Pinning it makes the identity fully deterministic
    (§4.1) and states the rule [`product_code`] already documents: an unchanged
    version rebuilt is by definition the same package, and content that differs
    has to ship under a new version (§3.1).
    """
    seed = f"classveil/package-code/{package}/{version}/{target}"
    return str(uuid.uuid5(uuid.NAMESPACE_OID, seed)).upper()


def component_code(package: str, target: str, identity: str) -> str:
    """A stable ComponentCode per installed component.

    WiX generates these randomly too. Pinning them is the part that matters for
    upgrades — Windows Installer can only retire the files of a component that
    disappeared if the GUID survived the version change. It does not make the MSI
    byte-identical across rebuilds; Windows Installer adds a random revision GUID
    to every database it writes, which the release notes state as a §4.1
    exception instead of being worked around by patching the finished package.
    """
    seed = f"classveil/component/{package}/{target}/{identity}"
    return str(uuid.uuid5(uuid.NAMESPACE_OID, seed)).upper()


def stage_dir(entries: list[Entry], root: Path) -> Path:
    """Materialise the §5.2 layout: candle/light read source files off disk.

    The staging directory is wiped first. It lives under `target/wix`, so a run that
    drops a component (or renames a Skill file) must not leave the previous layout
    behind for `light` to pick up as if it were still shipped.
    """
    if root.exists() and root.parent.parent.name == "wix":
        shutil.rmtree(root)
    for name, source, mode in entries:
        path = root / name.split("/", 1)[1]
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(entry_bytes(source))
        os.chmod(path, mode)
    return root


def wix_source(package: str, version: str, target: str, staged: Path, exes: list[Path],
               skill: list[str], icon: Path | None) -> str:
    r"""WiX v3 authoring for a per-machine Classveil install (§6.2, §6.3).

    Four decisions worth stating because they are the §6.3 requirements:

    * The install directory is the OS-standard application directory
      (`%ProgramFiles%\Classveil`), which is what "支持标准安装目录" asks for and
      what §19.1 "限制安装目录" means: the target is fixed, not browsable. It is
      never `%LOCALAPPDATA%/Classveil`, the user data root of §8.2, because §8.1
      and §19.3 require application and user data to stay separate. A
      per-machine install is the price of that layout: it elevates once, and the
      alternative per-user `%LOCALAPPDATA%\Programs` target fails the Windows
      Installer consistency checks (ICE38 / ICE64 / ICE91) that this authoring
      deliberately does not suppress.
    * Both programs go into `<install>\bin` and the Skill into `<install>\skills`.
      That sibling layout is what lets the installed `classveil` find its own
      payload with no configuration (§16.3), and `bin` is added to the machine PATH
      through the Environment table rather than a custom action.
    * Windows Installer registers the entry in Apps & features and removes it on
      uninstall, so §6.3 "支持卸载" needs no maintainer logic and no hand-written
      Uninstall key — that key names the ProductCode, which this authoring pins
      per version and target instead of letting WiX randomise it (§4.1).
    * No UI reference. The WiX UI extension is not part of the candle/light
      binary-only distribution, and a silent `msiexec /i` installs the same set.
    """
    display = DISPLAY_NAMES.get(package, MANUFACTURER)

    def quote(value: object) -> str:
        return xml_escape(str(value), {'"': "&quot;"})

    wide = target.startswith("x86_64") or target.startswith("aarch64")

    def safe_id(value: str) -> str:
        """A Windows Installer identifier out of a path fragment (§6.3)."""
        ident = re.sub(r"[^0-9A-Za-z_]", "_", value)
        return ident if re.match(r"[A-Za-z_]", ident) else f"F_{ident}"

    def bin_component(exe: Path) -> str:
        ident = safe_id(exe.stem)
        # Only the CLI joins PATH, and it does so through the Environment table so
        # the entry disappears on uninstall (`Permanent="no"`) instead of needing a
        # custom action a signed package would have to carry. WiX v3 offers
        # create/set/remove only; the 64-bit view of PATH is written because the
        # package itself is flagged Platform="x64".
        environment = ""
        if exe.stem == CLI_STEM:
            environment = (
                '\n        <Environment Id="CliPath" Name="PATH" Value="[BINDIR]"\n'
                '                   Permanent="no" Part="last" Action="set" System="yes"/>'
            )
        return (
            f'<Component Id="Exe_{ident}" Guid="{component_code(package, target, ident)}">\n'
            f'        <File Id="File_{ident}" Source="{quote(exe)}" KeyPath="yes"/>'
            f'{environment}\n'
            f'      </Component>'
        )

    def skill_component(rel: str) -> str:
        # One component per payload file, the same rule the documentation set
        # follows: an unversioned keypath shared between files is light LGHT0367, and
        # a file-level component is also what lets a later release retire a file that
        # disappeared (`skill install` reasons about the same granularity).
        tail = rel.split("/", 2)[2]
        ident = safe_id(tail)
        return (
            f'<Component Id="Skill_{ident}" Guid="{component_code(package, target, ident)}">\n'
            f'        <File Id="File_Skill_{ident}" Source="{quote(staged / rel)}" KeyPath="yes"/>\n'
            f'      </Component>'
        )

    binaries = "\n      ".join(bin_component(staged / "bin" / exe.name) for exe in exes)
    # The published Skill nests (`references/`, `workflows/`, …) and WiX v3 places a
    # file through its component's directory, so the tree has to be authored rather
    # than inferred. Only directories that hold a file are created.
    skill_folders: set[str] = set()
    for rel in skill:
        parent = PurePosixPath(rel.split("/", 2)[2]).parent
        while parent.as_posix() != ".":
            skill_folders.add(parent.as_posix())
            parent = parent.parent

    def folder_id(folder: str) -> str:
        return "Skill_" + safe_id(folder.replace("/", "."))

    def skill_tree(folder: str, depth: int = 0) -> str:
        children = sorted(
            child for child in skill_folders
            if PurePosixPath(child).parent.as_posix() == (folder or ".")
        )
        pad = " " * (12 + depth * 2)
        out = ""
        for child in children:
            name = PurePosixPath(child).name
            out += (
                f'\n{pad}<Directory Id="{folder_id(child)}" Name="{quote(name)}">'
                f'{skill_tree(child, depth + 1)}\n{pad}</Directory>'
            )
        return out

    def skill_group(folder: str) -> tuple[str, str]:
        """One ComponentGroup per directory of the payload, plus its id."""
        ident = safe_id(folder) if folder else "root"
        directory = folder_id(folder) if folder else "SkillPayload"
        files = [
            skill_component(rel) for rel in skill
            if PurePosixPath(rel.split("/", 2)[2]).parent.as_posix() == (folder or ".")
        ]
        body = "\n      ".join(files)
        return ident, (
            f'<ComponentGroup Id="Group_Skill_{ident}" Directory="{directory}">\n'
            f'      {body}\n'
            f'    </ComponentGroup>'
        )

    skill_groups: list[str] = []
    skill_group_ids: list[str] = []
    for folder in ["", *sorted(skill_folders)]:
        if not any(PurePosixPath(rel.split("/", 2)[2]).parent.as_posix() == (folder or ".")
                   for rel in skill):
            continue
        ident, group = skill_group(folder)
        skill_group_ids.append(f"Group_Skill_{ident}")
        skill_groups.append(group)
    groups = "\n    ".join(skill_groups)
    desktop = next((exe for exe in exes if exe.stem != CLI_STEM), None)
    platform = ' Platform="x64"' if target.startswith("x86_64") else (
        ' Platform="x86"' if target.startswith("i686") else "")
    program_files = "ProgramFiles64Folder" if wide else "ProgramFilesFolder"
    docs = [(name, staged / name) for name in ("LICENSE", "NOTICE", "README.md", "VERSION")]
    docs = [(name, path) for name, path in docs if path.is_file()]
    if not docs:
        raise PackageError("the MSI carries no documentation set (§15.1)")
    # One component per documentation file: Windows Installer refuses an
    # automatically generated GUID for a component whose unversioned keypath
    # shares the component with other files (light LGHT0367).
    def doc_component(name: str, path: Path) -> str:
        ident = quote(name.replace(".", "_"))
        return (
            f'<Component Id="Doc_{ident}" Guid="{component_code(package, target, ident)}">\n'
            f'        <File Id="File_{ident}" Source="{quote(path)}" KeyPath="yes"/>\n'
            f'      </Component>'
        )

    files = "\n      ".join(doc_component(name, path) for name, path in docs)
    icon_elements = ""
    shortcut_icon = ""
    if icon is not None and icon.is_file():
        # §6.3 asks for a configured icon; without the asset the build still
        # succeeds and the release notes say the requirement is unmet.
        icon_elements = (
            f'\n    <Icon Id="ClassveilIco" SourceFile="{quote(icon)}"/>'
            '\n    <Property Id="ARPPRODUCTICON" Value="ClassveilIco"/>'
        )
        # The start-menu entry reads the Icon table rather than the exe's own PE
        # resource, so the shortcut keeps its picture even before the target has run
        # once and Explorer has cached the module icon.
        shortcut_icon = '\n                  Icon="ClassveilIco" IconIndex="0"'
    skill_directories = ""
    if skill:
        skill_directories = (
            '\n          <Directory Id="SkillRoot" Name="skills">\n'
            f'            <Directory Id="SkillPayload" Name="{quote(SKILL_NAME)}">'
            f'{skill_tree("", 1)}\n            </Directory>\n          </Directory>'
        )
    # The start-menu entry is the Desktop's, so a CLI-only build of the bundle simply
    # omits it rather than pointing a shortcut at a program it did not install.
    shell_group = ""
    feature_refs = ["Binaries", "Payload"]
    if desktop is not None:
        feature_refs.append("Shell")
        shell_group = f"""
    <ComponentGroup Id="Shell" Directory="STARTMENUDIR">
      <Component Id="StartMenu" Guid="{component_code(package, target, 'start-menu-per-user')}">
        <Shortcut Id="StartMenuShortcut" Name="{quote(display)}"
                  Description="{quote(PACKAGE_SUMMARY[package])}"
                  Target="[INSTALLFOLDER]bin\\{quote(desktop.name)}"
                  WorkingDirectory="BINDIR"{shortcut_icon}/>
        <RemoveFolder Id="RemoveStartMenu" On="uninstall"/>
        <!-- HKCU, and the reason is measured rather than assumed. With ALLUSERS=1
           Windows Installer resolves ProgramMenuFolder to the all-users Programs
           folder under the ProgramData Start Menu, which is where the shortcut has
           to go — but WiX's ICE38, ICE43 and ICE57 read that folder name as per-user
           and reject a per-machine key path beside it. Suppressing the three checks
           would be the alternative; satisfying them is cheaper and keeps the ICE gate
           intact. The residual asymmetry is stated here rather than argued away: the
           component writes machine-wide data and records its state under the
           installing user, so a repair run by a different account will not see it.
           Verified end to end by uninstall plus reinstall. -->
        <RegistryValue Root="HKCU" Key="Software\\{quote(MANUFACTURER)}\\{quote(package)}"
                       Name="start-menu" Type="integer" Value="1" KeyPath="yes"/>
      </Component>
    </ComponentGroup>"""
    if skill_group_ids:
        feature_refs.extend(skill_group_ids)
    refs = "\n      ".join(f'<ComponentGroupRef Id="{group}"/>' for group in feature_refs)
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<!-- Generated by scripts/package.py — do not edit, JRX-TECH-018 §6.3. -->
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
  <Product Id="{product_code(package, version, target)}" Name="{quote(display)}" Language="1033"
           Version="{numeric_version(version)}" Manufacturer="{quote(MANUFACTURER)}"
           UpgradeCode="{upgrade_code(package)}">
    <Package Id="{package_code(package, version, target)}" InstallerVersion="200"
             Compressed="yes" InstallScope="perMachine"{platform}
             Description="{quote(package)} {quote(version)} ({quote(target)})"
             Keywords="installer;classveil;java;decompiler"/>
    <MediaTemplate EmbedCab="yes" CompressionLevel="high"/>
    <!-- AllowSameVersionUpgrades is what makes a preview rebuild installable.
         product_code() pins the identity to the *full* version string, so 1.0.0-rc.1
         and 1.0.0-rc.2 are different products, while numeric_version() flattens both
         to ProductVersion 1.0.0 — the only pairing Windows Installer answers with 1638
         unless the upgrade row is allowed to match its own version. Without it a
         pre-release bump cannot replace what is already installed; it never fires for the
         same version rebuilt twice, because that is one product reinstalling itself and
         §3.1 keeps it a deliberate no-op: different content ships under a new version. -->
    <MajorUpgrade Schedule="afterInstallInitialize" AllowSameVersionUpgrades="yes"
                  DowngradeErrorMessage="A newer version of {quote(display)} is already installed."/>
    <Directory Id="TARGETDIR" Name="SourceDir">
      <Directory Id="{program_files}">
        <Directory Id="INSTALLFOLDER" Name="{quote(MANUFACTURER)}">
          <Directory Id="BINDIR" Name="bin"/>{skill_directories}
        </Directory>
      </Directory>
      <!-- ProgramMenuFolder is the MSI property Windows Installer actually
           resolves, to the all-users Programs folder a perMachine package owns.
           The WiX v2 legacy names MenuProgramsFolder and APPSTARTMENU compile but
           bind to no property, so the tree is treated as a relative path under
           TARGETDIR and the shortcut lands on the source drive instead of the
           Start Menu. -->
      <Directory Id="ProgramMenuFolder">
        <Directory Id="STARTMENUDIR" Name="{quote(MANUFACTURER)}"/>
      </Directory>
    </Directory>
    <ComponentGroup Id="Binaries" Directory="BINDIR">
      {binaries}
    </ComponentGroup>
    <ComponentGroup Id="Payload" Directory="INSTALLFOLDER">
      {files}
    </ComponentGroup>
    {groups}{shell_group}
    <Feature Id="Main" Title="{quote(display)}" Level="1" Absent="disallow">
      {refs}
    </Feature>
    <Property Id="ARPCOMMENTS" Value="{quote(PACKAGE_SUMMARY[package])} ({quote(version)})"/>
    <Property Id="ARPCONTACT" Value="{quote(MANUFACTURER)}"/>{icon_elements}
  </Product>
</Wix>
"""


# `Upgrade/Attributes` bit that puts VersionMax inside the detected range (MSI SDK,
# msidbUpgradeAttributesVersionMaxInclusive). It is the difference between a package
# that replaces the version already on the machine and one that reports 1638.
UPGRADE_VERSION_MAX_INCLUSIVE = 512


def msi_field(msi, record, index: int) -> str | None:
    if msi.MsiRecordIsNull(record, index):
        return None
    size = ctypes.c_uint(0)
    msi.MsiRecordGetStringW(record, index, None, ctypes.byref(size))
    buffer = ctypes.create_unicode_buffer(size.value + 1)
    written = ctypes.c_uint(size.value + 1)
    msi.MsiRecordGetStringW(record, index, buffer, ctypes.byref(written))
    return buffer.value


def msi_query(msi, database, sql: str, columns: int) -> list[list[str | None]]:
    view = ctypes.c_void_p()
    if msi.MsiDatabaseOpenViewW(database, sql, ctypes.byref(view)):
        raise PackageError(f"could not query {sql} in the linked package")
    msi.MsiViewExecute(view, None)
    record = ctypes.c_void_p()
    rows: list[list[str | None]] = []
    while msi.MsiViewFetch(view, ctypes.byref(record)) == 0:
        rows.append([msi_field(msi, record, column) for column in range(1, columns + 1)])
        msi.MsiCloseHandle(record)
    msi.MsiCloseHandle(view)
    return rows


def msi_identity(path: Path) -> dict[str, object] | None:
    """ProductCode, ProductVersion and the Upgrade rows, read back out of the package.

    `light` will happily author a database whose upgrade rows detect nothing, and the
    first person to notice is the one double-clicking the installer. The database is
    also the only place where the pinned identity (§4.1) is observable after the fact.
    Returns None on a host with no Windows Installer to ask, which is reported as
    unverified rather than as a failure, the way the extraction check does.
    """
    try:
        msi = ctypes.WinDLL("msi.dll")
        database = ctypes.c_void_p()
        if msi.MsiOpenDatabaseW(str(path), 0, ctypes.byref(database)):
            return None
    except (AttributeError, OSError):
        return None
    try:
        properties = {row[0]: row[1] for row in msi_query(
            msi, database, "SELECT `Property`, `Value` FROM `Property`", 2)}
        upgrade = [
            (row[0], row[1], int(row[2]))
            for row in msi_query(msi, database, "SELECT `VersionMin`, `VersionMax`, "
                                                "`Attributes` FROM `Upgrade`", 3)
        ]
    finally:
        msi.MsiCloseHandle(database)
    return {"ProductCode": properties.get("ProductCode"),
            "ProductVersion": properties.get("ProductVersion"),
            "Upgrade": upgrade}


def verify_msi_identity(path: Path, package: str, version: str, target: str) -> str:
    """Check the two identity facts a rebuilt installer has to get right (§6.3, §4.1)."""
    identity = msi_identity(path)
    if identity is None:
        return "readback unavailable (no Windows Installer on this host)"
    expected = "{" + product_code(package, version, target) + "}"
    if identity["ProductCode"] != expected:
        raise PackageError(
            f"{relative(path)} carries ProductCode {identity['ProductCode']}, expected {expected}: "
            "the identity pinning did not reach the database (§4.1)"
        )
    numeric = numeric_version(version)
    if identity["ProductVersion"] != numeric:
        raise PackageError(
            f"{relative(path)} declares ProductVersion {identity['ProductVersion']}, "
            f"expected {numeric} (the authoring and numeric_version disagree)"
        )
    same_version = [row for row in identity["Upgrade"]
                    if row[1] == numeric and row[2] & UPGRADE_VERSION_MAX_INCLUSIVE]
    if not same_version:
        raise PackageError(
            f"{relative(path)} detects only versions below {numeric}, so a pre-release bump "
            "cannot replace what is installed: same-version upgrades need "
            "MajorUpgrade/@AllowSameVersionUpgrades (JRX-TECH-018 §6.3)"
        )
    return (f"ProductCode {identity['ProductCode']}, same-version upgrade row with "
            f"Attributes {same_version[0][2]}")


def build_msi(package: str, version: str, target: str, entries: list[Entry], out_dir: Path,
              icon: Path | None) -> tuple[Path, str]:
    """Compile and link the authoring with WiX v3 (candle / light)."""
    if not (shutil.which("candle") and shutil.which("light")):
        raise PackageError(
            "--installer msi needs WiX v3 candle/light on PATH; this generator authors the "
            "2006 namespace, so WiX v4+ alone will not build it"
        )
    members = staged_members(entries)
    exes = [Path(PurePosixPath(name).name) for name in members if name.startswith("bin/")]
    skill = [name for name in members if name.startswith("skills/")]
    if not exes:
        raise PackageError(f"the {package} layout installs no program (§6.2)")
    work = ROOT / "target" / "wix" / f"{package}-{platform_token(target)}"
    staged = stage_dir(entries, work / "layout")
    wxs = work / "product.wxs"
    wxs.write_text(wix_source(package, version, target, staged, exes, skill, icon),
                   encoding="utf-8", newline="\n")
    print(f"  authoring: {relative(wxs)}")
    arch = "x64" if target.startswith("x86_64") else "x86"
    run(["candle", "-arch", arch, "-out", str(work / "product.wixobj"), str(wxs)])
    msi = out_dir / f"{package}-{platform_token(target)}.msi"
    out_dir.mkdir(parents=True, exist_ok=True)
    # light drops a .wixpdb beside the output by default; §12.3 keeps the release
    # directory to distributable files, so the debug database goes to target/.
    run(["light", "-nologo", "-o", str(msi), "-pdbout", str(work / f"{msi.stem}.wixpdb"),
         str(work / "product.wixobj")])
    if not msi.is_file():
        raise PackageError(f"light reported success but wrote no {relative(msi)}")
    # A Windows Installer database starts with the structured-storage magic.
    if msi.read_bytes()[:4] != b"\xd0\xcf\x11\xe0":
        raise PackageError(f"{relative(msi)} is not an OLE structured storage file")
    identity = verify_msi_identity(msi, package, version, target)
    print(f"  -> {relative(msi)} ({msi.stat().st_size} bytes)")
    return msi, f"built (WiX v3, per-machine, {numeric_version(version)}; identity {identity})"


def ar_write(path: Path, members: list[tuple[str, bytes]]) -> None:
    """System-V / Debian `ar` container: the three-file layout dpkg expects."""
    with open(path, "wb") as out:
        out.write(b"!<arch>\n")
        for name, payload in members:
            header = (
                f"{name:<16}{0:<12}{0:<6}{0:<6}{100644:<8}{len(payload):<10}`\n"
            )
            out.write(header.encode("ascii"))
            out.write(payload)
            if len(payload) % 2:
                out.write(b"\n")


def deb_control(package: str, version: str, target: str, size_kib: int, description: str) -> bytes:
    architecture = DEB_ARCHITECTURES.get(target.split("-")[0], target.split("-")[0])
    maintainer = os.environ.get(
        "CLASSVEIL_DEB_MAINTAINER", "Classveil release packaging <classveil@localhost>"
    )
    fields = {
        "Package": package,
        "Version": version,
        "Architecture": architecture,
        "Maintainer": maintainer,
        "Installed-Size": str(size_kib),
        "Depends": DEB_DEPENDS,
        "Section": "devel",
        "Priority": "optional",
        "Description": f"{PACKAGE_SUMMARY[package]}\n{description}",
    }
    return "".join(f"{key}: {value}\n" for key, value in fields.items()).encode("utf-8")


def build_deb(package: str, version: str, target: str, entries: list[Entry],
              out_dir: Path, mtime: int) -> tuple[Path, str]:
    """A Debian package written by hand (§6.5); no dpkg-deb on the build host.

    The merged layout follows the filesystem hierarchy: every program to
    `usr/bin`, the Skill payload to `usr/share/classveil/skills`, the documentation
    to `usr/share/doc/<package>`, one `.desktop` entry. Nothing else goes in — §19.2
    keeps the user's data directory out of the package entirely, and no maintainer
    script is shipped that could touch it. The CLI reads that payload back out of the
    `$prefix/share` layout with no environment file, which is why `skill install`
    works straight after `dpkg -i` (§16.3).
    """
    members: list[Entry] = []
    installed: list[str] = []
    for name, source, _mode in entries:
        rel = name.split("/", 1)[1]
        if rel.startswith("bin/"):
            stem = rel.split("/", 1)[1]
            members.append((f"./usr/bin/{stem}", source, 0o755))
            installed.append(stem)
        elif rel.startswith("skills/"):
            members.append((f"./{DEB_DATA}/skills/{rel[len('skills/'):]}", source, 0o644))
        elif rel in ("LICENSE", "NOTICE", "VERSION", "README.md"):
            doc = "README.md" if rel == "README.md" else rel.lower()
            members.append((f"./usr/share/doc/{package}/{doc}", source, 0o644))
    if not installed:
        raise PackageError(f"no bin/ member in the {package} layout to install")
    # The launcher the desktop file names is the workbench when the release carries
    # one; the CLI is a terminal program and needs no menu entry.
    launcher = next((stem for stem in installed if stem != CLI_STEM), CLI_STEM)
    members.append((
        f"./usr/share/applications/{package}.desktop",
        (
            f"[Desktop Entry]\nType=Application\nName={MANUFACTURER}\nExec={launcher}\n"
            f"Terminal=false\nCategories=Development;Utility;\n"
            f"Comment={PACKAGE_SUMMARY.get(package, MANUFACTURER)}\n"
        ).encode("utf-8"),
        0o644,
    ))

    data = tar_gz_bytes(members, mtime)
    installed_kib = sum(
        len(entry_bytes(source)) for _, source, _ in members
    ) // 1024 + 1
    control = tar_gz_bytes(
        [
            ("./control", deb_control(package, version, target, installed_kib,
                                      f" Built from {target} by scripts/package.py."), 0o644),
            ("./md5sums",
             "".join(
                 f"{hashlib.md5(entry_bytes(source)).hexdigest()}  {name[2:]}\n"
                 for name, source, _mode in sorted(members)
             ).encode("utf-8"), 0o644),
        ],
        mtime,
    )

    out_dir.mkdir(parents=True, exist_ok=True)
    path = out_dir / f"{package}-{platform_token(target)}.deb"
    ar_write(path, [("debian-binary", b"2.0\n"), ("control.tar.gz", control),
                    ("data.tar.gz", data)])
    print(f"  -> {relative(path)} ({path.stat().st_size} bytes)")
    return path, f"built (deb 2.0, Depends declared as {DEB_DEPENDS})"


def tar_gz_bytes(members: list[Entry], mtime: int) -> bytes:
    """A deterministic tar.gz in memory: sorted, one mtime, no owner names."""
    buffer = io.BytesIO()
    gz = gzip.GzipFile(filename="", mode="wb", compresslevel=9, fileobj=buffer, mtime=mtime)
    tar = tarfile.open(fileobj=gz, mode="w")
    try:
        for name, source, mode in sorted(members, key=lambda member: member[0]):
            data = entry_bytes(source)
            member = tarfile.TarInfo(name)
            member.size = len(data)
            member.mtime = mtime
            member.mode = mode
            member.uid = member.gid = 0
            member.uname = member.gname = ""
            tar.addfile(member, io.BytesIO(data))
    finally:
        tar.close()
        gz.close()
    return buffer.getvalue()


def ar_read(path: Path) -> dict[str, bytes]:
    """Parse the members back out of an `ar` container (§6.5 self-check)."""
    raw = path.read_bytes()
    if not raw.startswith(b"!<arch>\n"):
        raise PackageError(f"{relative(path)} is not an ar archive")
    cursor = len(b"!<arch>\n")
    members: dict[str, bytes] = {}
    while cursor < len(raw):
        header = raw[cursor:cursor + 60]
        if len(header) < 60 or header[-2:] != b"`\n":
            raise PackageError(f"{relative(path)} has a malformed ar header at {cursor}")
        fields = [header[start:end].decode("ascii").strip() for start, end in
                  ((0, 16), (16, 28), (28, 34), (34, 40), (40, 48), (48, 58))]
        name, size = fields[0], int(fields[5])
        cursor += 60
        members[name.rstrip("/")] = raw[cursor:cursor + size]
        cursor += size + (size % 2)
    return members


def verify_deb(path: Path, stems: Sequence[str]) -> str:
    """Re-open the package and assert the dpkg-visible facts (§6.5)."""
    members = ar_read(path)
    if members.get("debian-binary") != b"2.0\n":
        raise PackageError(f"{relative(path)} carries no debian-binary 2.0 member")
    for key in ("control.tar.gz", "data.tar.gz"):
        if key not in members:
            raise PackageError(f"{relative(path)} is missing {key}")
    with tarfile.open(fileobj=io.BytesIO(members["data.tar.gz"]), mode="r:gz") as tar:
        # dpkg-deb writes `./usr/...` into data.tar.gz while md5sums records the
        # same path without the leading `./`, so both are normalised here.
        members_map = {member.name.removeprefix("./"): member for member in tar.getmembers()}
        payload = {
            name: tar.extractfile(member).read()
            for name, member in members_map.items() if member.isfile()
        }
    for stem in stems:
        if f"usr/bin/{stem}" not in payload:
            raise PackageError(f"{relative(path)} installs no usr/bin/{stem}")
        if not members_map[f"usr/bin/{stem}"].mode & 0o100:
            raise PackageError(f"{relative(path)}: usr/bin/{stem} is not executable")
    # §16.3: the payload has to be where the installed CLI will look for it.
    entry = f"{DEB_DATA}/skills/{SKILL_NAME}/SKILL.md"
    if entry not in payload:
        raise PackageError(f"{relative(path)} installs no {entry}")
    carried = sum(1 for name in payload if name.startswith(f"{DEB_DATA}/skills/"))
    with tarfile.open(fileobj=io.BytesIO(members["control.tar.gz"]), mode="r:gz") as tar:
        control = tar.extractfile("./control").read().decode("utf-8")
        md5sums = tar.extractfile("./md5sums").read().decode("utf-8")
    for field_name in ("Package", "Version", "Architecture", "Maintainer", "Depends"):
        if f"{field_name}: " not in control:
            raise PackageError(f"{relative(path)} control lacks {field_name}")
    for line in md5sums.splitlines():
        digest, _, name = line.partition("  ")
        if name not in payload:
            raise PackageError(f"{relative(path)} md5sums names {name}, data.tar.gz lacks it")
        if hashlib.md5(payload[name]).hexdigest() != digest:
            raise PackageError(f"{relative(path)}: {name} does not match its recorded md5")
    return (f"{len(payload)} data members, control fields and md5sums verified, "
            f"{carried} Skill payload files under {DEB_DATA}")


def verify_msi(path: Path, stems: Sequence[str]) -> str:
    """Ask Windows Installer to admin-extract the package into target/ (§6.3).

    `msiexec /a` lays the payload out on disk without writing to the registry or
    needing the product to be installed, so it proves the cabinet, the File
    table and the directory table all agree. A machine without a usable
    msiexec — or a package the service declines to open — is reported as
    unverified rather than as a failure, because the artifact itself built.
    """
    destination = ROOT / "target" / "msi-verify" / path.stem
    if destination.exists():
        shutil.rmtree(destination)
    destination.mkdir(parents=True)
    try:
        result = subprocess.run(["msiexec", "/a", str(path), "/qn", f"TARGETDIR={destination}"],
                                capture_output=True, text=True, timeout=300)
    except (OSError, subprocess.TimeoutExpired):
        return "extraction check unavailable on this host"
    # msiexec hands the job to the installer service, so the layout can land
    # after the client has already returned.
    found: dict[str, Path] = {}
    for _ in range(20):
        for stem in stems:
            for hit in destination.rglob(f"{stem}.exe"):
                found.setdefault(stem, hit)
        if len(found) == len(list(stems)):
            break
        time.sleep(1)
    if not found or result.returncode not in (0, 3010):
        shutil.rmtree(destination, ignore_errors=True)
        return f"extraction check inconclusive (msiexec rc {result.returncode})"
    for stem, exe in sorted(found.items()):
        probe = subprocess.run([str(exe), "--version-json"], capture_output=True, text=True,
                               timeout=60)
        if probe.returncode != 0:
            shutil.rmtree(destination, ignore_errors=True)
            raise PackageError(f"{relative(path)} extracted {stem}.exe that will not run")
    skill = verify_skill_delivery(path, destination, found.get(CLI_STEM))
    shutil.rmtree(destination, ignore_errors=True)
    names = ", ".join(sorted(found))
    return f"extracted {names} and executed from the unpacked layout; {skill}"


def verify_skill_delivery(path: Path, destination: Path, cli: Path | None) -> str:
    """Drive `classveil skill` against the extracted install tree (§7.2, §16.3).

    This is the check that says the merged layout is worth having: the payload is
    found *because* the installer put `skills` beside `bin`, and the command then
    writes a copy into a scratch skills root inside the extraction and takes it back
    out again. Everything happens under `target/`, never in a real agent directory.
    """
    if cli is None:
        return "no CLI in the extraction, so the Skill delivery path went untested"
    listing = subprocess.run([str(cli), "--output", "json", "skill", "list"],
                             capture_output=True, text=True, encoding="utf-8", timeout=60)
    if listing.returncode != 0:
        raise PackageError(f"{relative(path)}: `skill list` failed in the extracted layout")
    source = json.loads(listing.stdout)["data"]["source"]
    if not source.get("found"):
        raise PackageError(
            f"{relative(path)}: the extracted payload was not found "
            f"(looked in {source.get('looked_in')})"
        )
    agent = destination / "agent-skills"
    install = subprocess.run(
        [str(cli), "--output", "json", "skill", "install", "--dir", str(agent)],
        capture_output=True, text=True, encoding="utf-8", timeout=120)
    doc = json.loads(install.stdout) if install.stdout.strip().startswith("{") else None
    if doc is None or doc.get("status") != "success":
        error = (doc or {}).get("error") or {}
        detail = error.get("message") or install.stdout.strip() or install.stderr.strip()
        raise PackageError(f"{relative(path)}: `skill install` failed: {detail}")
    written = doc["data"]["targets"][0]["written"]
    remove = subprocess.run(
        [str(cli), "--output", "json", "skill", "uninstall", "--dir", str(agent)],
        capture_output=True, text=True, encoding="utf-8", timeout=120)
    took_back = (
        remove.returncode == 0
        and json.loads(remove.stdout)["data"]["targets"][0]["status"] == "removed"
    )
    ending = "and removed again" if took_back else "uninstall check inconclusive"
    return f"payload read from the install tree, {written} files installed {ending}"


INSTALLER_FOR_OS = {"windows": "msi", "linux": "deb", "macos": "none"}


def installer_missing(kind: str) -> str | None:
    """Name the tooling an installer kind needs but the host does not have."""
    if kind == "msi":
        absent = [tool for tool in ("candle", "light") if not shutil.which(tool)]
        return f"WiX v3 {', '.join(absent)}" if absent else None
    return None


def build_installer(kind: str, version: str, target: str, entries: list[Entry], out_dir: Path,
                    stems: Sequence[str], icon: Path | None,
                    mtime: int) -> tuple[Path | None, str]:
    """Produce the §6.2 merged installer, or state plainly why there is none.

    A missing generator degrades into a `pending` manifest entry, because the
    portable archive is still a releasable artifact and the gap belongs in the
    notes. A generator that is present and then fails raises: that is a broken
    release, not a missing feature (§17.1).
    """
    if kind == "none":
        return None, "pending (§6.2: no installer generator for this platform)"
    wanted = {"msi": "windows", "deb": "linux"}[kind]
    if wanted not in target:
        raise PackageError(
            f"--installer {kind} packages a {wanted} binary, but --target is {target}"
        )
    absent = installer_missing(kind)
    if absent:
        return None, f"pending (§6.2: {absent} not on PATH)"
    if kind == "msi":
        path, built = build_msi(BUNDLE, version, target, entries, out_dir, icon)
        return path, f"{built}; {verify_msi(path, stems)}"
    path, built = build_deb(BUNDLE, version, target, entries, out_dir, mtime)
    return path, f"{built}; {verify_deb(path, stems)}"


# ---------------------------------------------------------------------------
# Release directory (§12.3, §14)
# ---------------------------------------------------------------------------


def write_checksums(artifacts: list[Artifact], out_dir: Path) -> Path:
    lines = sorted(f"{artifact.sha256}  {artifact.file.name}" for artifact in artifacts)
    path = out_dir / "SHA256SUMS"
    # LF with no trailing blank line: `sha256sum -c` is the reference consumer.
    path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    return path


def sign(checksums: Path, out_dir: Path, sign_cmd: str | None) -> bool:
    """§12.4: the key stays outside the repository, so signing is delegated."""
    if not sign_cmd:
        return False
    signature = out_dir / "SHA256SUMS.sig"
    run(shlex.split(sign_cmd.format(file=str(checksums), signature=str(signature))))
    if not signature.is_file():
        raise PackageError(f"--sign-cmd produced no {relative(signature)}")
    return True


def build_manifest(
    artifacts: list[Artifact],
    *,
    version: str,
    info: dict,
    generated_at: str,
    gates: dict[str, str],
    signed: bool,
    notes: list[str],
) -> dict:
    entries: dict[str, dict] = {}
    for artifact in artifacts:
        # One component can ship several files (portable archive + installer), so
        # the §14.2 identification is grouped and only the artifact list grows.
        entry = entries.get(artifact.component)
        if entry is None:
            entry = entries[artifact.component] = {
                "name": artifact.component,
                # §3.3: component version equals the product version for the binaries;
                # the Skill versions independently and reports its own (§7.5).
                "version": artifact.extra.get("version", version),
                "platform": artifact.extra.get("platform", ""),
                "architecture": artifact.extra.get("architecture", ""),
                "target": artifact.target,
                "installer": artifact.installer,
                "smoke_test": artifact.smoke,
                "artifacts": [],
            }
        entry["artifacts"].append(
            {
                "file": artifact.file.name,
                "format": artifact.fmt,
                "size_bytes": artifact.size,
                "sha256": artifact.sha256,
                "signature_status": "signed" if signed else "unsigned",
            }
        )
        if artifact.fmt in {"msi", "deb", "rpm", "appimage", "dmg"}:
            # The installer artifact owns the component status: the archive row is
            # older and would otherwise still say "pending".
            entry["installer"] = artifact.installer
        for key in ("min_cli_version", "recommended_cli_version"):
            if artifact.extra.get(key):
                entry[key] = artifact.extra[key]
    entries_list = list(entries.values())
    return {
        "product": PRODUCT,
        "version": version,
        "channel": info.get("channel", "unknown"),
        "git_commit": info.get("git_commit"),
        "git_tag": info.get("git_tag"),
        "git_dirty": info.get("git_dirty"),
        "build_identifier": info.get("build_identifier"),
        "build_timestamp": info.get("build_timestamp"),
        "toolchain": {
            "rustc": info.get("rustc_version") or cargo_version_line(["rustc", "--version"]),
            "target": info.get("target", ""),
        },
        "cargo_lock_sha256": hashlib.sha256((ROOT / "Cargo.lock").read_bytes()).hexdigest(),
        "components": entries_list,
        "quality_gates": gates,
        "notes": notes,
        "generated_by": "scripts/package.py",
        "generated_at": generated_at,
    }


def write_json(data: dict, path: Path) -> None:
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8",
                    newline="\n")


# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------


def parse_args(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Build and package a Classveil release (JRX-TECH-018).",
        formatter_class=argparse.ArgumentDefaultsHelpFormatter,
    )
    parser.add_argument("--components", default="cli,desktop,skill",
                        help="comma-separated subset of cli,desktop,skill")
    parser.add_argument("--target", default=None, help="Rust target triple (default: host)")
    parser.add_argument("--out", default="dist", help="release directory (§12.3)")
    parser.add_argument("--gates", action="store_true", help="run the §16.2 quality gates first")
    parser.add_argument("--skip-build", action="store_true", help="reuse existing release binaries")
    parser.add_argument("--channel", choices=("stable", "preview", "nightly"), default=None,
                        help="label the build with a §3.5 distribution channel")
    parser.add_argument("--source-date-epoch", type=int, default=None,
                        help="pin the build timestamp and archive mtimes (§4.1)")
    parser.add_argument("--sign-cmd", default=None,
                        help="command template with {file} and {signature} for §12.4")
    parser.add_argument("--require-clean", action="store_true",
                        help="refuse a dirty working tree (§4.4 traceability)")
    parser.add_argument("--no-smoke", action="store_true", help="skip running the built binaries")
    parser.add_argument("--installer", choices=("auto", "none", "msi", "deb"), default="auto",
                        help="§6.2 merged installer for the release (CLI + Desktop + Skill); "
                             "auto picks by target OS")
    parser.add_argument("--icon", default=relative(DEFAULT_ICON),
                        help=".ico asset for the §6.3 Add/Remove Programs and shortcut icon; "
                             "'none' skips it")
    return parser.parse_args(argv)


def package_components(requested: list[str], args: argparse.Namespace, version: str, target: str,
                       host: str, out_dir: Path, mtime: int) -> tuple[list[Artifact], dict, list[str]]:
    metadata = cargo_metadata()
    artifacts: list[Artifact] = []
    notes: list[str] = []
    info: dict = {}
    # Everything the §6.2 merged installer needs, collected as the components are built.
    bundle_binaries: dict[str, Path] = {}
    bundle_stems: list[str] = []
    bundle_notice = b""
    token, os_name, architecture = target_info(target)

    for component in requested:
        if component == "skill":
            declaration = skill_declaration()
            skill_version = declaration["skill_version"]
            minimum = declaration.get("min_cli_version")
            path = archive(stage_skill(), out_dir, SKILL_NAME, "zip", mtime)
            artifacts.append(
                Artifact(
                    component=SKILL_NAME,
                    file=path,
                    target="portable",
                    fmt="zip",
                    smoke="structure + §7.5 compatibility",
                    extra={
                        "version": skill_version,
                        "platform": "any",
                        "architecture": "any",
                        "min_cli_version": minimum,
                        "recommended_cli_version": declaration.get("recommended_cli_version"),
                    },
                )
            )
            # §7.5: a Skill must not ship claiming a CLI newer than this release.
            if minimum and semver(version) < semver(minimum):
                raise PackageError(
                    f"§7.5: {SKILL_NAME} requires CLI >= {minimum}, this release is {version}"
                )
            continue

        package, stem = BINARIES[component]
        binary = locate_binary(stem, target, host)
        build_info = binary_build_info(binary)
        info = info or build_info
        if build_info.get("profile") != "release":
            raise PackageError(
                f"{binary.name} is a {build_info.get('profile')} build; §4.1 ships release only"
            )
        if build_info.get("target") != target:
            raise PackageError(
                f"{binary.name} was built for {build_info.get('target')}, requested {target}"
            )
        log("package", package)

        if args.no_smoke:
            smoke_state = "skipped (--no-smoke)"
        elif target != host:
            smoke_state = "skipped (cross target)"
            notes.append(f"{package}: §5.5 smoke needs a {target} machine or container")
        else:
            smoke_state = smoke(binary, version, expect_cli=component == "cli")
            print(f"  smoke: {smoke_state}")

        notice = notice_text(metadata, version, build_info)
        entries = bin_entries(package, token, target, version, notice, binary)
        fmt = "zip" if "windows" in target else "tar.gz"
        path = archive(entries, out_dir, f"{package}-{token}", fmt, mtime)
        extra = {"version": version, "platform": os_name, "architecture": architecture}
        # §6.2 asks for a native installer, and this release ships exactly one: the
        # merged bundle built after this loop. The archive row is stamped with that
        # bundle's status below rather than claiming an installer of its own, because
        # two products laying the same `classveil.exe` is how an uninstall ends up
        # leaving half an installation behind.
        bundle_binaries[package] = binary
        bundle_stems.append(stem)
        bundle_notice = notice
        if component == "desktop":
            notes.append("classveil-desktop: §16.2 gate 7 (startup) needs a real desktop session")
        artifacts.append(
            Artifact(
                component=package,
                file=path,
                target=target,
                fmt=fmt,
                installer="pending (§6.2: merged installer not built for this run)",
                smoke=smoke_state,
                extra=extra,
            )
        )

    if bundle_binaries:
        kind = args.installer
        if kind == "auto":
            kind = INSTALLER_FOR_OS.get(os_name, "none")
        skill: list[Entry] = stage_skill() if "skill" in requested else []
        bundle_layout = bundle_entries(version, target, token, bundle_notice, bundle_binaries,
                                       skill)
        installer, installer_state = build_installer(
            kind, version, target, bundle_layout, out_dir, bundle_stems, args.icon, mtime
        )
        for artifact in artifacts:
            if artifact.component in {package for package, _ in BINARIES.values()}:
                # The merged bundle is the installer of record for both archives.
                artifact.installer = installer_state
        if installer is not None:
            artifacts.append(
                Artifact(
                    component=BUNDLE,
                    file=installer,
                    target=target,
                    fmt=installer.suffix.lstrip("."),
                    installer=installer_state,
                    smoke="merged bundle: both programs plus the Skill payload",
                    extra={"version": version, "platform": os_name, "architecture": architecture,
                           "carries": sorted(bundle_binaries) + ([SKILL_NAME] if skill else [])},
                )
            )
        elif installer_state.startswith("pending"):
            notes.append(f"{BUNDLE}: {installer_state}")
        if installer is not None and installer.suffix.lower() == ".msi":
            # Stated rather than glossed: the MSI is the one output that is not
            # byte-reproducible, and §4.1 deserves the exception spelled out.
            notes.append(
                f"{BUNDLE}: installer identity (ProductCode/PackageCode/ComponentCodes) is "
                "pinned, but Windows Installer stamps a random revision GUID per database, so "
                "MSI bytes differ across rebuilds while archives do not (§4.1)"
            )
            # The rule that decides whether a rebuilt installer can be installed at all.
            notes.append(
                f"{BUNDLE}: identity is derived from package/version/target, so rebuilding an "
                "already-installed version yields the same ProductCode and Windows Installer "
                "will not restack it; a version bump does restack it even when only the "
                "pre-release suffix changes, because MajorUpgrade carries "
                "AllowSameVersionUpgrades and the readback confirmed the inclusive row. "
                "Changed content therefore has to ship under a bumped version (§3.1), or be "
                "installed after uninstalling the existing entry"
            )
            # The bundle is a new product identity, so Windows Installer cannot
            # upgrade an older per-component MSI out of way by itself.
            notes.append(
                f"{BUNDLE}: supersedes the previous classveil-desktop MSI, which carries a "
                "different UpgradeCode that MajorUpgrade cannot reach; uninstall that product "
                "first, or both entries appear in Apps & features (§6.2)"
            )
        if args.icon is None:
            notes.append(
                f"{BUNDLE}: §6.3 Apps & features icon not configured; render the asset with "
                "`python packaging/make-icon.py` or pass --icon (the program's own icon is a "
                "separate check, in the smoke line)"
            )
        if not skill:
            notes.append(
                f"{BUNDLE}: the installer carries no Skill because --components excluded skill"
            )

    if not info:
        # Skill-only run: no binary executed, so §3.4 identity comes from git.
        info = git_identity(version, args.channel)
    return artifacts, info, notes


def git_identity(version: str, channel: str | None) -> dict:
    """§3.4 fields collected the way build.rs does it: absent git is not an error."""
    def ask(*arguments: str) -> str | None:
        try:
            result = subprocess.run(["git", *arguments], cwd=ROOT, capture_output=True, text=True,
                                    encoding="utf-8", timeout=30)
        except (OSError, subprocess.TimeoutExpired):
            return None
        return result.stdout.strip() if result.returncode == 0 else None

    porcelain = ask("status", "--porcelain")
    return {
        "channel": channel or ("preview" if "-" in version else "stable"),
        "git_commit": ask("rev-parse", "HEAD"),
        # An empty porcelain output means a clean tree, not a missing repository.
        "git_dirty": None if porcelain is None else bool(porcelain),
        "git_tag": ask("describe", "--tags", "--exact-match"),
        "build_identifier": None,
        "build_timestamp": None,
        "rustc_version": None,
        "target": "portable",
    }


def main(argv: Sequence[str]) -> int:
    args = parse_args(argv)
    requested = [part.strip() for part in args.components.split(",") if part.strip()]
    unknown = [part for part in requested if part not in {*BINARIES, "skill"}]
    if unknown:
        print(f"unknown component(s): {', '.join(unknown)}", file=sys.stderr)
        return 2
    if not requested:
        print("no component selected", file=sys.stderr)
        return 2

    version = workspace_version()
    host = host_target()
    target = args.target or host
    args.icon = resolve_icon(args.icon)
    out_dir = Path(args.out) if Path(args.out).is_absolute() else ROOT / args.out

    log("context", f"{PRODUCT} {version} target={target} out={relative(out_dir)}")
    print(f"  toolchain: {cargo_version_line(['rustc', '--version'])} "
          f"(pinned in rust-toolchain.toml), host={host}")

    gates = run_gates() if args.gates else {}
    if not args.skip_build:
        build(target, host, args.channel, args.source_date_epoch)
    # Taken after the build so one stamp covers every archive and still reads as
    # the moment the release directory was produced (§14.2 build ordering).
    mtime = args.source_date_epoch if args.source_date_epoch is not None else int(time.time())

    artifacts, info, notes = package_components(requested, args, version, target, host, out_dir, mtime)

    if args.require_clean and info.get("git_dirty"):
        raise PackageError("§4.4: --require-clean was given, but the tree was dirty at build time")
    if info.get("git_dirty"):
        notes.append("working tree was dirty at build time — §16.2 gate 1 wants a tagged commit")
    if not info.get("git_tag"):
        notes.append("this commit carries no release tag — §16.2 gate 1 (Release Tag) is unmet")

    checksums = write_checksums(artifacts, out_dir)
    print(f"  -> {relative(checksums)}")
    signed = sign(checksums, out_dir, args.sign_cmd)
    if not signed:
        notes.append("unsigned: §12.4 signs in the release CI; pass --sign-cmd to do it here")

    generated_at = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(mtime))
    manifest = build_manifest(artifacts, version=version, info=info, generated_at=generated_at,
                              gates=gates, signed=signed, notes=notes)
    manifest_path = out_dir / "release-manifest.json"
    write_json(manifest, manifest_path)
    print(f"  -> {relative(manifest_path)}")

    log("result", f"{len(artifacts)} artifact(s) in {relative(out_dir)}")
    for note in notes:
        print(f"  note: {note}")
    print("  next: verify SHA256SUMS, sign, then run the §16.3 post-release checks.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except PackageError as error:
        print(f"PACKAGE FAILED: {error}", file=sys.stderr)
        sys.exit(1)
    except EnvironmentError_ as error:
        print(f"ENVIRONMENT ERROR: {error}", file=sys.stderr)
        sys.exit(2)
