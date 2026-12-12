//! Tests of the read-only tools: partition inspection, boot-file detection, verification against the
//! source image, and read speed. Every device here counts writes so "read-only" is checked, not assumed.

use bootforge_core::{
    BlockDevice, CancelToken, ConnectionType, DeviceError, DeviceIdentity, MemDevice, SafetyEngine,
    TargetPolicy,
};
use bootforge_fat32::{Fat32Writer, FatReader, FatType};
use bootforge_image::{inspect_image, CreationMethod, Recommendation};
use bootforge_partition::{build, build_gpt, GptPartitionSpec, GUID_EFI_SYSTEM};
use bootforge_writer::media::{detect_filesystem, inspect_media, read_speed};
use bootforge_writer::{
    create_media_extract, verify_extracted_media, ConfirmedWrite, ExtractOptions, WriteErrorKind,
    METHOD_EXTRACT,
};
use std::io::Cursor;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

const UDF_JOLIET: &[u8] = include_bytes!("../../bootforge-image/tests/fixtures/udf_joliet.iso");

/// Counts writes; optionally fails every read after `reads_left` reads (an unplugged drive).
struct Probe {
    inner: MemDevice,
    writes: u32,
    reads_left: Option<u32>,
}
impl Probe {
    fn new(mib: usize, bs: u32) -> Self {
        let mut d = MemDevice::new(mib << 20, bs);
        d.identity = DeviceIdentity {
            path: "usb:1-2".into(),
            vendor: "Acme".into(),
            model: "Stick".into(),
            serial: Some("S1".into()),
            vendor_id: Some(1),
            product_id: Some(2),
            capacity_bytes: (mib as u64) << 20,
            logical_block_size: bs,
            connection: ConnectionType::Usb,
            removable: true,
            is_system: false,
        };
        Self {
            inner: d,
            writes: 0,
            reads_left: None,
        }
    }
}
impl BlockDevice for Probe {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        self.inner.capacity_bytes()
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        self.inner.logical_block_size()
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, DeviceError> {
        if let Some(n) = self.reads_left.as_mut() {
            if *n == 0 {
                return Err(DeviceError::Disconnected);
            }
            *n -= 1;
        }
        self.inner.read_blocks(lba, buf)
    }
    fn write_blocks(&mut self, lba: u64, d: &[u8]) -> Result<usize, DeviceError> {
        self.writes += 1;
        self.inner.write_blocks(lba, d)
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        self.inner.flush()
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.inner.device_identity()
    }
}

fn put(d: &mut MemDevice, lba: u64, data: &[u8]) {
    d.write_blocks(lba, data).unwrap();
}

/// A FAT32 volume with the files a Windows / generic UEFI stick has.
fn format_boot_volume(d: &mut MemDevice, start: u64, sectors: u64) {
    let mut w = Fat32Writer::format(d, start, sectors, "BOOTTEST", 0x1234).unwrap();
    for dir in ["EFI/BOOT", "EFI/Microsoft/Boot", "sources", "boot/grub"] {
        w.ensure_dir(dir).unwrap();
    }
    for (path, body) in [
        ("EFI/BOOT/BOOTX64.EFI", &b"MZ-x64"[..]),
        ("EFI/BOOT/BOOTIA32.EFI", b"MZ-ia32"),
        ("EFI/Microsoft/Boot/BCD", b"regf"),
        ("sources/boot.wim", b"MSWIM\0\0\0"),
        ("sources/install.wim", b"MSWIM\0\0\0"),
        ("bootmgr", b"bm"),
        ("boot/grub/grub.cfg", b"menuentry"),
        ("readme.txt", b"not a boot file"),
    ] {
        w.write_file(path, body.len() as u64, &mut |sink| sink(body))
            .unwrap();
    }
    w.finish().unwrap();
}

fn write_gpt(d: &mut MemDevice, parts: &[(u64, u64)]) {
    let total = d.capacity_blocks().unwrap();
    let specs: Vec<GptPartitionSpec> = parts
        .iter()
        .enumerate()
        .map(|(i, (f, l))| GptPartitionSpec {
            type_guid: GUID_EFI_SYSTEM,
            unique_guid: [i as u8 + 1; 16],
            first_lba: *f,
            last_lba: *l,
            name: "BOOTFORGE".into(),
        })
        .collect();
    let g = build_gpt(total, 512, [7; 16], &specs).unwrap();
    put(d, g.backup_entries_lba, &g.entries);
    put(d, g.backup_header_lba, &g.backup_header);
    put(d, g.entries_lba, &g.entries);
    put(d, 1, &g.primary_header);
    put(d, 0, &g.protective_mbr);
}

