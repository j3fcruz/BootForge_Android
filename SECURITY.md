# Security and safety model

## Destructive-operation rules (enforced in `bootforge-core::safety`, covered by tests)
* **Identity-bound confirmation.** The phrase `ERASE <device>` is accepted only for the fingerprint the user was
  shown, and the confirmation token additionally binds the image name, image size, creation method, device
  capacity and block size. Any drift (a swapped drive, a different image, a changed method) invalidates it.
* **No VID/PID-only identity.** A physical target without a reliable, non-blank serial number is refused
  (identical sticks could otherwise be swapped unnoticed). The CLI has an explicit `--allow-unserialed` override;
  the Android app has none.
* System, boot and internal disks are rejected (Linux: disks backing mounted system filesystems, including
  device-mapper/md slaves). The Android app never opens internal storage: it only ever talks to a USB device it
  has permission for and has classified as Bulk-Only mass storage.
* Identity is re-read and revalidated after taking the operation lock, immediately before the first write.
* One destructive operation at a time per process.
* Linux opens targets `O_EXCL`; mounted filesystems must be unmounted (`--unmount`, no force/lazy).
* No silent fallback from raw-device access to an unsafe alternative; no silent format or overwrite.
* The engine chooses the method from its own inspection of the image; a caller may only *confirm* that method.

## Operation state (Android)
Durable `commit()` persistence before the write; refuse to write if it fails; INTERRUPTED after process death;
never auto-resume; the foreground service enters foreground state before work starts.

## Untrusted input
Image metadata is bounded and checked: directory walks cap entries/depth/bytes, extent counts are capped, every
offset uses checked arithmetic, GPT entry count ≤ 4096 and array ≤ 1 MiB, file names are validated and case
collisions refused. A random-corruption test (400 mutated images) and a truncation test assert "error, never panic".

## Verification labels
`VERIFIED` only when read-back ran and matched; `UNVERIFIED` when it was disabled; `VERIFICATION FAILED` otherwise.
"Verified" never means "bootable".

## Privacy
No network code, telemetry, accounts, ads, cloud or AI. Logs contain device identifiers needed for diagnosis
(vendor/model/capacity/serial); nothing is sent anywhere. Review diagnostics before sharing them.

## Signing
Release signing material is read from an untracked `keystore.properties`; there is no default or debug-key
fallback for release builds, and `.gitignore` excludes keystores.

## Known gaps
No third-party audit. Windows adapter unexecuted. Android permission flow and OEM USB behaviour unvalidated on
hardware. The timeout/stall/disconnect classification of `bulkTransfer` results is a heuristic (the Android API
exposes only a negative return value) and is documented as such.
