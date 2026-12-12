# Media profiles

Detection is structural (ISO9660 PVD, Joliet SVD, El Torito, UDF, MBR/GPT), never by extension. The registry is in
`crates/bootforge-image/src/profile.rs`; `recommend()` returns profile, method, whether this build can execute it,
and the reasons.

| Profile | Method | Executable here? | Notes |
|---|---|---|---|
| Hybrid ISO / disk image (Linux, tools, …) | RawWrite | **yes** | needs a valid MBR/GPT in the image |
| Windows disk image (raw .img) | RawWrite | yes | |
| Windows install ISO, hybrid | RawWrite | yes | rare |
| Windows install ISO, non-hybrid | **IsoExtract** | **yes, if** every file < 4 GiB−1 and an `efi/boot/boot*.efi` loader exists | GPT + FAT32 ESP, **UEFI only**, boot untested |
| Windows install ISO with `install.wim` ≥ 4 GiB | — | **no** | needs wimlib split or NTFS + UEFI:NTFS; neither is in this build |
| Windows recovery / WinPE | IsoExtract | same rules as install media | |
| Linux ISO, non-hybrid | IsoExtract | **only** Debian-family layouts (`.disk` plus casper/live/install markers), UDF or Joliet names, UEFI loader present | any other layout is refused rather than guessed |
| Unknown / unclassifiable | — | no | refused |

Notes
* ESD-based Windows images are not handled by this build.
* UEFI-only: no legacy BIOS boot sector or bootloader is written for extracted media, and the report says so.
* `install_size_uncertain` is set when a Windows ISO has no UDF tree and ISO9660's 32-bit sizes cannot be trusted
  for `install.wim`. With a readable UDF tree sizes are authoritative.
* `boot_tested` is always `false`: BootForge never claims bootability.