// ------------------------------------------------------------------ partition inspection

#[test]
fn an_mbr_stick_is_described_with_its_file_system_label_and_boot_files() {
    let mut dev = Probe::new(64, 512);
    let sectors = 131072 - 2048;
    format_boot_volume(&mut dev.inner, 2048, sectors);
    put(
        &mut dev.inner,
        0,
        &build::mbr_sector(&[(0x80, 0x0C, 2048, sectors as u32)]),
    );
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.table, "MBR");
    assert_eq!(r.partitions.len(), 1);
    let p = &r.partitions[0];
    assert_eq!((p.start_lba, p.sectors), (2048, sectors));
    assert_eq!(p.type_label, "FAT32");
    assert!(p.bootable_flag);
    assert_eq!(p.filesystem.as_deref(), Some("FAT32"));
    assert_eq!(p.fs_label.as_deref(), Some("BOOTTEST"));
    let paths: Vec<&str> = r.boot_files.iter().map(|f| f.path.as_str()).collect();
    for want in [
        "EFI/BOOT/BOOTX64.EFI",
        "EFI/BOOT/BOOTIA32.EFI",
        "EFI/Microsoft/Boot/BCD",
        "sources/boot.wim",
        "sources/install.wim",
        "bootmgr",
        "boot/grub/grub.cfg",
    ] {
        assert!(paths.contains(&want), "{want} not found in {paths:?}");
    }
    assert!(
        !paths.contains(&"readme.txt"),
        "ordinary files are not boot files"
    );
    assert_eq!(
        r.uefi_architectures,
        vec!["x64".to_string(), "ia32".to_string()]
    );
    assert_eq!(dev.writes, 0, "inspection must not write");
}

#[test]
fn a_gpt_stick_reports_the_efi_system_partition_and_a_valid_table() {
    let mut dev = Probe::new(64, 512);
    let sectors = 131072 - 2048 - 34;
    write_gpt(&mut dev.inner, &[(2048, 2048 + sectors - 1)]);
    format_boot_volume(&mut dev.inner, 2048, sectors);
    dev.writes = 0;
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.table, "GPT");
    assert_eq!(r.gpt_valid, Some(true));
    assert_eq!(r.gpt_backup_present, Some(true));
    let p = &r.partitions[0];
    assert!(p.is_esp);
    assert_eq!(p.type_label, "EFI System");
    assert_eq!(p.filesystem.as_deref(), Some("FAT32"));
    assert_eq!(p.size_bytes, sectors * 512);
    assert_eq!(dev.writes, 0);
}

#[test]
fn a_damaged_gpt_header_is_reported_not_trusted() {
    let mut dev = Probe::new(64, 512);
    write_gpt(&mut dev.inner, &[(2048, 100_000)]);
    dev.inner.data[512 + 40] ^= 0xFF; // inside the header, breaks its CRC
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.table, "GPT_INVALID");
    assert_eq!(r.gpt_valid, Some(false));
    assert!(
        r.partitions.is_empty(),
        "a table that failed its checksum is not listed as fact"
    );
    assert!(r.notes.iter().any(|n| n.contains("unusable")));
}

#[test]
fn a_blank_drive_has_no_table_and_says_so() {
    let mut dev = Probe::new(8, 512);
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.table, "NONE");
    assert!(r.partitions.is_empty() && r.whole_drive_filesystem.is_none());
    assert!(r.notes.iter().any(|n| n.contains("No partition table")));
}

#[test]
fn a_drive_that_is_one_file_system_without_a_table_is_recognised() {
    let mut dev = Probe::new(64, 512);
    let total = dev.inner.capacity_blocks().unwrap();
    format_boot_volume(&mut dev.inner, 0, total);
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.table, "NONE");
    assert_eq!(r.whole_drive_filesystem.as_deref(), Some("FAT32"));
    assert!(r
        .boot_files
        .iter()
        .any(|f| f.path == "EFI/BOOT/BOOTX64.EFI"));
}

