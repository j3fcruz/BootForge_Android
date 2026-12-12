# Compatibility matrix (stages are tracked separately)

## Summary by media type (0.5.0)

Statuses: VERIFIED = shown by real output or a real device. IMPLEMENTED = code exists and passes synthetic-image tests.
NOT VERIFIED = no evidence. BLOCKED = cannot be done here, with the reason.

| Media type | Detection | Preparation | Write | Boot verified |
|---|---|---|---|---|
| Linux hybrid | VERIFIED for Linux Mint 22.3 (device); IMPLEMENTED for others | n/a (raw) | VERIFIED for Linux Mint (phone write + read-back); IMPLEMENTED in general | VERIFIED for Linux Mint only: UEFI, one ASUS laptop. NOT VERIFIED: BIOS, other distributions |
| Linux non-hybrid | IMPLEMENTED | IMPLEMENTED for Debian-family layouts only (UEFI only), synthetic tests | IMPLEMENTED (mock-target tests) | NOT VERIFIED |
| Windows installer | IMPLEMENTED (synthetic + UDF fixture) | IMPLEMENTED: UEFI, FAT32, files < 4 GiB | IMPLEMENTED (mock-target tests) | NOT VERIFIED. Install images of 4 GiB or more: BLOCKED (WIM splitter is GPL/LGPL, not available) |
| Windows PE | IMPLEMENTED (boot set + WIM header + bootable flag) | BLOCKED: needs an NTFS writer and a UEFI:NTFS loader; no permissive-licence component | BLOCKED | NOT VERIFIED |
| Strelec | VERIFIED as non-hybrid on a phone (0.4.1 screenshots); 0.4.2/0.5.0 result NOT YET SEEN on a phone; real WIM headers and grub.cfg NOT VERIFIED | BLOCKED (as Windows PE) | BLOCKED | NOT VERIFIED |
| GRUB rescue | IMPLEMENTED (GRUB menu detected as evidence; never as an OS) | NOT IMPLEMENTED (DEFERRED: per-family configuration rewriting) | BLOCKED | NOT VERIFIED |
| UEFI-only | IMPLEMENTED (El Torito flags, EFI loader names) | n/a for hybrid; extraction targets UEFI | IMPLEMENTED (hybrid: raw write) | NOT VERIFIED |
| BIOS-only | IMPLEMENTED | non-hybrid BIOS-only: not supported (extraction is UEFI only) | IMPLEMENTED for hybrid (raw write) | NOT VERIFIED |

Secure Boot is never evaluated. Synthetic images prove parsing and safety rules, not that real firmware boots a drive.

## Per-image stage table

A row is never "supported" because detection succeeded. Stages: **DETECTED** (inspection parsed the image) ·
**CLASSIFIED** (engine gave a class, with evidence) · **PREPARED** (extraction layout built; n/a for raw) ·
**WRITTEN** · **VERIFIED** (read back and compared) · **BOOT_TESTED** (a real computer booted it).
`—` = not done. Only physical evidence goes in the last three columns.

| ISO target | Class the engine should give | Method | DETECTED | CLASSIFIED | PREPARED | WRITTEN | VERIFIED | BOOT_TESTED |
|---|---|---|---|---|---|---|---|---|
| Linux Mint 22.3 Cinnamon | VERIFIED_HYBRID | Raw | yes (device, 2026-12-11) | yes: SUPPORTED, hybrid (device screen) | n/a | yes (Android 13 phone, SanDisk 3.2Gen1) | yes (read-back) | **yes: UEFI, one ASUS laptop, live desktop reached** (BIOS not tested, Secure Boot state unknown) |
| Kali Linux | VERIFIED_HYBRID | Raw | — | rules only (synthetic fixtures) | n/a | — | — | — |
| Tails | VERIFIED_HYBRID | Raw | — | rules only | n/a | — | — | — |
| Ubuntu | VERIFIED_HYBRID | Raw | — | rules only | n/a | — | — | — |
| Debian / Fedora | VERIFIED_HYBRID | Raw | — | rules only | n/a | — | — | — |
| Windows 10 installer | WINDOWS_INSTALLER | Extract (UEFI, FAT32, files < 4 GiB) | — | rules + a synthetic UDF fixture | — | — | — | — |
| Windows Server | WINDOWS_INSTALLER (label hint "Server") | Extract | — | rules only | — | — | — | — |
| Windows PE | WINPE_COMPATIBLE | Extract | — | rules only | — | — | — | — |
| Sergei Strelec (WinPE11_10 x64 2026.10.21) | RESCUE_MEDIA (Windows PE boot set + GRUB menu; MEDIUM if the WIM headers read as bootable, else LOW) | none: not hybrid, no extraction profile (refused) | yes (device screen, 0.4.1: non-hybrid, El Torito BIOS+UEFI) | 0.4.1 said Linux (wrong). 0.4.2 rules tested on a synthetic layout built from a 7-Zip file listing; device result for 0.4.2 not yet seen | — | — | — | — |

"Rules only" means unit tests on synthetic images exercise the rule; no real ISO of that kind has been inspected.
Windows ISOs with `install.wim` of 4 GiB or more are refused (needs wimlib; see WIMLIB-EVALUATION.md).

## Drive checks (0.7.0)

| Check | Status | Notes |
|---|---|---|
| Capacity test, full (every block) | IMPLEMENTED, tested only against simulated drives | Conclusive for capacity; gives the real size to one block |
| Capacity test, quick (sampled) | IMPLEMENTED, tested only against simulated drives | "No problem found" is not a proof; can miss address-wrap fakes |
| Brand authenticity | NOT POSSIBLE in software | A drive can store its full size and still be a copy |
| Real counterfeit drive | NOT VERIFIED | No physical fake drive was available to the build |

## Practical tools (0.8.0)

Status words: IMPLEMENTED = code present and covered by host tests; NOT VERIFIED = never run on a phone or a real drive.

| Tool | Status | Notes |
|---|---|---|
| USB Checker | IMPLEMENTED (improved existing drive screen) | Adds USB vendor:product ID and live connection status |
| ISO Inspector | IMPLEMENTED, engine tested on synthetic images | Reuses the classification engine; reports structure, not bootability |
| ISO Checksum Verifier | IMPLEMENTED, host-tested with known vectors and a 256 MiB stream | SHA-256, SHA-1, MD5; legacy hashes are labelled weak |
| USB Speed Test, read | IMPLEMENTED, host-tested against a simulated drive | Measures the start of the drive only |
| USB Speed Test, write | IMPLEMENTED (logic host-tested); SAF target NOT VERIFIED | Needs a folder on a drive Android has mounted; includes file system overhead |
| USB Partition Inspector | IMPLEMENTED, host-tested on MBR, GPT, damaged, blank and 4096-byte-sector drives | File listing is FAT only; other file systems are named by signature |
| Boot Media Verifier | IMPLEMENTED, host-tested | Verifies data against the source image. **Boot is never verified** |
| Any tool on a real phone, drive or Android build | NOT VERIFIED | |
