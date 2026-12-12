#!/usr/bin/env bash
# Exercises the real JNI boundary: builds the cdylib and drives it from a JVM with a Java-side
# USB Bulk-Only target (crates/bootforge-ffi/jvm-test).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build -p bootforge-ffi
T=crates/bootforge-ffi/jvm-test
OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
javac -d "$OUT" $T/com/patronhubdevs/bootforge/*.java
java -Djava.library.path=target/debug --add-opens java.base/java.io=ALL-UNNAMED -cp "$OUT" com.patronhubdevs.bootforge.JniTest
