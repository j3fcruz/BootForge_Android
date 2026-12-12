use super::*;
use bootforge_core::{ConnectionType, DeviceIdentity, MemDevice};
use bootforge_image::{inspect_image, recommend};
use std::io::Cursor;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// One destructive operation per process (Safety Engine rule): serialise tests using `create_media`.
pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| ((i * 7 + i / 251) % 256) as u8).collect()
}

fn opts(buf: usize) -> WriteOptions {
    WriteOptions {
        buffer_bytes: buf,
        verify: true,
        clear_stale_gpt_backup: true,
    }
}

#[test]
fn writes_and_verifies_unaligned_image() {
    let img = pattern(100_003);
    let mut dev = MemDevice::new(1 << 20, 512);
    let mut seen = vec![];
    let r = write_raw(
        &mut Cursor::new(img.clone()),
        img.len() as u64,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |p| seen.push(p),
    )
    .unwrap();
    assert_eq!(&dev.data[..img.len()], &img[..]);
    assert!(
        dev.data[img.len()..100_352].iter().all(|&b| b == 0),
        "tail of last block is zero padded"
    );
    assert!(dev.flushed);
    let v = r.verification.unwrap();
    assert!(v.matched);
    assert_eq!(r.source_sha256, v.actual_sha256);
    assert_eq!(r.image_bytes, 100_003);
    // progress is monotonic within the writing phase and ends with Done
    let w: Vec<_> = seen
        .iter()
        .filter(|p| p.phase == Phase::Writing)
        .map(|p| p.done_bytes)
        .collect();
    assert!(w.windows(2).all(|x| x[0] <= x[1]));
    assert_eq!(seen.last().unwrap().phase, Phase::Done);
    assert!(seen.iter().any(|p| p.phase == Phase::Flushing));
    assert!(seen.iter().any(|p| p.phase == Phase::Verifying));
}

#[test]
fn works_with_4k_blocks_and_odd_buffer_sizes() {
    let img = pattern(50_000);
    for buf in [1usize, 4097, 8192, 1 << 20] {
        let mut dev = MemDevice::new(1 << 20, 4096);
        let r = write_raw(
            &mut Cursor::new(img.clone()),
            50_000,
            &mut dev,
            &opts(buf),
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(&dev.data[..50_000], &img[..]);
        assert_eq!(r.buffer_bytes % 4096, 0);
        assert!(r.verification.unwrap().matched);
    }
}

#[test]
fn rejects_too_large_image_before_writing() {
    let img = pattern(2048);
    let mut dev = MemDevice::new(1024, 512);
    let e = write_raw(
        &mut Cursor::new(img),
        2048,
        &mut dev,
        &opts(512),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::TooLarge { .. }));
    assert!(!e.target_modified);
    assert!(dev.data.iter().all(|&b| b == 0));
}

#[test]
fn exact_capacity_image_fits() {
    let img = pattern(8192);
    let mut dev = MemDevice::new(8192, 512);
    write_raw(
        &mut Cursor::new(img.clone()),
        8192,
        &mut dev,
        &opts(1024),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(dev.data, img);
}

#[test]
fn cancellation_mid_write_reports_partial_state() {
    let img = pattern(64 * 1024);
    let mut dev = MemDevice::new(1 << 20, 512);
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let mut calls = 0;
    let e = write_raw(
        &mut Cursor::new(img),
        64 * 1024,
        &mut dev,
        &opts(4096),
        &cancel,
        &mut |p| {
            if p.phase == Phase::Writing {
                calls += 1;
                if calls == 4 {
                    c2.cancel();
                }
            }
        },
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::Cancelled));
    assert!(e.target_modified);
    assert_eq!(e.bytes_written, 3 * 4096);
    assert!(e.recovery_guidance().contains("NOT be considered bootable"));
}

