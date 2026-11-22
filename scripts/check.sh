#!/usr/bin/env bash
# Classveil local quality gate (WF-007).
# Mirrors the CI quality + architecture jobs so local and CI checks agree.
set -euo pipefail

cd "$(dirname "$0")/.."

echo "== toolchain =="
rustup show active-toolchain
rustc --version
cargo --version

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