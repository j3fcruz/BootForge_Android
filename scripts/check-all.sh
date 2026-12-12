#!/usr/bin/env bash
# Everything that can run on a Linux host with Rust + JDK: format, lint, tests, JNI test,
# Windows adapter type-check, Kotlin logic tests and Android-stub type-check.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
for f in scripts/*.sh android/tools/*.sh; do bash -n "$f"; done
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
RUSTFLAGS="--cfg bf_typecheck_windows" cargo clippy -p bootforge-device --features windows-typecheck --target-dir target/wintc -- -D warnings
scripts/jni-test.sh
android/tools/kotlin-check.sh
android/tools/android-typecheck.sh
android/tools/check-ui-imports.sh
scripts/check-licenses.sh
if command -v gradle >/dev/null; then
  cargo build -p bootforge-ffi --release --locked --offline
  android/tools/test-gradle-wiring.sh
else
  echo "NOTE: gradle not found; skipped android/tools/test-gradle-wiring.sh"
fi
echo "ALL HOST CHECKS PASSED"
