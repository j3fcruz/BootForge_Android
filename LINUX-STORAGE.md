# Linux storage adapter and Linux media

## Adapter
Enumerates `/sys/block` (removable flag, vendor/model/serial, size, bus), reads `/proc/self/mountinfo`, flags
system disks by following mount sources through partitions and device-mapper/md `slaves`. Targets are opened
`O_EXCL`; `--unmount` uses plain `umount2` (no force, no lazy). After writing, data is `fsync`ed and
`posix_fadvise(DONTNEED)`/`BLKFLSBUF` are issued so read-back comes from the medium where the kernel allows it
(best-effort, reported). Writing a raw device needs root. Tested with real loop devices and a fake sysfs tree;
not tested on physical sticks, card readers or NVMe enclosures.

## Linux media
* Hybrid ISO / image → **raw write** (the normal, preferred path).
* Non-hybrid ISO → extraction **only** for a conservative Debian-family allow-list (see MEDIA-PROFILES.md).
  Other distributions locate their files by volume label or custom loaders that BootForge cannot reproduce
  safely, so they are refused instead of guessed. Rock Ridge names are not interpreted: plain-ISO9660-only
  Linux images are refused because their file names would be mangled.
* Extracted media is UEFI-only and boot-untested.
