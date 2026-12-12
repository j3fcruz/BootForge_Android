#!/usr/bin/env bash
# Guards against "Unresolved reference" in the Compose files, which the stub type-check cannot compile:
# every top-level function/class/object declared in the main package (non-ui) that a ui/ file uses must be imported there.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
SRC="$HERE/../app/src/main/kotlin/com/patronhubdevs/bootforge"
python3 - "$SRC" <<'PY'
import re, sys, glob, os
src = sys.argv[1]
decl = re.compile(r'^(?:private |internal )?(?:data |enum |sealed |abstract |open )*(?:fun|class|object|interface|val)\s+(?:<[^>]+>\s*)?(?:[A-Za-z0-9_.]+\.)?([A-Za-z_][A-Za-z0-9_]*)', re.M)
names = {}
for f in glob.glob(os.path.join(src, '*.kt')):
    text = open(f, encoding='utf-8').read()
    for m in decl.finditer(text):
        line = text[m.start():text.find('\n', m.start())]
        if line.startswith('private '):
            continue
        names[m.group(1)] = os.path.basename(f)
bad = []
for f in glob.glob(os.path.join(src, 'ui', '*.kt')):
    text = open(f, encoding='utf-8').read()
    body = re.sub(r'//[^\n]*|/\*.*?\*/', '', text, flags=re.S)
    imports = set(re.findall(r'^import\s+com\.patronhubdevs\.bootforge\.([A-Za-z0-9_.]+)', text, re.M))
    wildcard = 'com.patronhubdevs.bootforge.*' in text
    local = set(decl.findall(text))
    for n, origin in names.items():
        if n in local or n in imports or wildcard or len(n) < 4:
            continue
        if re.search(r'(?<![A-Za-z0-9_.])' + re.escape(n) + r'(?![A-Za-z0-9_])\s*[(<{.:,)]', body) and not re.search(r'"[^"\n]*\b' + re.escape(n) + r'\b[^"\n]*"', ''):
            bad.append(f"{os.path.basename(f)} uses {n} (from {origin}) without importing com.patronhubdevs.bootforge.{n}")
if bad:
    print("UI IMPORT CHECK FAILED:"); [print("  " + b) for b in sorted(set(bad))]; sys.exit(1)
print("ui import check: OK (%d main-package names, %d ui files)" % (len(names), len(glob.glob(os.path.join(src, 'ui', '*.kt')))))
PY
