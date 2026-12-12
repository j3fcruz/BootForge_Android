# wimlib evaluation (WIM splitting for Windows ISOs with files ≥ 4 GiB)

**Decision: BLOCKED in this environment; NOT implemented; no custom WIM parser was written.**

## Why wimlib
`sources/install.wim` is often larger than FAT32's 4 GiB−1 file limit. The established fix is splitting it into
`install.swm`, `install2.swm`, … Windows Setup understands split WIMs. WIM is a complex, partly proprietary-compression
format; reimplementing it would be a source of subtle corruption, so the requirement is to use wimlib.

## Candidate
* Crate `wimlib-sys` 0.3.1 (bundles wimlib 1.14.4). Crate licence: EUPL-1.2; wimlib itself: LGPL-3.0-or-later
  (earlier GPLv3 dual-licence notice — confirm the exact terms of the version you ship).
* It builds wimlib with autotools and generates bindings with bindgen; it needs **libxml2** headers (and a C
  toolchain for each target), plus libclang for bindgen. For Android this means cross-building libxml2 (and
  optionally ntfs-3g/fuse features off) with the NDK for every ABI.

## What was attempted here
Fetching/building libxml2 was not possible in the authoring sandbox: no package manager access, the GNOME download
host returned 403, and the GitHub tag archive was refused by the network allow-list. Alternate hosts were not tried.
No Android NDK/SDK is installed either.

## Licence consequences to decide before shipping
LGPL-3.0 linking: dynamic linking (or providing relinkable object files) and a notice; the EUPL-1.2 crate needs
compatibility review with the project's licence (MIT since 0.9.1; see LICENSE-NOTICE.md). Static linking into the
JNI `.so` on Android must satisfy LGPL relinking requirements.

## What the engine does today
A Windows ISO with any file ≥ 4 GiB−1 is **refused before any write**, with a message naming wimlib and the FAT32
limit. When it becomes available, the integration point is `bootforge-writer::extract::format_and_copy`: split the
single oversized file into parts with wimlib, then copy parts as ordinary files; the verification model (SHA-256 of
what was written) stays unchanged.

## Alternatives not chosen
NTFS + UEFI:NTFS (needs an NTFS formatter and a signed UEFI:NTFS boot chain; no complete chain exists here) and
dism/`wimlib-imagex` as external processes (not available on Android).
