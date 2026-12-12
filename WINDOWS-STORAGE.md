# Windows storage adapter and Windows install media

## Adapter
`crates/bootforge-device/src/windows.rs` (`windows-sys` 0.59): opens `\\.\PhysicalDriveN`, queries
`IOCTL_STORAGE_QUERY_PROPERTY` and disk geometry, maps volumes to disks via
`IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, refuses the disk holding the system/boot volume, locks and dismounts
volumes before writing, and writes with write-through.

**Status: type-checked only** (`RUSTFLAGS="--cfg bf_typecheck_windows" cargo clippy -p bootforge-device
--features windows-typecheck`). It has never been compiled for, linked or run on Windows.

## Creating Windows installation USB media (engine, all hosts)
* UEFI path implemented: new GPT + one EFI System Partition, FAT32, every file extracted from the ISO's UDF tree
  and verified. Works only if every file is below 4 GiB. **Boot has not been tested** on any machine.
* `install.wim` ≥ 4 GiB: **not supported**. Splitting it requires an established library (wimlib); no custom WIM
  parser exists in this code base on purpose. See [WIMLIB-EVALUATION.md](WIMLIB-EVALUATION.md).
* NTFS / UEFI:NTFS: not implemented (it would need an NTFS formatter *and* a complete UEFI:NTFS boot chain).
* Legacy BIOS boot of extracted Windows media: not provided and reported as unsupported.
* ESD images: not handled.
