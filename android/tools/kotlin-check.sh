#!/usr/bin/env bash
# Compiles and runs the pure-Kotlin Android logic (USB transport, JSON models) and its
# JUnit tests on a plain JVM using the Kotlin compiler bundled with Gradle.
# This does NOT exercise the Android SDK, Compose, or the foreground service.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
GRADLE_LIB="${GRADLE_LIB:-$(dirname "$(readlink -f "$(command -v gradle)")")/../lib}"
OUT="$(mktemp -d)"; trap 'rm -rf "$OUT"' EXIT
rm -rf "$OUT"; mkdir -p "$OUT/stubs" "$OUT/classes"
K="$GRADLE_LIB"
KCP="$K/kotlin-compiler-embeddable-2.0.21.jar:$K/kotlin-stdlib-2.0.21.jar:$K/kotlin-script-runtime-2.0.21.jar:$K/kotlin-reflect-2.0.21.jar:$K/trove4j-1.0.20200330.jar:$K/kotlinx-coroutines-core-jvm-1.6.4.jar:$K/annotations-24.0.1.jar"
JUNIT="$K/junit-4.13.2.jar:$(ls "$K"/hamcrest-core-*.jar | head -1)"
javac -d "$OUT/stubs" $(find "$HERE/stubs" -name '*.java')
SRC="$HERE/../app/src/main/kotlin/com/patronhubdevs/bootforge"
java -cp "$KCP" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -no-reflect \
  -cp "$K/kotlin-stdlib-2.0.21.jar:$K/kotlinx-coroutines-core-jvm-1.6.4.jar:$OUT/stubs:$JUNIT" -jvm-target 17 -d "$OUT/classes" \
  "$SRC/UsbTransport.kt" "$SRC/UsbIo.kt" "$SRC/BotUsbTransport.kt" "$SRC/Models.kt" "$SRC/NativeBridge.kt" "$SRC/OperationRepository.kt" "$SRC/Presentation.kt" "$SRC/Changelog.kt" "$SRC/About.kt" "$SRC/ServiceRules.kt" "$SRC/DesignTokens.kt" "$SRC/CapacityRules.kt" "$SRC/Checksums.kt" "$SRC/SpeedTest.kt" "$SRC/Tools.kt" "$SRC/Screen.kt" "$SRC/Navigation.kt" "$SRC/DashboardModel.kt" "$SRC/OpenSourceLicenses.kt" "$SRC/BatteryRules.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/BotUsbTransportTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/OperationRepositoryTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/PresentationTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/AboutTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/ServiceRulesTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/DesignTokensTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/CapacityRulesTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/ChecksumsTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/SpeedTestTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/ToolsTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/NavigationTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/DashboardModelTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/OpenSourceLicensesTest.kt" \
  "$HERE/../app/src/test/kotlin/com/patronhubdevs/bootforge/BatteryRulesTest.kt"
java -cp "$OUT/classes:$OUT/stubs:$K/kotlin-stdlib-2.0.21.jar:$K/kotlinx-coroutines-core-jvm-1.6.4.jar:$JUNIT" org.junit.runner.JUnitCore \
  com.patronhubdevs.bootforge.BotUsbTransportTest com.patronhubdevs.bootforge.OperationRepositoryTest com.patronhubdevs.bootforge.PresentationTest com.patronhubdevs.bootforge.AboutTest com.patronhubdevs.bootforge.ServiceRulesTest com.patronhubdevs.bootforge.DesignTokensTest com.patronhubdevs.bootforge.CapacityRulesTest com.patronhubdevs.bootforge.ChecksumsTest com.patronhubdevs.bootforge.SpeedTestTest com.patronhubdevs.bootforge.ToolsTest com.patronhubdevs.bootforge.NavigationTest com.patronhubdevs.bootforge.DashboardModelTest com.patronhubdevs.bootforge.OpenSourceLicensesTest com.patronhubdevs.bootforge.BatteryRulesTest
