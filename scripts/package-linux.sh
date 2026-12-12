#!/usr/bin/env bash
# Builds the Linux x86_64 CLI in release mode and packs a portable tarball with checksums.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
cargo build --release --locked -p bootforge-cli
VER="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')"
NAME="patronhubdevs-bootforge-$VER-linux-x86_64"
rm -rf "dist/$NAME" && mkdir -p "dist/$NAME"
cp target/release/bootforge "dist/$NAME/"
cp README.md LICENSE-NOTICE.md "dist/$NAME/" 2>/dev/null || cp README.md "dist/$NAME/"
tar -C dist --sort=name --mtime='UTC 1970-01-01' --owner=0 --group=0 --numeric-owner -czf "dist/$NAME.tar.gz" "$NAME"
(cd dist && sha256sum "$NAME.tar.gz" "$NAME/bootforge" | tee "$NAME.sha256")