#[test]
fn disconnect_mid_write_is_propagated() {
    let img = pattern(64 * 1024);
    let mut dev = MemDevice::new(1 << 20, 512);
    dev.fail_writes_after_lba = Some(40); // 20 KiB
    let e = write_raw(
        &mut Cursor::new(img),
        64 * 1024,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Device(DeviceError::Disconnected)
    ));
    assert!(e.target_modified);
    assert!(e.bytes_written < 64 * 1024);
    assert!(e.recovery_guidance().contains("Reconnect"));
}

#[test]
fn write_protected_reported() {
    let mut dev = MemDevice::new(1 << 16, 512);
    dev.write_protected = true;
    let e = write_raw(
        &mut Cursor::new(pattern(4096)),
        4096,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Device(DeviceError::WriteProtected)
    ));
    assert!(e.recovery_guidance().contains("write-protect"));
}

/// Device that silently corrupts one byte on write (bit rot / bad flash).
struct Corrupting(MemDevice, u64);
impl BlockDevice for Corrupting {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        self.0.capacity_bytes()
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        self.0.logical_block_size()
    }
    fn read_blocks(&mut self, l: u64, b: &mut [u8]) -> Result<usize, DeviceError> {
        self.0.read_blocks(l, b)
    }
    fn write_blocks(&mut self, l: u64, d: &[u8]) -> Result<usize, DeviceError> {
        let n = self.0.write_blocks(l, d)?;
        let off = self.1 as usize;
        let start = (l * 512) as usize;
        if off >= start && off < start + d.len() {
            self.0.data[off] ^= 0x01;
        }
        Ok(n)
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        self.0.flush()
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.0.device_identity()
    }
}

#[test]
fn verification_catches_silent_corruption() {
    let img = pattern(32 * 1024);
    let mut dev = Corrupting(MemDevice::new(1 << 20, 512), 20_000);
    let e = write_raw(
        &mut Cursor::new(img),
        32 * 1024,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(e.recovery_guidance().contains("do not use it"));
    match e.kind {
        WriteErrorKind::VerificationFailed(r) => {
            assert_eq!(r.first_mismatch, Some(20_000));
            assert!(!r.matched);
        }
        other => panic!("unexpected {other:?}"),
    }
}

/// Device that only accepts one block per call (legal short writes).
struct Dribble(MemDevice);
impl BlockDevice for Dribble {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        self.0.capacity_bytes()
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        self.0.logical_block_size()
    }
    fn read_blocks(&mut self, l: u64, b: &mut [u8]) -> Result<usize, DeviceError> {
        self.0.read_blocks(l, b)
    }
    fn write_blocks(&mut self, l: u64, d: &[u8]) -> Result<usize, DeviceError> {
        self.0.write_blocks(l, &d[..512.min(d.len())])
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        self.0.flush()
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.0.device_identity()
    }
}

#[test]
fn short_writes_are_completed_not_lost() {
    let img = pattern(10_000);
    let mut dev = Dribble(MemDevice::new(1 << 16, 512));
    write_raw(
        &mut Cursor::new(img.clone()),
        10_000,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(&dev.0.data[..10_000], &img[..]);
}

struct ZeroWrite(MemDevice);
impl BlockDevice for ZeroWrite {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        self.0.capacity_bytes()
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        self.0.logical_block_size()
    }
    fn read_blocks(&mut self, l: u64, b: &mut [u8]) -> Result<usize, DeviceError> {
        self.0.read_blocks(l, b)
    }
    fn write_blocks(&mut self, _: u64, _: &[u8]) -> Result<usize, DeviceError> {
        Ok(0)
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.0.device_identity()
    }
}

#[test]
fn zero_progress_write_is_an_error_not_a_hang() {
    let mut dev = ZeroWrite(MemDevice::new(1 << 16, 512));
    let e = write_raw(
        &mut Cursor::new(pattern(4096)),
        4096,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Device(DeviceError::Protocol(_))
    ));
}

