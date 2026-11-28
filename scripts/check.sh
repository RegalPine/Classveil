#!/usr/bin/env bash
# Classveil local quality gate (WF-007).
# Mirrors the CI quality + architecture jobs so local and CI checks agree.
set -euo pipefail

cd "$(dirname "$0")/.."

echo "== toolchain =="
rustup show active-toolchain
rustc --version
cargo --version

# gpui's build script embeds its Metal shaders by invoking `xcrun metal`, which has been
# a separate Xcode component since Xcode 16. Hosts without it -- typically ones whose
# `xcode-select -p` still points at the Command Line Tools -- cannot build the default
# path this script mirrors, so state the reason before cargo reports a bare
# build-script failure. The warning changes nothing: CI keeps exercising the shipped path.
if [ "$(uname -s)" = "Darwin" ] && ! xcrun -sdk macosx metal --version >/dev/null 2>&1; then
  echo "warning: no Metal toolchain on this host (xcrun -sdk macosx metal --version fails)."
  echo "         Install it: sudo xcode-select -s /Applications/Xcode.app &&"
  echo "                       xcodebuild -downloadComponent MetalToolchain"
  echo "         Or build the desktop alone through the escape hatch:"
  echo "         cargo <cmd> -p classveil-desktop --features runtime-shaders"
fi

echo "== format =="
cargo fmt --all -- --check

echo "== clippy =="
cargo clippy --workspace --all-targets -- -D warnings

echo "== check =="
cargo check --workspace --locked

echo "== test =="
cargo test --workspace --locked

echo "== doc tests =="
cargo test --workspace --doc --locked

echo "== doc build =="
cargo doc --workspace --no-deps --locked

echo "== architecture =="
python3 scripts/architecture-check.py

echo "ALL LOCAL QUALITY GATES PASSED"