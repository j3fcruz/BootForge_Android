# PatronHubDevs BootForge

**CREATE. WRITE. VERIFY. BOOT.** — publisher: PatronHubDevs IT Services · https://patronhubdevs.com

A bootable-USB creation engine with one authoritative Rust core, a Linux/Windows CLI, and an Android app
(`com.patronhubdevs.bootforge`) that talks to USB mass-storage drives directly over USB OTG, without root.
It is an independent, Rufus-*inspired* workflow (pick image → pick drive → analyse → confirm → write →
verify); it contains no Rufus code, text or branding.

> **Status: development build 0.2.0 — source complete, NOT a release candidate, NOT production-ready.**
> The engine is tested against software models and loop devices only. The APK has never been built here and
> nothing has been run on a phone or a physical USB drive. No telemetry, ads, accounts, cloud or AI of any kind.
> See [COMPATIBILITY.md](COMPATIBILITY.md) and [HARDWARE-TEST-MATRIX.md](HARDWARE-TEST-MATRIX.md).

## What it can create

| Image | Method | Result |
|---|---|---|
| Hybrid ISO / disk image (Linux, tools, many others) | **Raw write** | exact copy, read-back compared byte-for-byte, SHA-256 |
| Windows installation ISO, every file < 4 GiB | **Extraction** | new GPT + one FAT32 EFI System Partition, files copied from the ISO's UDF tree, FAT32 re-parsed and every file re-hashed. **UEFI only.** |
| Debian-family live/installer ISO that is not hybrid (allow-listed layout, UEFI loader present) | **Extraction** | same layout as above. **UEFI only.** |
| Windows ISO whose `install.wim` is ≥ 4 GiB | — | **refused** with an explanation: splitting needs wimlib, which this build does not include ([WIMLIB-EVALUATION.md](WIMLIB-EVALUATION.md)) |
| Any other non-hybrid ISO, unknown images | — | **refused** |

Verification proves the written bytes/files match the source. It does **not** prove that a particular
computer boots the drive — boot has not been tested on any machine. Reports say `UNVERIFIED` when verification is off.

## What it deliberately does not do

NTFS / UEFI:NTFS media · legacy-BIOS boot code for extracted media · WIM splitting · USB Attached SCSI (UAS) ·
ESD handling · Secure Boot claims · desktop GUI (a CLI is provided) · resume of interrupted writes (never automatic).

## Verified vs. unverified (honest summary)

| Area | State |
|---|---|
| Rust engine: safety, image reading (ISO9660/Joliet/UDF), GPT + FAT32 writers, verification, raw + extract orchestration | implemented; **139 Rust tests pass**, FAT32/GPT also cross-checked with libblkid and pyfatfs |
| USB Bulk-Only + SCSI | implemented; tested against a software BOT target only |
| JNI bridge | tested under a real JVM with a Java-side BOT target (fd ownership, cancel, invalid input) |
| Android app | Kotlin logic unit-tested on a JVM; Android-dependent code type-checked against hand-written stubs; **Compose UI, service, manifest never compiled; APK never built** |
| Windows adapter | type-checked only; never built or run on Windows |
| Physical USB drives, boot tests (QEMU/OVMF or hardware) | **not performed** |

## Quick start (Linux CLI)

```sh
cargo build --release -p bootforge-cli
./target/release/bootforge inspect image.iso
./target/release/bootforge list
sudo ./target/release/bootforge write image.iso /dev/sdX --unmount   # prints the exact phrase to type
```

`write` refuses system disks, drives without a serial number (unless `--allow-unserialed`), unclassifiable
images, and images that do not fit. Documentation: [BUILD.md](BUILD.md) · [TESTING.md](TESTING.md) ·
[SECURITY.md](SECURITY.md) · [ARCHITECTURE.md](ARCHITECTURE.md) · [MEDIA-PROFILES.md](MEDIA-PROFILES.md) ·
[ANDROID-USB.md](ANDROID-USB.md) · [TROUBLESHOOTING.md](TROUBLESHOOTING.md) · [CHANGELOG.md](CHANGELOG.md).

## Layout

`crates/` Rust engine, adapters, CLI, JNI · `android/` Kotlin/Compose app · `scripts/` build and check scripts ·
top-level `*.md` documentation.

## License

BootForge's own source code is released under the [MIT License](LICENSE) — Copyright (c) 2026 PatronHubDevs IT Services
(SPDX identifier: `MIT`).

* **Third-party software keeps its own licences.** The Rust crates and Android/Kotlin libraries BootForge uses are
  licensed by their authors (MIT, Apache-2.0, Unlicense and similar permissive terms); their notices and licence texts
  are in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) and in the app under **About > Open Source Licenses**.
  BootForge does not change or override any of them.
* **The application as a whole is not declared MIT-licensed.** The name, logo and launcher icon have not been
  checked for provenance and are not covered by this statement. See [LICENSE-NOTICE.md](LICENSE-NOTICE.md) for what has and has not been verified.
* The Android library licences could not be read from their published artifacts when this was written; confirm them with a
  Gradle licence report before distributing a build.