#[test]
fn truncated_source_is_detected() {
    // claims 8192 bytes but only 4096 available
    let mut dev = MemDevice::new(1 << 16, 512);
    let e = write_raw(
        &mut Cursor::new(pattern(4096)),
        8192,
        &mut dev,
        &opts(2048),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::Source(_)));
}

#[test]
fn stale_gpt_backup_is_cleared_but_image_untouched() {
    let img = pattern(4096);
    let mut dev = MemDevice::new(1 << 20, 512);
    let n = dev.data.len();
    dev.data[n - 512..].fill(0xEE); // stale backup header
    dev.data[8192..8200].fill(0xDD); // unrelated middle data stays
    write_raw(
        &mut Cursor::new(img.clone()),
        4096,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(dev.data[n - 512..].iter().all(|&b| b == 0));
    assert_eq!(&dev.data[..4096], &img[..]);
    assert_eq!(dev.data[8192], 0xDD);
    // disabling leaves it alone
    let mut dev = MemDevice::new(1 << 20, 512);
    dev.data[n - 512..].fill(0xEE);
    let mut o = opts(4096);
    o.clear_stale_gpt_backup = false;
    write_raw(
        &mut Cursor::new(img),
        4096,
        &mut dev,
        &o,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(dev.data[n - 1], 0xEE);
}

#[test]
fn tail_clear_never_overwrites_image_data() {
    // image nearly fills the device; tail region overlaps image end
    let img = pattern((1 << 16) - 512);
    let mut dev = MemDevice::new(1 << 16, 512);
    write_raw(
        &mut Cursor::new(img.clone()),
        img.len() as u64,
        &mut dev,
        &opts(4096),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(&dev.data[..img.len()], &img[..]);
}

// -------- create_media orchestration --------

fn usb_identity(path: &str, serial: &str, cap: u64) -> DeviceIdentity {
    DeviceIdentity {
        path: path.into(),
        vendor: "Acme".into(),
        model: "Stick".into(),
        serial: Some(serial.into()),
        vendor_id: Some(1),
        product_id: Some(2),
        capacity_bytes: cap,
        logical_block_size: 512,
        connection: ConnectionType::Usb,
        removable: true,
        is_system: false,
    }
}

fn hybrid_linux_iso() -> Vec<u8> {
    // Minimal valid ISO9660 with hybrid MBR and a casper directory.
    let mut img = vec![0u8; 64 * 2048];
    img[446 + 4] = 0x17;
    img[446 + 12..446 + 16].copy_from_slice(&(64u32 * 4).to_le_bytes());
    img[510] = 0x55;
    img[511] = 0xAA;
    let s = 16 * 2048;
    img[s] = 1;
    img[s + 1..s + 6].copy_from_slice(b"CD001");
    img[s + 40..s + 45].copy_from_slice(b"LINUX");
    img[s + 80..s + 84].copy_from_slice(&64u32.to_le_bytes());
    img[s + 128..s + 130].copy_from_slice(&2048u16.to_le_bytes());
    // root dir at sector 20 containing one directory "CASPER"
    let root = [s + 156, 20u32 as usize];
    img[root[0]] = 34;
    img[root[0] + 2..root[0] + 6].copy_from_slice(&20u32.to_le_bytes());
    img[root[0] + 10..root[0] + 14].copy_from_slice(&2048u32.to_le_bytes());
    img[root[0] + 25] = 2;
    img[root[0] + 32] = 1;
    let d = 20 * 2048;
    let mut p = d;
    let mut rec = |name: &[u8], ext: u32, dir: bool, img: &mut Vec<u8>| {
        let mut l = 33 + name.len();
        l += l % 2;
        img[p] = l as u8;
        img[p + 2..p + 6].copy_from_slice(&ext.to_le_bytes());
        img[p + 10..p + 14].copy_from_slice(&2048u32.to_le_bytes());
        img[p + 25] = if dir { 2 } else { 0 };
        img[p + 32] = name.len() as u8;
        img[p + 33..p + 33 + name.len()].copy_from_slice(name);
        p += l;
    };
    rec(&[0], 20, true, &mut img);
    rec(&[1], 20, true, &mut img);
    rec(b"CASPER", 21, true, &mut img);
    img[18 * 2048] = 255;
    img[18 * 2048 + 1..18 * 2048 + 6].copy_from_slice(b"CD001");
    img
}

#[test]
fn create_media_happy_path_and_identity_binding() {
    let _g = serial();
    let bytes = hybrid_linux_iso();
    let report = inspect_image(&mut Cursor::new(bytes.clone())).unwrap();
    let rec = recommend(&report);
    assert!(rec.executable, "{:?} {:?}", rec, report.warnings);

    let mut dev = MemDevice::new(1 << 20, 512);
    dev.identity = usb_identity("usb:1-2", "SER1", 1 << 20);
    let id = dev.device_identity();
    let token = SafetyEngine::confirm(
        &id,
        "linux.iso",
        report.size_bytes,
        "RawWrite",
        "ERASE usb:1-2",
    )
    .unwrap();
    let req = ConfirmedWrite {
        image_name: "linux.iso",
        report: &report,
        recommendation: &rec,
        token: &token,
        policy: TargetPolicy::default(),
    };
    let r = create_media(
        &req,
        &mut Cursor::new(bytes.clone()),
        &mut dev,
        &WriteOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(r.verification.unwrap().matched);
    assert_eq!(&dev.data[..bytes.len()], &bytes[..]);

    // a different physical device (same path, different serial) is refused with no writes
    let mut other = MemDevice::new(1 << 20, 512);
    other.identity = usb_identity("usb:1-2", "SER2", 1 << 20);
    let e = create_media(
        &req,
        &mut Cursor::new(bytes.clone()),
        &mut other,
        &WriteOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Preflight(SafetyError::IdentityChanged)
    ));
    assert!(!e.target_modified);
    assert!(other.data.iter().all(|&b| b == 0));
}

#[test]
fn create_media_refuses_system_internal_and_nonraw_images() {
    let _g = serial();
    let bytes = hybrid_linux_iso();
    let report = inspect_image(&mut Cursor::new(bytes.clone())).unwrap();
    let rec = recommend(&report);

    let mut dev = MemDevice::new(1 << 20, 512);
    let mut id = usb_identity("sda", "S", 1 << 20);
    id.is_system = true;
    dev.identity = id.clone();
    let token =
        SafetyEngine::confirm(&id, "x.iso", report.size_bytes, "RawWrite", "ERASE sda").unwrap();
    let req = ConfirmedWrite {
        image_name: "x.iso",
        report: &report,
        recommendation: &rec,
        token: &token,
        policy: TargetPolicy::default(),
    };
    let e = create_media(
        &req,
        &mut Cursor::new(bytes.clone()),
        &mut dev,
        &WriteOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        WriteErrorKind::Preflight(SafetyError::SystemDevice)
    ));
    assert!(dev.data.iter().all(|&b| b == 0));

    // image that needs extraction cannot be raw written
    let nonraw = Recommendation {
        profile: None,
        method: Some(CreationMethod::IsoExtract),
        executable: false,
        reasons: vec!["needs extraction".into()],
    };
    let mut dev = MemDevice::new(1 << 20, 512);
    dev.identity = usb_identity("usb:1-2", "S", 1 << 20);
    let id = dev.device_identity();
    let token = SafetyEngine::confirm(&id, "x.iso", report.size_bytes, "RawWrite", "ERASE usb:1-2")
        .unwrap();
    let req = ConfirmedWrite {
        image_name: "x.iso",
        report: &report,
        recommendation: &nonraw,
        token: &token,
        policy: TargetPolicy::default(),
    };
    let e = create_media(
        &req,
        &mut Cursor::new(bytes),
        &mut dev,
        &WriteOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, WriteErrorKind::UnsupportedMethod(_)));
    assert!(dev.data.iter().all(|&b| b == 0));
}
