//! Read-only inspection of a USB drive: partition table, partitions, file systems, boot files,
//! verification against a source image, and sequential read speed.
//!
//! Nothing in this module writes to the device, and none of it needs the Safety Engine's confirmation:
//! a read cannot destroy anything. What it reports is what was *read from the drive*; it never says that
//! a drive boots. Only starting a computer from it shows that.
//!
//! Limits, stated plainly: file systems are recognised by signature only (not checked for health);
//! files are listed for FAT12/16/32 only; exFAT, NTFS, ext* contents are not read.

use bootforge_core::{BlockDevice, CancelToken, DeviceError, Phase, Progress};
use bootforge_fat32::{FatError, FatReader};
use bootforge_partition::{
    classify, parse_gpt, parse_mbr, validate_gpt, TableKind, GUID_EFI_SYSTEM,
};
use std::time::Instant;

const MAX_PARTITIONS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartitionInfo {
    pub index: usize,
    pub start_lba: u64,
    pub sectors: u64,
    pub size_bytes: u64,
    /// Human description of the partition type (from the table, not from the contents).
    pub type_label: String,
    /// GPT partition name, if any.
    pub name: Option<String>,
    pub bootable_flag: bool,
    pub is_esp: bool,
    /// File system recognised by signature, e.g. "FAT32", "NTFS", "ext4". None when not recognised.
    pub filesystem: Option<String>,
    pub fs_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFile {
    /// Path inside the partition, in the case stored on the drive.
    pub path: String,
    pub size: u64,
    pub partition_index: usize,
    /// What makes the file interesting, e.g. "UEFI fallback loader (x64)".
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaReport {
    pub block_size: u32,
    pub capacity_bytes: u64,
    /// NONE, MBR, GPT (with its protective MBR), GPT_INVALID, or MBR_INVALID.
    pub table: String,
    pub gpt_valid: Option<bool>,
    /// A GPT backup header signature is present in the last block.
    pub gpt_backup_present: Option<bool>,
    pub disk_signature: Option<u32>,
    pub partitions: Vec<PartitionInfo>,
    /// File system found at block 0 when there is no partition table ("superfloppy" layout).
    pub whole_drive_filesystem: Option<String>,
    pub boot_files: Vec<BootFile>,
    /// UEFI fallback architectures found (x64, ia32, arm64, arm).
    pub uefi_architectures: Vec<String>,
    /// Anything that limits or qualifies the report (problems found, what could not be read).
    pub notes: Vec<String>,
}

fn read_blocks(dev: &mut dyn BlockDevice, lba: u64, blocks: u64) -> Result<Vec<u8>, DeviceError> {
    let bs = dev.logical_block_size()? as usize;
    let mut v = vec![0u8; blocks as usize * bs];
    let mut off = 0;
    while off < v.len() {
        let n = dev.read_blocks(lba + (off / bs) as u64, &mut v[off..])?;
        if n == 0 || n % bs != 0 || n > v.len() - off {
            return Err(DeviceError::Protocol(format!("short read: {n} bytes")));
        }
        off += n;
    }
    Ok(v)
}

fn gpt_type_label(g: &[u8; 16]) -> String {
    const TYPES: &[([u8; 16], &str)] = &[
        (GUID_EFI_SYSTEM, "EFI System"),
        (
            [
                0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26,
                0x99, 0xc7,
            ],
            "Microsoft basic data",
        ),
        (
            [
                0x16, 0xe3, 0xc9, 0xe3, 0x5c, 0x0b, 0xb8, 0x4d, 0x81, 0x7d, 0xf9, 0x2d, 0xf0, 0x02,
                0x15, 0xae,
            ],
            "Microsoft reserved",
        ),
        (
            [
                0xa4, 0xbb, 0x94, 0xde, 0xd1, 0x06, 0x40, 0x4d, 0xa1, 0x6a, 0xbf, 0xd5, 0x01, 0x79,
                0xd6, 0xac,
            ],
            "Windows recovery",
        ),
        (
            [
                0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47,
                0x84, 0x45,
            ],
            "Linux file system",
        ),
        (
            [
                0x6d, 0xfd, 0x57, 0x06, 0xab, 0xa4, 0xc4, 0x43, 0x84, 0xe5, 0x09, 0x33, 0xc8, 0x4b,
                0x4f, 0x4f,
            ],
            "Linux swap",
        ),
        (
            [
                0x48, 0x61, 0x68, 0x21, 0x49, 0x64, 0x6f, 0x6e, 0x74, 0x4e, 0x65, 0x65, 0x64, 0x45,
                0x46, 0x49,
            ],
            "BIOS boot",
        ),
    ];
    TYPES
        .iter()
        .find(|(k, _)| k == g)
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| "other (GUID not in BootForge's list)".to_string())
}

fn mbr_type_label(k: u8) -> String {
    match k {
        0x01 => "FAT12".into(),
        0x04 | 0x06 | 0x0E => "FAT16".into(),
        0x0B | 0x0C => "FAT32".into(),
        0x05 | 0x0F => "Extended partition".into(),
        0x07 => "NTFS / exFAT / HPFS".into(),
        0x82 => "Linux swap".into(),
        0x83 => "Linux".into(),
        0xEE => "GPT protective".into(),
        0xEF => "EFI System".into(),
        other => format!("type 0x{other:02X}"),
    }
}

/// Recognises a file system from the first 34 KiB of a region (signature only).
pub fn detect_filesystem(head: &[u8]) -> Option<String> {
    let at = |o: usize, s: &[u8]| head.len() >= o + s.len() && &head[o..o + s.len()] == s;
    if at(3, b"NTFS    ") {
        return Some("NTFS".into());
    }
    if at(3, b"EXFAT   ") {
        return Some("exFAT".into());
    }
    if at(3, b"-FVE-FS-") {
        return Some("BitLocker".into());
    }
    if at(0, b"LUKS\xba\xbe") {
        return Some("LUKS".into());
    }
    if at(32769, b"CD001") {
        return Some("ISO 9660".into());
    }
    if at(1080, &[0x53, 0xEF]) {
        let compat = u32::from_le_bytes(head[1024 + 92..1024 + 96].try_into().unwrap_or([0; 4]));
        let incompat = u32::from_le_bytes(head[1024 + 96..1024 + 100].try_into().unwrap_or([0; 4]));
        return Some(
            if incompat & 0x40 != 0 || incompat & 0x200 != 0 {
                "ext4"
            } else if compat & 0x4 != 0 {
                "ext3"
            } else {
                "ext2"
            }
            .into(),
        );
    }
    if at(4086, b"SWAPSPACE2") {
        return Some("Linux swap".into());
    }
    None
}

fn fs_head(
    dev: &mut dyn BlockDevice,
    start_lba: u64,
    sectors: u64,
) -> Result<Vec<u8>, DeviceError> {
    let bs = dev.logical_block_size()? as u64;
    let want = (34 * 1024u64).div_ceil(bs).min(sectors);
    read_blocks(dev, start_lba, want.max(1))
}

const BOOT_DIRS: &[&str] = &[
    "",
    "EFI",
    "EFI/BOOT",
    "EFI/Microsoft/Boot",
    "boot",
    "boot/grub",
    "sources",
    "isolinux",
    "syslinux",
    "loader",
];

fn boot_role(dir: &str, name: &str) -> Option<(String, Option<&'static str>)> {
    let n = name.to_ascii_lowercase();
    let d = dir.to_ascii_lowercase();
    if d == "efi/boot" {
        let arch = match n.as_str() {
            "bootx64.efi" => Some("x64"),
            "bootia32.efi" => Some("ia32"),
            "bootaa64.efi" => Some("arm64"),
            "bootarm.efi" => Some("arm"),
            _ => None,
        };
        if let Some(a) = arch {
            return Some((format!("UEFI fallback loader ({a})"), Some(a)));
        }
    }
    match n.as_str() {
        "bootmgr" | "bootmgr.efi" => Some(("Windows boot manager".into(), None)),
        "bcd" => Some(("Windows boot configuration".into(), None)),
        "bootmgfw.efi" => Some(("Windows UEFI boot manager".into(), None)),
        "boot.wim" => Some(("Windows PE / Setup image".into(), None)),
        "install.wim" | "install.esd" => Some(("Windows install image".into(), None)),
        "grub.cfg" => Some(("GRUB configuration".into(), None)),
        "syslinux.cfg" | "isolinux.cfg" => Some(("SYSLINUX / ISOLINUX configuration".into(), None)),
        "loader.conf" => Some(("systemd-boot configuration".into(), None)),
        _ if n.ends_with(".efi") => Some(("EFI program".into(), None)),
        _ if n.starts_with("install") && n.ends_with(".swm") => {
            Some(("Split Windows install image".into(), None))
        }
        _ => None,
    }
}

fn scan_fat(
    dev: &mut dyn BlockDevice,
    p: &PartitionInfo,
    files: &mut Vec<BootFile>,
    arches: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Result<Option<(String, String)>, DeviceError> {
    let mut rd = match FatReader::open(dev, p.start_lba, p.sectors) {
        Ok(r) => r,
        // The drive going away is an error to report, not "not a FAT volume".
        Err(FatError::Device(e)) => return Err(e),
        Err(_) => return Ok(None),
    };
    let ft = rd.fat_type().as_str().to_string();
    let label = rd.label().to_string();
    for dir in BOOT_DIRS {
        match rd.list_dir(dir) {
            Ok(Some(entries)) => {
                for e in entries.into_iter().filter(|e| !e.is_dir) {
                    if let Some((role, arch)) = boot_role(dir, &e.name) {
                        let path = if dir.is_empty() {
                            e.name.clone()
                        } else {
                            format!("{dir}/{}", e.name)
                        };
                        if let Some(a) = arch {
                            if !arches.iter().any(|x| x == a) {
                                arches.push(a.to_string());
                            }
                        }
                        files.push(BootFile {
                            path,
                            size: e.size as u64,
                            partition_index: p.index,
                            role,
                        });
                    }
                }
            }
            Ok(None) => {}
            Err(FatError::Device(e)) => return Err(e),
            Err(e) => {
                notes.push(format!(
                    "Could not read folder \"{dir}\" on partition {}: {e}",
                    p.index
                ));
                break;
            }
        }
    }
    Ok(Some((ft, label)))
}

/// Inspects the drive without changing it. A device error (for example the drive being unplugged)
/// is returned as an error; problems with the *contents* are reported in `notes` and the fields.
pub fn inspect_media(
    dev: &mut dyn BlockDevice,
    cancel: &CancelToken,
) -> Result<MediaReport, DeviceError> {
    let bs = dev.logical_block_size()?;
    let capacity = dev.capacity_bytes()?;
    let total_blocks = capacity / bs as u64;
    let mut notes = Vec::new();
    let mut r = MediaReport {
        block_size: bs,
        capacity_bytes: capacity,
        table: "NONE".into(),
        gpt_valid: None,
        gpt_backup_present: None,
        disk_signature: None,
        partitions: vec![],
        whole_drive_filesystem: None,
        boot_files: vec![],
        uefi_architectures: vec![],
        notes: vec![],
    };
    if total_blocks < 2 {
        r.notes
            .push("The drive is too small to hold a partition table.".into());
        return Ok(r);
    }
    let first = read_blocks(dev, 0, 2)?;
    let kind = classify(&first);
    let mut parts: Vec<PartitionInfo> = Vec::new();
    let mut parsed_ok = false;
    let mut is_gpt = false;

    // GPT
    if first.len() >= 1024 && &first[bs as usize..bs as usize + 8] == b"EFI PART" {
        let mut err: Option<DeviceError> = None;
        let gpt = {
            let mut rd = |lba: u64, n: usize| -> Result<Vec<u8>, String> {
                read_blocks(dev, lba, n as u64).map_err(|e| {
                    let s = e.to_string();
                    err = Some(e);
                    s
                })
            };
            parse_gpt(&mut rd, bs, Some(total_blocks))
        };
        if let Some(e) = err {
            return Err(e);
        }
        match gpt {
            Ok(g) => {
                let v = validate_gpt(&g);
                r.gpt_valid = Some(v.is_ok());
                for e in &v.errors {
                    notes.push(format!("GPT problem: {e}"));
                }
                is_gpt = true;
                parsed_ok = true;
                for e in g.entries.iter().take(MAX_PARTITIONS) {
                    let sectors = e.last_lba.saturating_sub(e.first_lba) + 1;
                    parts.push(PartitionInfo {
                        index: e.index as usize + 1,
                        start_lba: e.first_lba,
                        sectors,
                        size_bytes: sectors * bs as u64,
                        type_label: gpt_type_label(&e.type_guid),
                        name: Some(e.name.clone()).filter(|n| !n.is_empty()),
                        bootable_flag: e.attributes & 4 != 0,
                        is_esp: e.is_esp(),
                        filesystem: None,
                        fs_label: None,
                    });
                }
            }
            Err(e) => {
                r.gpt_valid = Some(false);
                notes.push(format!("The GPT header is present but unusable: {e}"));
                r.table = "GPT_INVALID".into();
            }
        }
        let last = read_blocks(dev, total_blocks - 1, 1)?;
        r.gpt_backup_present = Some(&last[..8] == b"EFI PART");
        if is_gpt && r.gpt_backup_present == Some(false) {
            notes.push("No backup GPT header at the end of the drive. Some tools will repair this; others will not.".into());
        }
    }

    // MBR
    if !is_gpt {
        match parse_mbr(&first) {
            Ok(m) => {
                r.disk_signature = Some(m.disk_signature);
                if m.entries.iter().any(|e| !e.is_protective()) {
                    parsed_ok = true;
                    if r.table == "NONE" {
                        r.table = "MBR".into();
                    }
                }
                for e in m.entries {
                    if e.is_protective() {
                        notes.push("Block 0 holds a GPT protective entry, but no valid GPT was found, so no partitions can be listed.".into());
                        continue;
                    }
                    parts.push(PartitionInfo {
                        index: e.index + 1,
                        start_lba: e.start_lba,
                        sectors: e.sectors,
                        size_bytes: e.sectors * bs as u64,
                        type_label: mbr_type_label(e.kind),
                        name: None,
                        bootable_flag: e.bootable,
                        is_esp: e.kind == 0xEF,
                        filesystem: None,
                        fs_label: None,
                    });
                }
            }
            Err(bootforge_partition::PartitionError::BadSignature) => {}
            Err(e) => {
                notes.push(format!(
                    "Block 0 looks like a partition table but is invalid: {e}"
                ));
                if r.table == "NONE" {
                    r.table = "MBR_INVALID".into();
                }
            }
        }
    } else {
        r.table = "GPT".into();
        r.disk_signature = None;
        if kind != TableKind::Gpt && kind != TableKind::MbrAndGpt {
            notes.push("The protective MBR in block 0 is missing or invalid.".into());
        }
    }

    // Partition contents
    let mut files = Vec::new();
    let mut arches: Vec<String> = Vec::new();
    for p in parts.iter_mut() {
        if cancel.is_cancelled() {
            return Err(DeviceError::Cancelled);
        }
        if p.start_lba >= total_blocks || p.start_lba + p.sectors > total_blocks {
            notes.push(format!(
                "Partition {} extends beyond the end of the drive.",
                p.index
            ));
            continue;
        }
        if p.type_label == "Extended partition" {
            notes.push(format!("Partition {} is an extended partition; the logical partitions inside it are not listed.", p.index));
            continue;
        }
        let head = fs_head(dev, p.start_lba, p.sectors)?;
        p.filesystem = detect_filesystem(&head);
        if p.filesystem.is_none() {
            if let Some((ft, label)) = scan_fat(dev, p, &mut files, &mut arches, &mut notes)? {
                p.filesystem = Some(ft);
                p.fs_label = Some(label).filter(|l| !l.is_empty());
            }
        } else if matches!(p.filesystem.as_deref(), Some("BitLocker") | Some("LUKS")) {
            notes.push(format!(
                "Partition {} is encrypted ({}); its contents cannot be listed.",
                p.index,
                p.filesystem.as_deref().unwrap_or("")
            ));
        }
    }
    // No table: maybe the whole drive is one file system.
    if !parsed_ok && r.table == "NONE" {
        let head = fs_head(dev, 0, total_blocks)?;
        let whole = PartitionInfo {
            index: 0,
            start_lba: 0,
            sectors: total_blocks,
            size_bytes: capacity,
            type_label: "whole drive".into(),
            name: None,
            bootable_flag: false,
            is_esp: false,
            filesystem: detect_filesystem(&head),
            fs_label: None,
        };
        let mut w = whole;
        if w.filesystem.is_none() {
            if let Some((ft, label)) = scan_fat(dev, &w, &mut files, &mut arches, &mut notes)? {
                w.filesystem = Some(ft);
                w.fs_label = Some(label).filter(|l| !l.is_empty());
            }
        }
        r.whole_drive_filesystem = w.filesystem.clone();
        if r.whole_drive_filesystem.is_none() {
            notes.push(
                "No partition table and no recognised file system at the start of the drive."
                    .into(),
            );
        } else {
            notes.push("There is no partition table; the whole drive is one file system.".into());
        }
    }
    notes
        .push("File systems are recognised by signature only; their health is not checked.".into());
    notes.push("Files are listed for FAT12/16/32 partitions only.".into());
    r.partitions = parts;
    r.boot_files = files;
    r.uefi_architectures = arches;
    r.notes = notes;
    Ok(r)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReadSpeedReport {
    pub bytes_read: u64,
    pub seconds: f64,
    pub mib_per_s: f64,
    /// Slowest roughly one-second window; a drive that stalls shows it here.
    pub slowest_mib_per_s: f64,
}

/// Reads up to `max_bytes` from the start of the drive, in order, and measures the rate. Changes nothing.
/// The first part of the drive is measured, not the whole of it; speed can differ elsewhere.
pub fn read_speed(
    dev: &mut dyn BlockDevice,
    max_bytes: u64,
    buffer_bytes: usize,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<ReadSpeedReport, DeviceError> {
    let bs = dev.logical_block_size()? as usize;
    let cap = dev.capacity_bytes()?;
    let total = max_bytes.min(cap) / bs as u64 * bs as u64;
    if total == 0 {
        return Err(DeviceError::Invalid("nothing to read".into()));
    }
    let chunk = (buffer_bytes.clamp(bs, 16 << 20) / bs) * bs;
    let mut buf = vec![0u8; chunk];
    let start = Instant::now();
    let mut win_start = Instant::now();
    let mut win_bytes = 0u64;
    let mut slowest = f64::MAX;
    let mut done = 0u64;
    while done < total {
        if cancel.is_cancelled() {
            return Err(DeviceError::Cancelled);
        }
        let n = ((total - done).min(chunk as u64)) as usize;
        let mut off = 0;
        while off < n {
            let got = dev.read_blocks((done + off as u64) / bs as u64, &mut buf[off..n])?;
            if got == 0 || got % bs != 0 || got > n - off {
                return Err(DeviceError::Protocol(format!("short read: {got} bytes")));
            }
            off += got;
        }
        done += n as u64;
        win_bytes += n as u64;
        let el = win_start.elapsed().as_secs_f64();
        if el >= 1.0 {
            slowest = slowest.min(win_bytes as f64 / (1 << 20) as f64 / el);
            win_start = Instant::now();
            win_bytes = 0;
        }
        progress(Progress {
            phase: Phase::Verifying,
            done_bytes: done,
            total_bytes: total,
        });
    }
    let seconds = start.elapsed().as_secs_f64();
    let mib = done as f64 / (1 << 20) as f64 / seconds.max(1e-9);
    Ok(ReadSpeedReport {
        bytes_read: done,
        seconds,
        mib_per_s: mib,
        slowest_mib_per_s: if slowest == f64::MAX { mib } else { slowest },
    })
}
