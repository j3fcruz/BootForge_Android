#!/usr/bin/env bash
# Cross-builds the Windows x86_64 CLI (MinGW) and packs a portable zip with checksums.
# NOT RUN in the authoring environment (rustup target + mingw toolchain unavailable there).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
rustup target add x86_64-pc-windows-gnu
cargo build --release --locked -p bootforge-cli --target x86_64-pc-windows-gnu
VER="$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["packages"][0]["version"])')"
NAME="patronhubdevs-bootforge-$VER-windows-x86_64"
rm -rf "dist/$NAME" && mkdir -p "dist/$NAME"
cp target/x86_64-pc-windows-gnu/release/bootforge.exe "dist/$NAME/"
cp README.md "dist/$NAME/"
(cd dist && zip -qr "$NAME.zip" "$NAME" && sha256sum "$NAME.zip" | tee "$NAME.sha256")
