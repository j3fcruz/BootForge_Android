# Compatibility

| Item | Status |
|---|---|
| Linux x86_64 CLI | built; functionally tested on files, loop block devices and a mock USB target. No physical drives. |
| Windows CLI | type-checked only; not built or run |
| Android app (minSdk 26, target 35) | source only; **no APK built; no device run** |
| USB Mass Storage Bulk-Only | implemented; mock-tested only |
| UAS (USB Attached SCSI) | **not supported**; UAS-only drives are rejected |
| Hybrid ISO / raw image → RawWrite | supported |
| Windows install ISO → GPT + FAT32 ESP extraction (files < 4 GiB) | implemented; structure verified with libblkid, pyfatfs and an independent in-tree verifier; **boot not tested** |
| Windows ISO with `install.wim` ≥ 4 GiB | **not supported** (wimlib not available) |
| Debian-family non-hybrid Linux ISO → extraction | implemented for allow-listed layouts; boot not tested |
| Other non-hybrid ISO | **refused** |
| NTFS / UEFI:NTFS, legacy-BIOS extracted media, ESD | **not supported** |
| UEFI / Secure Boot / legacy boot success | **not tested**; never claimed |
| Drives without a serial number | refused by default (CLI `--allow-unserialed` override only) |
| FAT32 partition size | up to 256 GiB per extracted volume (the FAT is held in memory); larger drives use a 256 GiB partition |
| Fake-capacity drives, odd block sizes (≠ 512/4096) | handled by checks; not field-tested |

## Image compatibility levels
Computed by inspecting the image (never from the file name); shown in the app and in the analysis JSON.

| Level | Meaning |
|---|---|
| `SUPPORTED` | Valid partition table; will be copied block-for-block. Boot not tested by BootForge. |
| `SUPPORTED_WITH_LIMITATIONS` | Can be written, with stated limits (extraction media is UEFI only; or inspection raised warnings). |
| `UNSUPPORTED` | Recognised, but this build cannot create usable media (e.g. a non-hybrid ISO, a file ≥ 4 GiB for FAT32). |
| `UNKNOWN` | Readable but not classifiable; no claim is made. |
| `INVALID_IMAGE` | Empty, no ISO/UDF/partition structure, or an inconsistent partition table. |

## Write protection
Read with MODE SENSE(6) at open. `true` → refused. `false` → proceed. Unknown (drive does not implement the command, or
answers badly) → proceed, and a write-protected drive is then caught by the first write (`DATA PROTECT` sense). A drive
that never answers MODE SENSE can delay opening by the BOT timeout; this is not field-tested.
