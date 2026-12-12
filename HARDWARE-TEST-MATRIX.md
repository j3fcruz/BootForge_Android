# Hardware and boot test matrix

**Only one row below has physical evidence (Linux Mint raw write, 2026-12-11; see COMPATIBILITY-MATRIX.md). Everything else is unexecuted.** It is the checklist that must be completed (and its results
recorded here, with date, tester, firmware version and BootForge build hash) before any release claim.

Record per row: PASS / FAIL / N/A, the report text, and for failures the diagnostics export.

## A. Android host × USB device
| # | Host (phone, Android version, OTG adapter) | Device (vendor/model, USB 2/3, capacity, serial?) | Raw write ISO | Extract (Windows) | Extract (Linux) | Verify | Notes |
|---|---|---|---|---|---|---|---|
| 1 | | USB 2.0 stick | ☐ | ☐ | ☐ | ☐ | |
| 2 | | USB 3.x stick | ☐ | ☐ | ☐ | ☐ | |
| 3 | | SD card in reader | ☐ | ☐ | ☐ | ☐ | |
| 4 | | HDD/SSD enclosure (BOT) | ☐ | ☐ | ☐ | ☐ | |
| 5 | | UAS-only enclosure | expect "unsupported: UAS" | | | | |
| 6 | | Stick with no serial | expect ineligible | | | | |
| 7 | | Fake-capacity stick | expect verification FAIL | | | | |
| 8 | | Write-protected stick | expect protect error | | | | |

## B. Fault handling (Android and Linux)
Unplug during write · unplug during verify · cancel at 5 % / 50 % / 95 % · kill app during write (expect INTERRUPTED) ·
swap for an identical drive between probe and confirm (expect refusal) · low battery · screen off · Doze · rotate ·
second app instance · deny/revoke USB permission · persistence failure (full storage).

## C. Boot tests (the only evidence of bootability)
| Media | QEMU+OVMF (UEFI) | Real PC (UEFI) | Secure Boot on | Legacy BIOS |
|---|---|---|---|---|
| Hybrid Linux ISO raw | ☐ | ☑ Linux Mint 22.3, ASUS laptop, UEFI, 2026-12-11 (written from Android 0.3.7) | ☐ | ☐ |
| Windows ISO extracted (UEFI) | ☐ | ☐ | ☐ | expected unsupported |
| Debian-family live ISO extracted | ☐ | ☐ | ☐ | expected unsupported |

## D. Images to use
Ubuntu desktop (hybrid), Debian live (hybrid + non-hybrid if available), Windows 10/11 ISO (record whether
`install.wim` < 4 GiB), a tiny UDF-only image, a corrupted/truncated ISO, an ISO with a >4 GiB file.

## E. Desktop
Linux: sticks, card readers, loop devices (`cargo test -p bootforge-device --test loop_device`). Windows: build with
MSVC, `list`, `inspect`, write to a spare stick, confirm the system disk is refused.

## F. Physical test procedure (one drive, one image)
1. Install the APK; note versionName/versionCode and the APK SHA-256 (`scripts/apk-info.sh`).
2. Attach the drive via OTG. Record vendor:product, reported capacity, whether Serial shows "not reported", and whether
   Write protection shows off / ON / not reported.
3. Select the image. Record the Compatibility level and explanation.
4. Confirm and write with verification ON. Record: elapsed time, measured rate, outcome title, any warnings.
5. Fault runs (one per drive, using a fresh write each time): unplug during write; cancel at ~50 %; force-stop the app
   during write and relaunch (expect "Operation interrupted").
6. Attach the drive to a PC and compare: `cmp -n <image bytes> image.iso /dev/sdX` (raw) or mount and compare files
   (extraction).
7. Boot test on real hardware (UEFI, then Secure Boot on/off). Only this proves bootability.
8. Save the app's diagnostic report with the record.

## G. Boot validation record (copy one per test)
```
Date:            Tester:
BootForge build: versionName/versionCode/APK SHA-256:
Image:           name / size / SHA-256:      Compatibility level shown:
Drive:           vendor:product / reported capacity / serial reported (y/n):
Outcome screen:  (title)                    Verification: (VERIFIED / NOT PERFORMED / FAILED)
Target machine:  make/model/firmware version, UEFI or BIOS, Secure Boot on/off
Result:          BOOTED to installer/desktop  |  FIRMWARE DID NOT LIST THE DRIVE  |  LISTED BUT FAILED: (message)
Notes / attached diagnostic report:
```
A row is marked PASS only if the test was actually performed and the result recorded here.
