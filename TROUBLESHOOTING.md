# Troubleshooting

* **"this image cannot be written by this build"** — read the reasons. Typical: Windows `install.wim` ≥ 4 GiB (needs
  wimlib splitting; not available), a non-Debian-family Linux ISO that is not hybrid, or a file name FAT32 cannot store.
* **"another destructive operation is active"** — a previous operation in this process is still running.
* **"identity changed" / "confirmation invalidated"** — the drive, image or method differs from what you confirmed; re-select and confirm again.
* **Drive listed as ineligible: "reports no unique serial number"** — BootForge cannot tell a swapped identical
  drive apart. Use a different drive (CLI only: `--allow-unserialed` at your own risk).
* **Linux: permission denied / device busy** — run as root; unmount with `--unmount`; check nothing else holds it.
* **Android: drive not listed** — use a data-capable OTG adapter; UAS-only drives are unsupported (try another
  port/cable or a Bulk-Only enclosure); grant the USB permission prompt.
* **Android: "engine unavailable"** — the native library failed to load (wrong ABI or incomplete install); nothing can be written.
* **Android: "Interrupted"** — the process died mid-write. The drive was partially overwritten and is not usable as boot media; start over.
* **Verification FAILED** — do not use the drive; try another port/cable or a different drive (possible fake-capacity flash).
* **UNVERIFIED** — read-back was turned off; the media was written but nothing was checked.
* **Verified but won't boot** — verification does not prove boot. Extracted media is UEFI-only: enable UEFI boot (disable
  CSM/legacy), check Secure Boot, and try another machine. Legacy-BIOS boot of extracted media is not supported.
