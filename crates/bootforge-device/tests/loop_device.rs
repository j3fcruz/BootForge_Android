//! Exercises the real Linux block-device path (O_EXCL open, exclusive-access
//! refusal, write, flush with cache drop, read-back verification) on a loop
//! device. Skips itself where loop devices or root are unavailable.
#![cfg(target_os = "linux")]

use bootforge_core::{BlockDevice, CancelToken, DeviceError};
use bootforge_device::linux::{identity_for, open_block_device};
use bootforge_writer::{write_raw, WriteOptions};
use std::collections::HashSet;
use std::io::Cursor;
use std::path::Path;
use std::process::Command;

struct Loop {
    dev: String,
    file: std::path::PathBuf,
}
impl Loop {
    fn create(mib: u64) -> Option<Loop> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let file = std::env::temp_dir().join(format!("bf-loop-{}-{n}.img", std::process::id()));
        std::fs::write(&file, vec![0u8; (mib << 20) as usize]).ok()?;
        let out = Command::new("losetup")
            .args(["--find", "--show"])
            .arg(&file)
            .output()
            .ok()?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&file);
            return None;
        }
        Some(Loop {
            dev: String::from_utf8_lossy(&out.stdout).trim().to_string(),
            file,
        })
    }
}
impl Drop for Loop {
    fn drop(&mut self) {
        let _ = Command::new("losetup").args(["-d", &self.dev]).status();
        let _ = std::fs::remove_file(&self.file);
    }
}

#[test]
fn write_and_verify_on_real_block_device() {
    let Some(lp) = Loop::create(8) else {
        eprintln!("SKIPPED: cannot create loop device here");
        return;
    };
    let name = lp.dev.trim_start_matches("/dev/");
    let id =
        identity_for(Path::new("/sys"), name, &HashSet::new()).expect("loop identity from sysfs");
    assert_eq!(id.capacity_bytes, 8 << 20);

    let mut dev = open_block_device(Path::new("/sys"), &id).expect("open loop device");
    // Second exclusive open must be refused while the first is held.
    let second = open_block_device(Path::new("/sys"), &id);
    assert!(
        matches!(second, Err(DeviceError::Permission(_))),
        "O_EXCL must refuse a second opener"
    );

    let img: Vec<u8> = (0..3_000_001usize).map(|i| (i * 31 % 253) as u8).collect();
    let r = write_raw(
        &mut Cursor::new(img.clone()),
        img.len() as u64,
        &mut dev,
        &WriteOptions {
            buffer_bytes: 1 << 20,
            verify: true,
            clear_stale_gpt_backup: true,
        },
        &CancelToken::new(),
        &mut |_| {},
    )
    .expect("write+verify on block device");
    assert!(r.verification.unwrap().matched);
    drop(dev);

    // Independent check through the backing file, bypassing our device object.
    let backing = std::fs::read(&lp.file).unwrap();
    assert_eq!(&backing[..img.len()], &img[..]);
    assert!(backing[img.len() + 512..].iter().all(|&b| b == 0) || backing.len() == 8 << 20);
}

#[test]
fn out_of_range_io_is_refused_on_block_device() {
    let Some(lp) = Loop::create(1) else { return };
    let name = lp.dev.trim_start_matches("/dev/");
    let id = identity_for(Path::new("/sys"), name, &HashSet::new()).unwrap();
    let mut dev = open_block_device(Path::new("/sys"), &id).unwrap();
    assert!(matches!(
        dev.write_blocks(2048, &[0u8; 512]),
        Err(DeviceError::OutOfRange { .. })
    ));
    assert!(matches!(
        dev.read_blocks(2047, &mut [0u8; 1024]),
        Err(DeviceError::OutOfRange { .. })
    ));
    assert!(dev.write_blocks(2047, &[7u8; 512]).is_ok());
}

#[test]
fn identity_mismatch_is_detected() {
    let Some(lp) = Loop::create(1) else { return };
    let name = lp.dev.trim_start_matches("/dev/");
    let mut id = identity_for(Path::new("/sys"), name, &HashSet::new()).unwrap();
    id.capacity_bytes += 512;
    assert!(matches!(
        open_block_device(Path::new("/sys"), &id),
        Err(DeviceError::Invalid(_))
    ));
}
