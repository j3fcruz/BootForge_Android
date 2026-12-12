#!/usr/bin/env bash
# Builds libbootforge_ffi.so for Android and places it where Gradle packages it
# (android/app/src/main/jniLibs/<abi>/).
#
#   ANDROID_NDK_HOME=/path/to/ndk scripts/build-android-native.sh [abi ...]
#
# With no arguments all three supported ABIs are built (arm64-v8a armeabi-v7a x86_64). A subset may
# be requested; ABI directories that were NOT built are removed from jniLibs so the APK can never
# claim an ABI it does not contain. Gradle derives its ABI filters from what is present here.
#
# Requirements: rustup with the Android targets installable, NDK r26 or newer.
# STATUS: executed by the developer on Windows (NDK 28.2.13676358); all three ABIs build and pass scripts/verify-native-libs.sh.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
fail() { echo "BLOCKED: $*" >&2; exit 2; }

[ -n "${ANDROID_NDK_HOME:-}" ] || fail "ANDROID_NDK_HOME is not set (point it at an NDK r26+ directory)"
[ -d "$ANDROID_NDK_HOME" ] || fail "ANDROID_NDK_HOME=$ANDROID_NDK_HOME does not exist"
command -v cargo >/dev/null || fail "cargo not found"
API="${ANDROID_API:-26}"
HOST_TAG="${NDK_HOST_TAG:-linux-x86_64}"
BIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$HOST_TAG/bin"
[ -d "$BIN" ] || fail "NDK toolchain not found at $BIN (set NDK_HOST_TAG for non-Linux hosts, e.g. darwin-x86_64)"

declare -A TRIPLE=( [arm64-v8a]=aarch64-linux-android [armeabi-v7a]=armv7-linux-androideabi [x86_64]=x86_64-linux-android )
declare -A CLANG=( [arm64-v8a]=aarch64-linux-android$API-clang [armeabi-v7a]=armv7a-linux-androideabi$API-clang [x86_64]=x86_64-linux-android$API-clang )
ABIS=("$@"); [ ${#ABIS[@]} -gt 0 ] || ABIS=(arm64-v8a armeabi-v7a x86_64)
for a in "${ABIS[@]}"; do [ -n "${TRIPLE[$a]:-}" ] || fail "unknown ABI '$a' (supported: ${!TRIPLE[*]})"; done

if command -v rustup >/dev/null; then
  for a in "${ABIS[@]}"; do rustup target add "${TRIPLE[$a]}" || fail "cannot install Rust target ${TRIPLE[$a]}"; done
fi

JNI="$ROOT/android/app/src/main/jniLibs"
mkdir -p "$JNI"
# Remove anything that is not being (re)built so stale libraries cannot be packaged.
for d in "$JNI"/*/; do [ -d "$d" ] || continue; rm -rf "$d"; done

for a in "${ABIS[@]}"; do
  t="${TRIPLE[$a]}"
  # On a Windows NDK the compiler wrappers are .cmd files; the extensionless names are Unix shell scripts.
  LINKER="$BIN/${CLANG[$a]}"
  if [ -f "$LINKER.cmd" ]; then LINKER="$LINKER.cmd"; fi
  [ -f "$LINKER" ] || fail "linker $LINKER not found (NDK too old for API $API?)"
  up="$(echo "$t" | tr 'a-z-' 'A-Z_')"
  export "CARGO_TARGET_${up}_LINKER=$LINKER"
  # Android 15+ devices may use 16 KiB pages: align LOAD segments accordingly.
  export "CARGO_TARGET_${up}_RUSTFLAGS=-C link-arg=-Wl,-z,max-page-size=16384"
  (cd "$ROOT" && cargo build --release --locked -p bootforge-ffi --target "$t")
  mkdir -p "$JNI/$a"
  cp "$ROOT/target/$t/release/libbootforge_ffi.so" "$JNI/$a/"
  echo "built $a"
done
"$ROOT/scripts/verify-native-libs.sh" --require "$(IFS=,; echo "${ABIS[*]}")" "$JNI"
