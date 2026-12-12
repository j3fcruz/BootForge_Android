#!/usr/bin/env bash
# Licence consistency checks (host only, offline once `cargo fetch --locked` has been run):
#  * LICENSE is the standard MIT text, 2026, PatronHubDevs IT Services, and equals the text shown in the app
#  * Cargo.toml declares SPDX "MIT"
#  * every external Rust crate in Cargo.lock declares only permissive licences from an allow-list
#  * THIRD-PARTY-NOTICES.txt and its Android copy are current
#  * the About screen no longer says "All rights reserved"
# It cannot check the Android (Maven) libraries: those need a Gradle licence report on a networked machine.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"; cd "$ROOT"
python3 - <<'PY'
import glob, os, re, sys
bad = []
lic = open("LICENSE").read()
if not lic.startswith("MIT License\n\nCopyright (c) 2026 PatronHubDevs IT Services\n\nPermission is hereby granted, free of charge"):
    bad.append("LICENSE is not the MIT text with the required copyright line")
kt = open("android/app/src/main/kotlin/com/patronhubdevs/bootforge/OpenSourceLicenses.kt").read()
m = re.search(r'MIT_TEXT: String = """(.*?)"""', kt, re.S)
text = m.group(1).replace("$COPYRIGHT_LINE", "Copyright (c) 2026 PatronHubDevs IT Services") if m else ""
if text != lic:
    bad.append("OpenSourceLicenses.MIT_TEXT differs from LICENSE")
if not re.search(r'^license\s*=\s*"MIT"', open("Cargo.toml").read(), re.M):
    bad.append('Cargo.toml does not declare license = "MIT"')
if "All rights reserved" in open("android/app/src/main/kotlin/com/patronhubdevs/bootforge/About.kt").read():
    bad.append("About.kt still says 'All rights reserved'")
allowed = {"MIT", "Apache-2.0", "Unlicense", "Unicode-3.0"}
reg = glob.glob(os.path.expanduser("~/.cargo/registry/src/*/"))
lock = open("Cargo.lock").read()
n = 0
for name, ver in re.findall(r'name = "([^"]+)"\nversion = "([^"]+)"\nsource = "[^"]+"', lock):
    d = next((f"{r}{name}-{ver}" for r in reg if os.path.isdir(f"{r}{name}-{ver}")), None)
    if d is None:
        bad.append(f"{name} {ver}: not in the cargo cache (run cargo fetch --locked)"); continue
    t = open(d + "/Cargo.toml", errors="ignore").read()
    l = re.search(r'^license\s*=\s*"([^"]+)"', t, re.M)
    if not l:
        bad.append(f"{name} {ver}: no SPDX licence declared"); continue
    ids = set(re.findall(r"[A-Za-z][A-Za-z0-9.\-]*", l.group(1))) - {"OR", "AND", "WITH"}
    if not ids <= allowed:
        bad.append(f"{name} {ver}: licence {l.group(1)} is not on the permissive allow-list")
    n += 1
if bad:
    print("LICENSE CHECK FAILED:"); [print("  " + b) for b in bad]; sys.exit(1)
print(f"licence check: OK (LICENSE, SPDX, {n} Rust crates permissive)")
PY
python3 scripts/generate-third-party-notices.py --check && echo "notices: up to date"
