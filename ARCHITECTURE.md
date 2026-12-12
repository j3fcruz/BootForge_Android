# Architecture

One engine, thin adapters. There is a single Rust implementation of every destructive step; the CLI, the
Windows/Linux device adapters and the Android app all call it.

```
bootforge-core          BlockDevice trait, DeviceIdentity(+fingerprint), SafetyEngine, ConfirmationToken,
                        OperationGuard, DeviceError classes, MemDevice/FileDevice
bootforge-image         ISO9660 / Joliet / UDF readers behind one Tree/Extent abstraction, inspect_image,
                        profile registry + recommend()
bootforge-partition     MBR/GPT parse + validate (CRC32, bounded counts) and the GPT *writer* (build_gpt)
bootforge-fat32         FAT32 formatter + file writer (VFAT long names) and an independent verifier
bootforge-verify        sha256, crc32, verify_against_source
bootforge-writer        raw write (create_media) and file extraction (create_media_extract)
bootforge-usb-protocol  USB BOT (CBW/CSW), SCSI CDBs, sense mapping, ScsiBlockDevice, `mock` BOT target
bootforge-device        Linux (sysfs/mountinfo/O_EXCL) and Windows (PhysicalDrive/IOCTL) enumeration + open
bootforge-ffi           JSON ops + JNI glue (cdylib for Android)
bootforge-cli           `bootforge` binary
android/app             Kotlin/Compose: UsbHost, BotUsbTransport, OperationRepository, WriteService, UI
```

## Capabilities are separate things

For every file system the code distinguishes, and documents, which of these exist:

| | ISO9660 | Joliet | UDF | FAT32 | NTFS / exFAT |
|---|---|---|---|---|---|
| detect | yes | yes | yes | yes (verifier) | no |
| read (file tree) | yes | yes | yes (2.60 subset) | verifier only | no |
| format | – | – | – | **yes** | no |
| write files | – | – | – | **yes** | no |
| verify | – | – | – | **yes** (independent parser) | no |

UDF coverage: AVDP at 256 / N-1 / N-257, Type-1 partition maps, 2048-byte blocks, file entries (261) and extended
file entries (266), short/long/embedded allocation descriptors, AED continuation, indirect ICBs, OSTA CS0 names,
tag checksum + CRC-16. Sparse/unrecorded extents read as zeros. Virtual and sparable partition maps and
`extended_ad` are reported as `Unsupported` (never guessed). Limits: 200 000 entries, depth 64, 16 MiB per
directory, 65 536 extents per file, 2 000 000 total, all arithmetic checked, no allocation sized from untrusted input.

