# Classveil local quality gate (WF-007), Windows PowerShell equivalent.
# Mirrors the CI quality + architecture jobs.
$ErrorActionPreference = "Stop"

Set-Location (Join-Path $PSScriptRoot "..")

Write-Host "== toolchain =="
rustup show active-toolchain
rustc --version
cargo --version

Write-Host "== format =="
cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== clippy =="
cargo clippy --workspace --all-targets -- -D warnings
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== check =="
cargo check --workspace --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== test =="
cargo test --workspace --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== doc tests =="
cargo test --workspace --doc --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== doc build =="
cargo doc --workspace --no-deps --locked
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "== architecture =="
python scripts/architecture-check.py
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "ALL LOCAL QUALITY GATES PASSED"