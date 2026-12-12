#!/usr/bin/env bash
# Versioned zip of the Android project: BootForge-android-project-<versionName>-build<versionCode>.zip
#   scripts/package-android.sh [android_dir] [out_dir]
# Refuses to package if Changelog.kt has no entry for versionName (the About screen would show none).
# Excludes caches, local.properties, keystores and native libraries (they must be rebuilt per version).
# Includes gradlew / gradle/wrapper when the project has them.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$(cd "${1:-$ROOT/android}" && pwd)"
OUT="${2:-$ROOT/dist}"
G="$SRC/app/build.gradle.kts"
[ -f "$G" ] || { echo "BLOCKED: $G not found" >&2; exit 2; }
VN="$(sed -n 's/.*versionName *= *"\([^"]*\)".*/\1/p' "$G" | head -1)"
VC="$(sed -n 's/.*versionCode *= *\([0-9][0-9]*\).*/\1/p' "$G" | head -1)"
[ -n "$VN" ] && [ -n "$VC" ] || { echo "BLOCKED: cannot read versionName/versionCode from $G" >&2; exit 2; }
grep -q "versionName = \"$VN\"" "$SRC/app/src/main/kotlin/com/patronhubdevs/bootforge/Changelog.kt" || {
  echo "BLOCKED: Changelog.kt has no release notes for version $VN. Add them before packaging." >&2; exit 2; }
NAME="BootForge-android-project-$VN-build$VC"
mkdir -p "$OUT"; OUT="$(cd "$OUT" && pwd)"
rm -f "$OUT/$NAME.zip" "$OUT/$NAME.zip.sha256"
TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
mkdir "$TMP/android"
tar -C "$SRC" --exclude='./.gradle' --exclude='./.kotlin' --exclude='./local.properties' --exclude='./keystore.properties' \
    --exclude='*.jks' --exclude='*.keystore' --exclude='*/build' --exclude='./build' --exclude='*/jniLibs' --exclude='*.apk' \
    -cf - . | tar -C "$TMP/android" -xf -
# Licence files travel with the project even though they live at the repository root.
for f in LICENSE THIRD-PARTY-NOTICES.txt; do [ -f "$ROOT/$f" ] && cp "$ROOT/$f" "$TMP/android/$f"; done
( cd "$TMP" && python3 - "$OUT/$NAME.zip" <<'PY'
import os, sys, zipfile
z = zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED)
for d, _, fs in sorted(os.walk("android")):
    for f in sorted(fs):
        p = os.path.join(d, f); i = zipfile.ZipInfo.from_file(p, p)
        i.compress_type = zipfile.ZIP_DEFLATED
        z.writestr(i, open(p, "rb").read())
z.close()
PY
)
( cd "$OUT" && sha256sum "$NAME.zip" | tee "$NAME.zip.sha256" )