#[test]
fn other_file_systems_are_recognised_by_signature_and_encryption_is_flagged() {
    let mut dev = Probe::new(32, 512);
    let mut ntfs = vec![0u8; 512];
    ntfs[3..11].copy_from_slice(b"NTFS    ");
    put(&mut dev.inner, 2048, &ntfs);
    let mut bl = vec![0u8; 512];
    bl[3..11].copy_from_slice(b"-FVE-FS-");
    put(&mut dev.inner, 20480, &bl);
    // ext4: magic at byte 1080, extents feature at 1024+96
    let mut ext = vec![0u8; 4096];
    ext[1080] = 0x53;
    ext[1081] = 0xEF;
    ext[1024 + 96] = 0x40;
    put(&mut dev.inner, 40960, &ext);
    put(
        &mut dev.inner,
        0,
        &build::mbr_sector(&[
            (0, 0x07, 2048, 4096),
            (0, 0x07, 20480, 4096),
            (0, 0x83, 40960, 4096),
        ]),
    );
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    let fs: Vec<_> = r
        .partitions
        .iter()
        .map(|p| p.filesystem.clone().unwrap_or_default())
        .collect();
    assert_eq!(fs, vec!["NTFS", "BitLocker", "ext4"]);
    assert!(r.notes.iter().any(|n| n.contains("encrypted")));
    assert!(detect_filesystem(&[0u8; 100]).is_none());
}

#[test]
fn a_partition_that_runs_past_the_end_is_reported() {
    let mut dev = Probe::new(8, 512);
    put(
        &mut dev.inner,
        0,
        &build::mbr_sector(&[(0, 0x0C, 2048, 10_000_000)]),
    );
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert!(r.notes.iter().any(|n| n.contains("beyond the end")));
}

#[test]
fn works_on_4096_byte_sectors() {
    let mut dev = Probe::new(300, 4096);
    let total = dev.inner.capacity_blocks().unwrap();
    // GPT with 4 KiB blocks
    let g = build_gpt(
        total,
        4096,
        [9; 16],
        &[GptPartitionSpec {
            type_guid: GUID_EFI_SYSTEM,
            unique_guid: [1; 16],
            first_lba: 256,
            last_lba: 256 + 70_000 - 1,
            name: "X".into(),
        }],
    )
    .unwrap();
    put(&mut dev.inner, g.backup_entries_lba, &g.entries);
    put(&mut dev.inner, g.backup_header_lba, &g.backup_header);
    put(&mut dev.inner, g.entries_lba, &g.entries);
    put(&mut dev.inner, 1, &g.primary_header);
    put(&mut dev.inner, 0, &g.protective_mbr);
    format_boot_volume(&mut dev.inner, 256, 70_000);
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.block_size, 4096);
    assert_eq!(r.partitions[0].filesystem.as_deref(), Some("FAT32"));
    assert!(r
        .boot_files
        .iter()
        .any(|f| f.path == "EFI/BOOT/BOOTX64.EFI"));
}

#[test]
fn an_unplugged_drive_is_a_device_error_not_a_half_report() {
    let mut dev = Probe::new(64, 512);
    let sectors = 131072 - 2048;
    format_boot_volume(&mut dev.inner, 2048, sectors);
    put(
        &mut dev.inner,
        0,
        &build::mbr_sector(&[(0, 0x0C, 2048, sectors as u32)]),
    );
    dev.reads_left = Some(4); // goes away part-way through
    let e = inspect_media(&mut dev, &CancelToken::new()).unwrap_err();
    assert!(matches!(e, DeviceError::Disconnected), "{e:?}");
    assert_eq!(dev.writes, 0);
}

#[test]
fn the_fat_reader_lists_directories_case_insensitively_and_reports_the_type() {
    let mut dev = Probe::new(64, 512);
    let total = dev.inner.capacity_blocks().unwrap();
    format_boot_volume(&mut dev.inner, 0, total);
    let mut r = FatReader::open(&mut dev, 0, total).unwrap();
    assert_eq!(r.fat_type(), FatType::Fat32);
    assert_eq!(r.label(), "BOOTTEST");
    let names: Vec<String> = r
        .list_dir("efi/boot")
        .unwrap()
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .collect();
    assert!(names.contains(&"BOOTX64.EFI".to_string()));
    assert!(r.list_dir("nope").unwrap().is_none());
    assert!(
        r.list_dir("readme.txt").unwrap().is_none(),
        "a file is not a directory"
    );
}

// ------------------------------------------------------------------ read speed

#[test]
fn read_speed_reads_what_was_asked_changes_nothing_and_clamps_to_the_drive() {
    let mut dev = Probe::new(8, 512);
    let mut last = 0;
    let r = read_speed(&mut dev, 1 << 30, 1 << 20, &CancelToken::new(), &mut |p| {
        last = p.done_bytes
    })
    .unwrap();
    assert_eq!(r.bytes_read, 8 << 20);
    assert_eq!(last, 8 << 20);
    assert!(r.mib_per_s > 0.0 && r.slowest_mib_per_s > 0.0);
    assert_eq!(dev.writes, 0);
    let r2 = read_speed(&mut dev, 3 << 20, 1 << 20, &CancelToken::new(), &mut |_| {}).unwrap();
    assert_eq!(r2.bytes_read, 3 << 20);
}

