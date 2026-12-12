use bootforge_core::{
    BlockDevice, CancelToken, ConnectionType, DeviceError, DeviceIdentity, MemDevice, Phase,
    SafetyEngine, SafetyError, TargetPolicy,
};
use bootforge_image::tree::{Extent, FsKind, Tree, TreeEntry};
use bootforge_image::{inspect_image, CreationMethod, Recommendation};
use bootforge_partition::{parse_gpt, validate_gpt};
use bootforge_writer::{
    create_media_extract, plan_layout, ConfirmedWrite, ExtractOptions, WriteErrorKind,
    METHOD_EXTRACT, METHOD_RAW,
};
use std::io::Cursor;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

const UDF_JOLIET: &[u8] = include_bytes!("../../bootforge-image/tests/fixtures/udf_joliet.iso");
const PLAIN: &[u8] = include_bytes!("../../bootforge-image/tests/fixtures/plain.iso");

fn identity(cap: u64, bs: u32) -> DeviceIdentity {
    DeviceIdentity {
        path: "usb:1-2".into(),
        vendor: "Acme".into(),
        model: "Stick".into(),
        serial: Some("SER1".into()),
        vendor_id: Some(1),
        product_id: Some(2),
        capacity_bytes: cap,
        logical_block_size: bs,
        connection: ConnectionType::Usb,
        removable: true,
        is_system: false,
    }
}

fn device(mib: usize, bs: u32) -> MemDevice {
    let mut d = MemDevice::new(mib << 20, bs);
    d.identity = identity((mib as u64) << 20, bs);
    d
}

fn extract_rec() -> Recommendation {
    Recommendation {
        profile: None,
        method: Some(CreationMethod::IsoExtract),
        executable: true,
        reasons: vec![],
    }
}

struct Ctx {
    report: bootforge_image::ImageReport,
    rec: Recommendation,
}

fn ctx(iso: &[u8]) -> Ctx {
    Ctx {
        report: inspect_image(&mut Cursor::new(iso.to_vec())).unwrap(),
        rec: extract_rec(),
    }
}

fn run(
    c: &Ctx,
    iso: &[u8],
    dev: &mut MemDevice,
    method: &str,
    opts: &ExtractOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(bootforge_core::Progress),
) -> Result<bootforge_writer::ExtractReport, bootforge_writer::WriteError> {
    let id = dev.device_identity();
    let token = SafetyEngine::confirm(&id, "win.iso", c.report.size_bytes, method, "ERASE usb:1-2")
        .unwrap();
    let req = ConfirmedWrite {
        image_name: "win.iso",
        report: &c.report,
        recommendation: &c.rec,
        token: &token,
        policy: TargetPolicy::default(),
    };
    create_media_extract(
        &req,
        &mut Cursor::new(iso.to_vec()),
        dev,
        opts,
        cancel,
        progress,
    )
}

fn gpt_of(
    dev: &mut MemDevice,
) -> Result<bootforge_partition::Gpt, bootforge_partition::PartitionError> {
    let bs = dev.logical_block_size().unwrap() as usize;
    let total = dev.capacity_blocks().unwrap();
    let mut rd = |lba: u64, n: usize| -> Result<Vec<u8>, String> {
        let mut v = vec![0u8; n * bs];
        dev.read_blocks(lba, &mut v).map_err(|e| e.to_string())?;
        Ok(v)
    };
    parse_gpt(&mut rd, bs as u32, Some(total))
}

#[test]
fn extracts_verifies_and_lays_out_a_valid_gpt_on_512_and_4096_byte_media() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    for bs in [512u32, 4096] {
        let mut dev = device(if bs == 512 { 400 } else { 600 }, bs);
        let mut phases = vec![];
        let r = run(
            &c,
            UDF_JOLIET,
            &mut dev,
            METHOD_EXTRACT,
            &ExtractOptions::default(),
            &CancelToken::new(),
            &mut |p| phases.push(p.phase),
        )
        .unwrap_or_else(|e| panic!("bs {bs}: {e}"));
        assert_eq!(r.source_filesystem, "UDF");
        assert_eq!(r.volume_label, "BFTEST");
        assert_eq!(r.files, 1 + 1 + 1 + 1 + 1 + 1 + 300);
        let v = r.verification.as_ref().expect("verified");
        assert_eq!(v.files, r.files);
        assert_eq!(v.bytes, r.bytes_copied);
        assert!(phases.contains(&Phase::Writing) && phases.contains(&Phase::Verifying));
        assert_eq!(*phases.last().unwrap(), Phase::Done);

        let gpt = gpt_of(&mut dev).unwrap();
        assert!(validate_gpt(&gpt).is_ok());
        assert_eq!(gpt.entries.len(), 1);
        assert!(gpt.entries[0].is_esp());
        assert_eq!(gpt.entries[0].first_lba, r.partition_first_lba);
        // protective MBR
        let mut s0 = vec![0u8; bs as usize];
        dev.read_blocks(0, &mut s0).unwrap();
        assert_eq!((s0[510], s0[511], s0[446 + 4]), (0x55, 0xAA, 0xEE));
        // FAT32 boot sector of the partition
        let mut b = vec![0u8; bs as usize];
        dev.read_blocks(r.partition_first_lba, &mut b).unwrap();
        assert_eq!(&b[82..90], b"FAT32   ");
        assert!(dev.flushed);
    }
}

