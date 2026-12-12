#!/usr/bin/env bash
# End-to-end Android build with every check this repository defines.
#
#   scripts/build-android.sh [--release] [--abis arm64-v8a,x86_64] [--skip-native]
#
# Steps: prerequisites -> host checks -> native libraries -> verify them -> unit tests -> lint ->
# debug APK (and release APK with --release) -> APK integrity info in dist/android/.
# If a prerequisite is missing the script stops with "BLOCKED:" and exit status 2; it never
# pretends a step ran.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
RELEASE=0; SKIP_NATIVE=0; ABIS=""
while [ $# -gt 0 ]; do
  case "$1" in
    --release) RELEASE=1 ;;
    --skip-native) SKIP_NATIVE=1 ;;
    --abis) ABIS="${2:?--abis needs a list}"; shift ;;
    *) echo "unknown argument: $1" >&2; exit 64 ;;
  esac; shift
done
blocked=()
need() { command -v "$1" >/dev/null 2>&1 || blocked+=("$1 not found: $2"); }
need cargo "install Rust (rustup)"
need java "install JDK 17 or newer"
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
[ -n "$SDK" ] && [ -d "$SDK" ] || blocked+=("ANDROID_HOME / ANDROID_SDK_ROOT is not set to an Android SDK (API 35 platform + build-tools)")
if [ "$SKIP_NATIVE" -eq 0 ]; then
  [ -n "${ANDROID_NDK_HOME:-}" ] && [ -d "${ANDROID_NDK_HOME:-/nonexistent}" ] || blocked+=("ANDROID_NDK_HOME is not set to an NDK (r26+) directory")
fi
if [ -x android/gradlew ]; then GRADLE=(./gradlew); elif command -v gradle >/dev/null; then GRADLE=(gradle)
else blocked+=("no Gradle: run 'gradle wrapper --gradle-version 8.9' in android/ (the wrapper is not committed) or install Gradle 8.9+"); fi
if [ ${#blocked[@]} -gt 0 ]; then
  printf 'BLOCKED: %s\n' "${blocked[@]}" >&2
  exit 2
fi

echo "== host checks"; scripts/check-all.sh
if [ "$SKIP_NATIVE" -eq 0 ]; then
  echo "== native libraries"
  # shellcheck disable=SC2086
  scripts/build-android-native.sh ${ABIS//,/ }
fi
scripts/verify-native-libs.sh
cd android
echo "== unit tests"; "${GRADLE[@]}" --no-daemon :app:testDebugUnitTest
echo "== lint";       "${GRADLE[@]}" --no-daemon :app:lintDebug
echo "== debug APK";  "${GRADLE[@]}" --no-daemon :app:assembleDebug
OUT="$ROOT/dist/android"; mkdir -p "$OUT"
cp app/build/outputs/apk/debug/*.apk "$OUT/"
if [ "$RELEASE" -eq 1 ]; then
  echo "== release APK"; "${GRADLE[@]}" --no-daemon :app:assembleRelease
  cp app/build/outputs/apk/release/*.apk "$OUT/"
fi
for apk in "$OUT"/*.apk; do "$ROOT/scripts/apk-info.sh" "$apk" >/dev/null; echo "info: $apk.info.json"; done
