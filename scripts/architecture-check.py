#!/usr/bin/env python3
"""Classveil architecture boundary check (WF-002 / JRX-TECH-003).

Reads `cargo metadata --no-deps` and verifies that internal crate
dependencies follow the frozen dependency matrix. Development tool only;
never part of the product runtime.

Exit codes: 0 = PASS, 1 = FAIL, 2 = environment/metadata error.
"""

import json
import subprocess
import sys

# Frozen workspace members (JRX-TECH-002).
EXPECTED_MEMBERS = {
    "classveil-domain",
    "classveil-engine",
    "classveil-application",
    "classveil-infrastructure",
    "classveil-platform",
    "classveil-cli",
    "classveil-desktop",
}

# Allowed internal dependency edges (JRX-TECH-003 section 4.2).
# CLI/Desktop may depend on Infrastructure only for startup composition;
# code-level usage is restricted to the public bootstrap entry.
ALLOWED = {
    "classveil-domain": set(),
    "classveil-engine": set(),
    "classveil-platform": set(),
    "classveil-application": {"classveil-domain", "classveil-engine"},
    "classveil-infrastructure": {
        "classveil-application",
        "classveil-domain",
        "classveil-platform",
    },
    "classveil-cli": {"classveil-application", "classveil-infrastructure"},
    "classveil-desktop": {"classveil-application", "classveil-infrastructure"},
}


def load_metadata():
    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        print("ERROR: cargo metadata failed:", file=sys.stderr)
        print(result.stderr, file=sys.stderr)
        sys.exit(2)
    return json.loads(result.stdout)


def internal_edges(metadata):
    """Yield (source, target, kind) for every internal dependency edge."""
    for package in metadata["packages"]:
        source = package["name"]
        if source not in EXPECTED_MEMBERS:
            continue
        for dep in package["dependencies"]:
            target = dep["name"]
            if target in EXPECTED_MEMBERS:
                yield source, target, dep.get("kind") or "normal"


def find_cycle(edges):
    graph = {}
    for source, target, _kind in edges:
        graph.setdefault(source, set()).add(target)
    visiting, done = set(), set()

    def visit(node, path):
        if node in visiting:
            return path[path.index(node):] + [node]
        if node in done:
            return None
        visiting.add(node)
        for nxt in sorted(graph.get(node, ())):
            cycle = visit(nxt, path + [node])
            if cycle:
                return cycle
        visiting.discard(node)
        done.add(node)
        return None

    for node in sorted(graph):
        cycle = visit(node, [])
        if cycle:
            return cycle
    return None


def main():
    metadata = load_metadata()
    members = {
        p["name"]
        for p in metadata["packages"]
        if p["name"] in EXPECTED_MEMBERS
    }
    failures = []

    missing = EXPECTED_MEMBERS - members
    if missing:
        failures.append(f"missing workspace members: {sorted(missing)}")

    edges = list(internal_edges(metadata))
    for source, target, kind in edges:
        if target not in ALLOWED[source]:
            failures.append(
                f"forbidden dependency ({kind}): {source} -> {target}"
            )

    cycle = find_cycle(edges)
    if cycle:
        failures.append("dependency cycle: " + " -> ".join(cycle))

    print("Classveil architecture check (JRX-TECH-003 frozen matrix)")
    print(f"  members checked: {len(members)}/{len(EXPECTED_MEMBERS)}")
    print(f"  internal edges:  {len(edges)}")
    for source, target, kind in sorted(edges):
        status = "ok" if target in ALLOWED[source] else "FORBIDDEN"
        print(f"    {source} -> {target} [{kind}] {status}")

    if failures:
        print("RESULT: FAIL")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main())