#[test]
fn plain_iso9660_images_extract_too() {
    let _g = serial();
    let c = ctx(PLAIN);
    let mut dev = device(400, 512);
    let r = run(
        &c,
        PLAIN,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r.source_filesystem, "ISO9660");
    assert!(r.verification.is_some());
}

#[test]
fn without_verification_the_report_says_so() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut dev = device(400, 512);
    let o = ExtractOptions {
        verify: false,
        ..Default::default()
    };
    let r = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &o,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(r.verification.is_none());
}

#[test]
fn output_is_byte_identical_for_identical_inputs_and_stale_data_is_replaced() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut a = device(400, 512);
    let mut b = device(400, 512);
    a.data.fill(0xAA); // stale content everywhere, including where an old backup GPT would live
    b.data.fill(0xAA);
    run(
        &c,
        UDF_JOLIET,
        &mut a,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    run(
        &c,
        UDF_JOLIET,
        &mut b,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(
        a.data == b.data,
        "same input must give byte-identical media"
    );
    // the area between the partition table and the first partition was cleared
    assert!(
        a.data[64 << 10..1 << 20].iter().all(|&x| x == 0),
        "old head-of-disk contents must be gone"
    );
    // the old backup GPT region was replaced (it is not stale 0xAA any more)
    let tail = a.data.len() - 512;
    assert_eq!(&a.data[tail..tail + 8], b"EFI PART");
}

#[test]
fn a_confirmation_for_a_different_method_writes_nothing() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut dev = device(400, 512);
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_RAW,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Preflight(SafetyError::ConfirmationMismatch)
    ));
    assert!(!e.target_modified);
    assert!(dev.data.iter().all(|&b| b == 0));
}

#[test]
fn system_and_unserialed_targets_are_refused_untouched() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut dev = device(400, 512);
    dev.identity.is_system = true;
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Preflight(SafetyError::SystemDevice)
    ));
    assert!(dev.data.iter().all(|&b| b == 0));

    let mut dev = device(400, 512);
    dev.identity.serial = None;
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::Preflight(_)));
    assert!(!e.target_modified);
}

#[test]
fn non_executable_recommendation_and_too_small_drive_are_refused_before_any_write() {
    let _g = serial();
    let mut c = ctx(UDF_JOLIET);
    let mut dev = device(16, 512); // FAT32 needs 65525 clusters: about 33 MB even with 512-byte clusters
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::Layout(_)), "{e}");
    assert!(!e.target_modified);
    assert!(dev.data.iter().all(|&b| b == 0));

    c.rec.executable = false;
    let mut dev = device(400, 512);
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::UnsupportedMethod(_)));
    c.rec.executable = true;
    c.rec.method = Some(CreationMethod::RawWrite);
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::UnsupportedMethod(_)));
    assert!(dev.data.iter().all(|&b| b == 0));
}

#[test]
fn cancellation_stops_midway_and_leaves_no_partition_table() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut dev = device(400, 512);
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let mut n = 0;
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &cancel,
        &mut |p| {
            if p.phase == Phase::Writing && p.done_bytes > 0 {
                n += 1;
                if n == 5 {
                    c2.cancel();
                }
            }
        },
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::Cancelled));
    assert!(e.target_modified);
    assert!(e.recovery_guidance().contains("partially overwritten"));
    assert!(
        gpt_of(&mut dev).is_err(),
        "an interrupted run must not leave a complete partition table"
    );
}

#[test]
fn a_device_that_fails_midway_is_reported_and_leaves_no_partition_table() {
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut dev = device(400, 512);
    dev.fail_writes_after_lba = Some(4500);
    let e = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(
            e.kind,
            WriteErrorKind::Device(_) | WriteErrorKind::Filesystem(_)
        ),
        "{e}"
    );
    assert!(e.target_modified);
    assert!(gpt_of(&mut dev).is_err());
}

