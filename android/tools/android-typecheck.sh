#!/usr/bin/env bash
# Type-checks the Android-specific Kotlin (USB host adapter, operation repository, foreground
# service) against HAND-WRITTEN stubs of the Android API. It catches typos and type errors in
# this code, but it is NOT a substitute for compiling against the real Android SDK, and the
# Compose UI / ViewModel are not covered.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
GRADLE_LIB="${GRADLE_LIB:-$(dirname "$(readlink -f "$(command -v gradle)")")/../lib}"
K="$GRADLE_LIB"; OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
rm -rf "$OUT"; mkdir -p "$OUT/stubs" "$OUT/classes"
KCP="$K/kotlin-compiler-embeddable-2.0.21.jar:$K/kotlin-stdlib-2.0.21.jar:$K/kotlin-script-runtime-2.0.21.jar:$K/kotlin-reflect-2.0.21.jar:$K/trove4j-1.0.20200330.jar:$K/kotlinx-coroutines-core-jvm-1.6.4.jar:$K/annotations-24.0.1.jar"
javac -d "$OUT/stubs" $(find "$HERE/stubs" -name '*.java')
SRC="$HERE/../app/src/main/kotlin/com/patronhubdevs/bootforge"
java -cp "$KCP" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -no-reflect -Werror \
  -cp "$K/kotlin-stdlib-2.0.21.jar:$K/kotlinx-coroutines-core-jvm-1.6.4.jar:$OUT/stubs" -jvm-target 17 -d "$OUT/classes" \
  "$SRC/UsbTransport.kt" "$SRC/UsbIo.kt" "$SRC/BotUsbTransport.kt" "$SRC/Models.kt" "$SRC/NativeBridge.kt" \
  "$SRC/AndroidUsbIo.kt" "$SRC/UsbHost.kt" "$SRC/AndroidOperationStore.kt" "$SRC/OperationRepository.kt" "$SRC/WriteService.kt" "$SRC/ServiceRules.kt" "$SRC/CapacityRules.kt"
echo "android-specific Kotlin type-check passed (against stubs)"
