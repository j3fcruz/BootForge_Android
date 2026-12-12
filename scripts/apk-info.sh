#!/usr/bin/env bash
# Prints (and writes next to the APK as <apk>.info.json) integrity information for an APK:
# SHA-256, application id, version, build timestamp (file mtime, UTC), signing-certificate
# SHA-256, and the native-ABI inventory read from the archive itself.
#
#   scripts/apk-info.sh path/to/app.apk
#
# Fields that need Android build-tools (aapt2 / apksigner, found via ANDROID_HOME or PATH) are
# reported as "unavailable" when those tools are missing, never guessed.
set -euo pipefail
APK="${1:?usage: apk-info.sh app.apk}"
[ -f "$APK" ] || { echo "no such file: $APK" >&2; exit 1; }
find_tool() {
  local name="$1" p
  p="$(command -v "$name" 2>/dev/null || true)"
  if [ -z "$p" ] && [ -n "${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}" ]; then
    p="$(ls -1 "${ANDROID_HOME:-$ANDROID_SDK_ROOT}"/build-tools/*/"$name" 2>/dev/null | sort -V | tail -1 || true)"
  fi
  echo "$p"
}
SHA="$(sha256sum "$APK" | cut -d' ' -f1)"
SIZE="$(stat -c %s "$APK")"
TS="$(date -u -d "@$(stat -c %Y "$APK")" +%Y-%m-%dT%H:%M:%SZ)"
APP_ID="unavailable"; VERSION_NAME="unavailable"; VERSION_CODE="unavailable"
AAPT2="$(find_tool aapt2)"
if [ -n "$AAPT2" ]; then
  B="$("$AAPT2" dump badging "$APK" 2>/dev/null | head -1 || true)"
  APP_ID="$(echo "$B" | sed -n "s/.*package: name='\([^']*\)'.*/\1/p")"
  VERSION_CODE="$(echo "$B" | sed -n "s/.*versionCode='\([^']*\)'.*/\1/p")"
  VERSION_NAME="$(echo "$B" | sed -n "s/.*versionName='\([^']*\)'.*/\1/p")"
fi
CERT="unavailable"; SIGNED="unavailable"
APKSIGNER="$(find_tool apksigner)"
if [ -n "$APKSIGNER" ]; then
  if OUT="$("$APKSIGNER" verify --print-certs "$APK" 2>&1)"; then
    SIGNED="verified"
    CERT="$(echo "$OUT" | sed -n 's/^Signer #1 certificate SHA-256 digest: //p' | head -1)"
  else
    SIGNED="not signed or verification failed"; CERT="none"
  fi
fi
ABIS="$(unzip -Z1 "$APK" 'lib/*/*.so' 2>/dev/null | cut -d/ -f2 | sort -u | paste -sd, - || true)"
LIBS="$(unzip -Z1 "$APK" 'lib/*/*.so' 2>/dev/null | sort || true)"
jq -n --arg file "$(basename "$APK")" --arg sha "$SHA" --argjson size "$SIZE" --arg ts "$TS" \
  --arg id "$APP_ID" --arg vn "$VERSION_NAME" --arg vc "$VERSION_CODE" --arg cert "$CERT" --arg signed "$SIGNED" \
  --arg abis "$ABIS" --arg libs "$LIBS" \
  '{file:$file, sha256:$sha, size_bytes:$size, file_timestamp_utc:$ts, application_id:$id, version_name:$vn,
    version_code:$vc, signature:$signed, signing_certificate_sha256:$cert,
    abis:($abis|split(",")|map(select(length>0))), native_libraries:($libs|split("\n")|map(select(length>0)))}' \
  | tee "$APK.info.json"