#[test]
fn verification_detects_damage_that_happens_after_writing() {
    // A device that silently corrupts one data block on read-back.
    struct Flaky(MemDevice, u64);
    impl BlockDevice for Flaky {
        fn capacity_bytes(&self) -> Result<u64, DeviceError> {
            self.0.capacity_bytes()
        }
        fn logical_block_size(&self) -> Result<u32, DeviceError> {
            self.0.logical_block_size()
        }
        fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, DeviceError> {
            let n = self.0.read_blocks(lba, buf)?;
            let bs = self.0.logical_block_size()? as u64;
            if lba <= self.1 && self.1 < lba + n as u64 / bs {
                buf[((self.1 - lba) * bs) as usize] ^= 0x40;
            }
            Ok(n)
        }
        fn write_blocks(&mut self, lba: u64, d: &[u8]) -> Result<usize, DeviceError> {
            self.0.write_blocks(lba, d)
        }
        fn flush(&mut self) -> Result<(), DeviceError> {
            self.0.flush()
        }
        fn device_identity(&self) -> DeviceIdentity {
            self.0.device_identity()
        }
    }
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    // find a block inside install.wim by running once on a clean device
    let mut probe = device(400, 512);
    run(
        &c,
        UDF_JOLIET,
        &mut probe,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    // install.wim is payload(300*1024+123, seed 7); 8000 bytes of it occur nowhere else
    let needle: Vec<u8> = (0..8000).map(|i| ((i * 31 + 7) % 251) as u8).collect();
    let at = probe
        .data
        .windows(needle.len())
        .position(|w| w == &needle[..])
        .expect("install.wim data on the device");
    let mut flaky = Flaky(device(400, 512), (at / 512) as u64 + 1);
    let id = flaky.device_identity();
    let token = SafetyEngine::confirm(
        &id,
        "win.iso",
        c.report.size_bytes,
        METHOD_EXTRACT,
        "ERASE usb:1-2",
    )
    .unwrap();
    let req = ConfirmedWrite {
        image_name: "win.iso",
        report: &c.report,
        recommendation: &c.rec,
        token: &token,
        policy: TargetPolicy::default(),
    };
    let e = create_media_extract(
        &req,
        &mut Cursor::new(UDF_JOLIET.to_vec()),
        &mut flaky,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(e.kind, WriteErrorKind::FilesystemVerification(_)),
        "{e}"
    );
    assert!(e.recovery_guidance().contains("do not use it"));
}

fn fake_tree(entries: Vec<(&str, bool, u64)>) -> Tree {
    Tree {
        kind: FsKind::Udf,
        label: "X".into(),
        entries: entries
            .into_iter()
            .map(|(p, d, s)| TreeEntry {
                path: p.into(),
                is_dir: d,
                size: s,
                extents: if d {
                    vec![]
                } else {
                    vec![Extent {
                        offset: 0,
                        len: s,
                        zero: true,
                    }]
                },
            })
            .collect(),
        warnings: vec![],
    }
}

#[test]
fn layout_planning_refuses_what_fat32_cannot_hold_before_touching_anything() {
    let blocks = (8u64 << 30) / 512;
    // a 5 GiB file: needs wimlib splitting, which is not available
    let t = fake_tree(vec![
        ("sources", true, 0),
        ("sources/install.wim", false, 5 << 30),
    ]);
    match plan_layout(&t, 6 << 30, blocks, 512).unwrap_err() {
        WriteErrorKind::Layout(m) => assert!(m.contains("wimlib") && m.contains("4 GiB"), "{m}"),
        o => panic!("{o:?}"),
    }
    // exactly 4 GiB - 1 is the last size FAT32 can store
    let ok = fake_tree(vec![("big.bin", false, 0xFFFF_FFFE)]);
    plan_layout(&ok, 4 << 30, blocks, 512).unwrap();
    let nok = fake_tree(vec![("big.bin", false, 0xFFFF_FFFF)]);
    assert!(matches!(
        plan_layout(&nok, 4 << 30, blocks, 512),
        Err(WriteErrorKind::Layout(_))
    ));
    // names FAT cannot store faithfully
    for bad in ["a:b.txt", "dir/what?.txt", "trail.", "x*y", "q\"q"] {
        let t = fake_tree(vec![(bad, false, 1)]);
        assert!(
            matches!(
                plan_layout(&t, 1, blocks, 512),
                Err(WriteErrorKind::Layout(_))
            ),
            "{bad}"
        );
    }
    // more data than the volume can hold
    let huge = fake_tree(
        (0..8)
            .map(|i| {
                (
                    Box::leak(format!("f{i}").into_boxed_str()) as &str,
                    false,
                    0xFFFF_0000u64,
                )
            })
            .collect(),
    );
    assert!(matches!(
        plan_layout(&huge, 1, (4u64 << 30) / 512, 512),
        Err(WriteErrorKind::TooLarge { .. })
    ));
    // partition is capped at the FAT32 limit used by this implementation, 1 MiB aligned
    let l = plan_layout(&t_small(), 1, (1u64 << 40) / 512, 512).unwrap();
    assert!(
        l.sectors * 512 <= 256 << 30
            && l.first_lba.is_multiple_of(2048)
            && l.sectors.is_multiple_of(2048)
    );
}

fn t_small() -> Tree {
    fake_tree(vec![("a.txt", false, 1)])
}

/// With BF_EXTRACT_DUMP=<path>, saves the whole disk so an independent FAT reader can check it.
#[test]
fn dump_for_independent_reader() {
    let Ok(path) = std::env::var("BF_EXTRACT_DUMP") else {
        return;
    };
    let _g = serial();
    let c = ctx(UDF_JOLIET);
    let mut dev = device(400, 512);
    let r = run(
        &c,
        UDF_JOLIET,
        &mut dev,
        METHOD_EXTRACT,
        &ExtractOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let a = (r.partition_first_lba * 512) as usize;
    let b = a + (r.partition_sectors * 512) as usize;
    std::fs::write(&path, &dev.data[a..b]).unwrap();
}
