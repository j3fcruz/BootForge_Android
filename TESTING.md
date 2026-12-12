# Testing

## Automated (`scripts/check-all.sh`)
* **145 Rust tests**: core safety (5), partition parse + GPT writer (9), verify (5), image readers (15 unit, incl. the five compatibility levels; 5 against
  independent pycdlib images incl. 400 random corruptions and truncation; 10 hand-built UDF edge cases incl. a
  >4 GiB sparse file, AED continuation, directory loops, hostile names, short allocations; 2 profile fixtures),
  FAT32 (7 unit + 6 integration: 512/4096-byte sectors, damage detection, determinism, multi-cluster directories,
  invalid requests), raw writer (15), **extraction (12)**, USB protocol (7 + 20 BOT/SCSI integration, incl. MODE SENSE write-protect: writable / protected / not implemented), device
  (5 + 3 real loop-device tests), ffi ops (12, incl. extraction through the mock BOT device, the compatibility JSON and the write-protect refusal), CLI end-to-end (7).
* **JNI**: `scripts/jni-test.sh` drives the real cdylib from a JVM with a Java-side BOT target (probe, write+verify,
  progress, refusals, swapped device, transport exceptions, disconnect, cancel incl. cancel-before-registration,
  fd closed on null/invalid requests).
* **Kotlin**: 53 JUnit tests on a JVM (About model, https-only link validation, changelog↔version mapping incl. a check against `build.gradle.kts`; outcome classification, explanations, rate/ETA thresholds, report redaction and bounds, compat/write-protect parsing, stale-progress guard; and BOT transport chunking/classification; operation-state durability,
  persistence failure, process-death → INTERRUPTED, cancel ordering, UNVERIFIED/VERIFIED labelling, extraction
  outcome parsing). Android-dependent Kotlin is only **type-checked against hand-written stubs**; Compose, the
  ViewModel, the service and the manifest are never compiled.
* **Independent cross-checks of produced media** (not part of `cargo test`, run manually): libblkid (`blkid -p`)
  recognises the GPT (primary + backup) and the FAT32 volume (label, UUID, size); `pyfatfs` reads all 306/309 files
  with matching contents, including long Unicode names. The kernel in the authoring sandbox has no vfat driver, so
  a loop-mount was not possible; mount the produced image on a normal Linux host to repeat that check.
  Dump hooks: `BF_FAT_DUMP=<path> cargo test -p bootforge-fat32 --test fat32 dump_for` and
  `BF_EXTRACT_DUMP=<path> cargo test -p bootforge-writer --test extract dump_for`.

* **Instrumentation tests (written, NOT run):** `android/app/src/androidTest/` — real SharedPreferences store, process-death
  recovery, corrupt-record handling, single-operation rule, native library loading on the device ABI. Run with
  `./gradlew connectedDebugAndroidTest` on a device or emulator.

## Not covered by any automated test
Permissions flow, activity recreation, background/foreground-service behaviour, USB attach/detach on a real stack, SAF
picker, Compose UI. Each needs a device; see the manual procedure in HARDWARE-TEST-MATRIX.md.

## Not done (needs hardware or tools absent here)
Physical USB drives, Android device/emulator runs, APK build, QEMU/OVMF boot tests, Windows execution, fsck.vfat.
See [HARDWARE-TEST-MATRIX.md](HARDWARE-TEST-MATRIX.md) for the exact matrix to execute.

## Optional boot test (on a host with QEMU + OVMF)
```sh
bootforge write win.iso disk.img --file-target --confirm "ERASE disk.img"
qemu-system-x86_64 -m 4096 -bios /usr/share/OVMF/OVMF_CODE.fd -drive file=disk.img,format=raw
```
Expected: the firmware finds `\EFI\BOOT\BOOTX64.EFI` on the ESP. This has not been run.
