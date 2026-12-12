#!/usr/bin/env bash
# Source archive without any generated output, native libraries, signing material or caches.
#   scripts/package-source.sh [version]
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VER="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)}"
NAME="PatronHubDevs-BootForge-source-$VER"
mkdir -p "$ROOT/dist"
tar -C "$ROOT/.." --transform "s#^$(basename "$ROOT")#$NAME#" -czf "$ROOT/dist/$NAME.tar.gz" \
  --exclude='*/target' --exclude='*/dist' --exclude='*/.gradle' --exclude='*/build' --exclude='*/build-check*' \
  --exclude='*/jniLibs' --exclude='*.class' --exclude='*.so' --exclude='*.apk' --exclude='*.jks' \
  --exclude='*.keystore' --exclude='keystore.properties' --exclude='local.properties' --exclude='*/jvm-test/out' \
  "$(basename "$ROOT")"
( cd "$ROOT/dist" && sha256sum "$NAME.tar.gz" | tee "$NAME.tar.gz.sha256" )
