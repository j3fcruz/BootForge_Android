#!/usr/bin/env bash
# Builds the Linux CLI in release mode, runs the checks that exist for it and writes a SHA-256.
#   scripts/build-linux.sh [--skip-tests]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
if [ "${1:-}" != "--skip-tests" ]; then
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  cargo test --workspace --locked
fi
cargo build --release --locked -p bootforge-cli
mkdir -p dist
cp target/release/bootforge dist/bootforge-linux-x86_64
( cd dist && sha256sum bootforge-linux-x86_64 | tee bootforge-linux-x86_64.sha256 )