Names are validated, never rewritten: `.`/`..`, empty names, `/`, `\`, NUL and control characters are rejected,
and paths that differ only by case are refused (FAT32 cannot hold both).

## Write strategies (`bootforge-image::strategy`)

A strategy is one way to turn an image into bootable media. Each declares its supported inputs, output layout,
firmware, known limits, validation and (when not in this build) what blocks it. Selection is a view over
`profile::recommend`: it picks at most one *usable* strategy from the inspected structure only (never a name or label),
it cannot make an image writable that `recommend` refused, and it never falls back to a different strategy.
Strategies that match an image but are not implemented are reported, so a refusal says what would be needed.

| Strategy | Status |
|---|---|
| RAW_IMAGE_WRITE | IMPLEMENTED |
| LINUX_EFI_EXTRACT | IMPLEMENTED (Debian-family layouts only) |
| WINDOWS_EFI_EXTRACT | IMPLEMENTED (files < 4 GiB) |
| WINDOWS_PE_NTFS_CHAIN | NOT IMPLEMENTED (no permissive NTFS writer / UEFI:NTFS loader) |
| GRUB_UEFI_CHAIN | NOT IMPLEMENTED (needs per-family rules and real hardware tests) |
| WIM_SPLIT_FAT32 | NOT IMPLEMENTED (wimlib is GPL/LGPL) |

The report keeps five things apart: **image class** (what the structure says), **boot environments** (a list),
**write verdict** (selected strategy or none), **firmware** (what prepared media would provide) and **verification**
(nothing is verified by analysis).

## Data flow (raw write)

1. `inspect_image` classifies by structure; `recommend` chooses profile and method.
2. The device is probed into a `DeviceIdentity` (vendor, model, serial, vid/pid, capacity, block size, connection).
   `validate_target` rejects system/internal targets, targets without a reliable serial, and targets too small.
3. The user types `ERASE <device>`. `confirm` yields a token bound to **fingerprint, path, image name, image size,
   method, capacity and block size**.
4. `begin_operation` takes the process-global single-operation lock; the identity is re-read and revalidated
   against the token before the first write, and once more after the lock is held.
5. Block-aligned writes, flush, optional stale-backup-GPT clearing, then a full read-back compare and SHA-256.

## Data flow (extraction; `bootforge-writer::extract`)

All refusals that can be known in advance are made before any write: layout planning (FAT-representable names,
no file ≥ 4 GiB−1, capacity, cluster geometry) runs first, then the safety checks (method `IsoExtract` is part of
the confirmation). Destructive order: clear the first MiB → format FAT32 and copy every file (the FAT32 boot
sector last) → write the **backup** GPT → write the primary GPT → protective MBR **last**. An interrupted run
therefore never leaves a partition table that looks complete. Partition GUID, disk GUID and FAT volume ID are
derived deterministically from the image's file tree, so identical input yields identical bytes.
Verification re-reads the five GPT structures and compares them byte-for-byte, parses the GPT, and runs the
independent FAT32 verifier (boot sector + backup, FSInfo + backup, both FATs equal, long-name checksums,
`.`/`..` entries, exact entry set, chain length vs. size, no orphaned or cross-linked clusters, exact free count,
SHA-256 of every file against the hash computed while copying).

## Data flow (capacity test; `bootforge-writer::capacity`)

Purpose: find drives that report more capacity than they have. It is **not** an authenticity check.
The same safety chain as a write applies (`validate_target`, typed `ERASE <device>`, fingerprint re-check,
write-protect refusal, `begin_operation`, cancel); the confirmation is bound to method `CAPACITY_TEST`, so a
confirmation for an image write cannot authorise it. One documented exception: the capacity test uses
`allow_unserialed`, because counterfeit drives often report no serial number. Image writes do not.

Each block holds a tag (magic, run seed, block number) and a pseudo-random body, so it is unique and
position-specific. **Full** mode covers every block; **Quick** covers about 256 samples of 1 MiB (always including
the first and last), and can only ever report "no problem found in the tested areas". The write pass goes from
the highest block down, then flushes; the read pass goes upward and stops at the first mismatch. A drive that
wraps addresses or drops writes past its real size therefore fails exactly at that size (Full), or within a
bracketed range (Quick). A block that carries the tag of a lower block is reported as ADDRESS_WRAP, anything else as
NOT_STORED. Afterwards the first and last MiB are zeroed so no pattern is left where partition tables live.
A genuine drive that is failing can produce the same result; the report says so.

## Android

Kotlin owns only USB I/O (`UsbDeviceConnection.bulkTransfer`, ≤ 16 KiB per call) and UI. The Rust engine runs
BOT/SCSI and the whole operation through `nativeWriteImage(transport, infoJson, fd, requestJson, listener)`;
there is no per-sector JNI traffic. The image file descriptor is owned by Rust (`OwnedFd`) from the first
instruction of the call, so it is closed on every path. Panics are contained at the boundary. If the native
library fails to load, `NativeBridge.available` is false, the UI says so, and no destructive operation can start.

`OperationRepository` persists RUNNING with `commit()` *before* the cancel flag is cleared and before the first
byte is written; if persistence fails, the write is refused. After process death the record reads back as
INTERRUPTED with a partial-overwrite warning and is never resumed automatically. Cancellation uses a sticky
native flag, so a cancel arriving before the engine registers its token is not lost.

## Practical tools (0.8.0)

* Read-only native calls (`nativeInspectMedia`, `nativeReadSpeed`, `nativeVerifyMedia`; 10 JNI exports in total) run from `MainViewModel` on `Dispatchers.IO`. They bypass the safety engine because they cannot write; tests assert that no write opcode is sent. They are mutually exclusive with write and capacity operations through `OperationRepository.isRunning` and the `toolBusy` flag.
* `bootforge-writer::media` inspects partition tables, file systems and boot files; `bootforge-fat32::list` is a tolerant read-only FAT12/16/32 lister; `verify_extracted_media` recomputes the extraction layout from the ISO and compares.
* Checksums and the write-speed test are pure Kotlin (`Checksums.kt`, `SpeedTest.kt`); the speed test writes through `SafSpeedTarget`, a new uniquely named file in a folder the user picked, deleted afterwards.
* `Tools.kt` holds the parsers and wording. `boot_verified` from the engine is never read: the UI always states that booting needs a real machine.
* UI: `ui/ToolScreens.kt` (Tools hub and five tool screens); the USB Checker is the existing `Screen.Device`.

## Navigation and dashboard (0.9.0)

* `Navigation.kt` holds every navigation rule (destinations, which screen highlights which item, `Write ISO` routing, drawer or sidebar by width, locking, which screen is drawn). It has no Android types and is unit tested.
* `ui/AppShell.kt` draws it: `ModalNavigationDrawer` with a top bar below 600 dp, a persistent sidebar from 600 dp. `ui/Icons.kt` draws the icons as vector paths.
* `DashboardModel.kt` turns `UiState` and the operation record into the dashboard cards. Absent data stays absent. Only the latest operation exists in storage, so there is no history.
* The write flow, safety engine, progress, cancel and report screens are unchanged; `MainViewModel.navigate` only adds the "postpone this report" rule.
