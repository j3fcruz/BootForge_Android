#!/usr/bin/env bash
# Verifies the native libraries Gradle will package: every ABI directory under
# android/app/src/main/jniLibs must hold libbootforge_ffi.so, be an ELF for that ABI's CPU,
# and export every JNI entry point the Kotlin NativeBridge declares.
#
#   scripts/verify-native-libs.sh [--require abi1,abi2,...] [JNILIBS_DIR]
#
# Exit status: 0 = all present libraries are valid (and all --require'd ABIs exist),
#              1 = a library is invalid or a required ABI is missing.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REQUIRE=""
if [ "${1:-}" = "--require" ]; then REQUIRE="${2:?--require needs a comma-separated ABI list}"; shift 2; fi
DIR="${1:-$ROOT/android/app/src/main/jniLibs}"
LIB=libbootforge_ffi.so
SYMBOLS="$(grep -o 'Java_com_patronhubdevs_bootforge_NativeBridge_[A-Za-z]*' "$ROOT/crates/bootforge-ffi/src/jni_glue.rs" | sort -u)"
[ -n "$SYMBOLS" ] || { echo "cannot determine the expected JNI symbols" >&2; exit 1; }
# readelf: system one, else the NDK's llvm-readelf (Git Bash on Windows has none).
READELF="${READELF:-$(command -v readelf || true)}"
if [ -z "$READELF" ] && [ -n "${ANDROID_NDK_HOME:-}" ]; then
  READELF="$(ls "$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin/llvm-readelf* 2>/dev/null | head -1 || true)"
fi
if [ -z "$READELF" ]; then
  echo "FAIL  no readelf available: install binutils or set ANDROID_NDK_HOME so llvm-readelf can be used" >&2
  exit 1
fi
machine_for() {
  case "$1" in
    arm64-v8a) echo "AArch64" ;;
    armeabi-v7a) echo "ARM" ;;
    x86_64) echo "Advanced Micro Devices X86-64" ;;
    x86) echo "Intel 80386" ;;
    *) echo "" ;;
  esac
}
status=0; found=""
for abi_dir in "$DIR"/*/; do
  [ -d "$abi_dir" ] || continue
  abi="$(basename "$abi_dir")"
  so="$abi_dir$LIB"
  want="$(machine_for "$abi")"
  if [ -z "$want" ]; then echo "FAIL  $abi: unknown ABI directory"; status=1; continue; fi
  if [ ! -f "$so" ]; then echo "FAIL  $abi: $LIB missing"; status=1; continue; fi
  got="$("$READELF" -h "$so" 2>/dev/null | sed -n 's/^ *Machine: *//p' || true)"
  if [ "$got" != "$want" ]; then echo "FAIL  $abi: ELF machine is '$got', expected '$want'"; status=1; continue; fi
  exports="$("$READELF" --dyn-syms -W "$so" 2>/dev/null | awk '$7 != "UND" {print $8}' || true)"
  missing=""
  for s in $SYMBOLS; do echo "$exports" | grep -qx "$s" || missing="$missing $s"; done
  if [ -n "$missing" ]; then echo "FAIL  $abi: missing JNI exports:$missing"; status=1; continue; fi
  echo "OK    $abi: $(sha256sum "$so" | cut -d' ' -f1)  $(stat -c %s "$so") bytes"
  found="$found $abi"
done
if [ -n "$REQUIRE" ]; then
  IFS=',' read -ra want_abis <<< "$REQUIRE"
  for a in "${want_abis[@]}"; do
    case " $found " in *" $a "*) ;; *) echo "FAIL  required ABI $a is not present"; status=1 ;; esac
  done
fi
[ -n "$found" ] || { echo "FAIL  no native library found under $DIR"; status=1; }
exit $status