#[test]
fn read_speed_can_be_cancelled_part_way() {
    let mut dev = Probe::new(32, 512);
    let c = CancelToken::new();
    let c2 = c.clone();
    let mut seen = 0u64;
    let e = read_speed(&mut dev, 32 << 20, 1 << 20, &c, &mut |p| {
        seen = p.done_bytes;
        if p.done_bytes >= 4 << 20 {
            c2.cancel();
        }
    })
    .unwrap_err();
    assert!(matches!(e, DeviceError::Cancelled));
    assert!(
        (4 << 20..32 << 20).contains(&seen),
        "stopped part-way, not at the end ({seen})"
    );
}

#[test]
fn read_speed_reports_an_unplugged_drive() {
    let mut dev = Probe::new(32, 512);
    dev.reads_left = Some(5);
    let e = read_speed(
        &mut dev,
        32 << 20,
        1 << 20,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e, DeviceError::Disconnected));
}

// ------------------------------------------------------------------ verification against the source

fn write_extracted(dev: &mut MemDevice) -> bootforge_image::ImageReport {
    let report = inspect_image(&mut Cursor::new(UDF_JOLIET.to_vec())).unwrap();
    let rec = Recommendation {
        profile: None,
        method: Some(CreationMethod::IsoExtract),
        executable: true,
        reasons: vec![],
    };
    let id = dev.device_identity();
    let token = SafetyEngine::confirm(
        &id,
        "win.iso",
        report.size_bytes,
        METHOD_EXTRACT,
        "ERASE usb:1-2",
    )
    .unwrap();
    let req = ConfirmedWrite {
        image_name: "win.iso",
        report: &report,
        recommendation: &rec,
        token: &token,
        policy: TargetPolicy::default(),
    };
    create_media_extract(
        &req,
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        dev,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    report
}

#[test]
fn media_written_by_extraction_verifies_against_its_source_and_a_changed_file_does_not() {
    let _g = serial();
    let mut dev = Probe::new(400, 512);
    let report = write_extracted(&mut dev.inner);
    dev.writes = 0;
    let v = verify_extracted_media(
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        report.size_bytes,
        &mut dev,
        1 << 20,
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("clean media verifies");
    assert!(v.files > 0 && v.bytes > 0);
    assert_eq!(dev.writes, 0, "verification must not write");
    // inspection of the same stick finds the structure
    let r = inspect_media(&mut dev, &CancelToken::new()).unwrap();
    assert_eq!(r.table, "GPT");
    assert!(r.partitions[0].is_esp && r.partitions[0].filesystem.as_deref() == Some("FAT32"));
    // damage a byte of install.wim's data
    let needle: Vec<u8> = (0..8000).map(|i| ((i * 31 + 7) % 251) as u8).collect();
    let at = dev
        .inner
        .data
        .windows(needle.len())
        .position(|w| w == &needle[..])
        .expect("file data on the device");
    dev.inner.data[at + 100] ^= 0x01;
    let e = verify_extracted_media(
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        report.size_bytes,
        &mut dev,
        1 << 20,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(e, WriteErrorKind::FilesystemVerification(_)),
        "{e:?}"
    );
}

#[test]
fn verification_of_a_blank_or_foreign_drive_fails_clearly() {
    let _g = serial();
    let mut dev = Probe::new(400, 512);
    let e = verify_extracted_media(
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        UDF_JOLIET.len() as u64,
        &mut dev,
        1 << 20,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(e, WriteErrorKind::FilesystemVerification(_)),
        "{e:?}"
    );
    assert_eq!(dev.writes, 0);
}

#[test]
fn verification_can_be_cancelled_and_reports_unplugging() {
    let _g = serial();
    let mut dev = Probe::new(400, 512);
    let report = write_extracted(&mut dev.inner);
    let c = CancelToken::new();
    c.cancel();
    let e = verify_extracted_media(
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        report.size_bytes,
        &mut dev,
        1 << 20,
        &c,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e, WriteErrorKind::Cancelled), "{e:?}");
    dev.reads_left = Some(3);
    let e = verify_extracted_media(
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        report.size_bytes,
        &mut dev,
        1 << 20,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(e, WriteErrorKind::Device(DeviceError::Disconnected)),
        "{e:?}"
    );
}
