use bootforge_core::{BlockDevice, CancelToken, DeviceError};
use bootforge_usb_protocol::mock::{Faults, MockBotTarget};
use bootforge_usb_protocol::{BotConfig, ScsiBlockDevice, UsbInfo};
use bootforge_writer::{write_raw, WriteErrorKind, WriteOptions};
use std::io::Cursor;
use std::time::Duration;

fn cfg() -> BotConfig {
    BotConfig {
        retry_delay: Duration::ZERO,
        max_transfer_bytes: 4096,
        ..BotConfig::default()
    }
}
fn info() -> UsbInfo {
    UsbInfo {
        path: "usb:1-2".into(),
        vendor_id: 0x1234,
        product_id: 0xABCD,
        serial: Some("SER42".into()),
    }
}
fn open(t: MockBotTarget) -> ScsiBlockDevice<MockBotTarget> {
    ScsiBlockDevice::open(t, info(), cfg()).unwrap()
}
fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 13 % 253) as u8).collect()
}

#[test]
fn open_reports_identity_and_capacity() {
    let dev = open(MockBotTarget::new(1 << 20, 512));
    let id = dev.device_identity();
    assert_eq!(id.vendor, "ACME");
    assert_eq!(id.model, "MockStick");
    assert_eq!(id.serial.as_deref(), Some("SER42"));
    assert_eq!((id.vendor_id, id.product_id), (Some(0x1234), Some(0xABCD)));
    assert_eq!(dev.capacity_bytes().unwrap(), 1 << 20);
    assert_eq!(dev.logical_block_size().unwrap(), 512);
    assert!(dev.inquiry().removable);
}

#[test]
fn read_write_roundtrip_chunked_across_commands() {
    let mut dev = open(MockBotTarget::new(1 << 20, 512));
    let data = pattern(40_960); // 10 commands at 4 KiB
    assert_eq!(dev.write_blocks(8, &data).unwrap(), data.len());
    let mut back = vec![0u8; data.len()];
    assert_eq!(dev.read_blocks(8, &mut back).unwrap(), data.len());
    assert_eq!(back, data);
    dev.flush().unwrap();
    let t = dev.into_transport();
    assert_eq!(&t.storage[8 * 512..8 * 512 + data.len()], &data[..]);
    assert_eq!(t.opcodes.iter().filter(|&&o| o == 0x2A).count(), 10);
    assert_eq!(t.reset_count, 0);
}

#[test]
fn works_with_4k_native_blocks() {
    let mut dev = open(MockBotTarget::new(1 << 20, 4096));
    assert_eq!(dev.logical_block_size().unwrap(), 4096);
    let data = pattern(8192);
    dev.write_blocks(3, &data).unwrap();
    let mut b = vec![0u8; 8192];
    dev.read_blocks(3, &mut b).unwrap();
    assert_eq!(b, data);
}

#[test]
fn out_of_range_and_misaligned_rejected_without_any_command() {
    let mut dev = open(MockBotTarget::new(8192, 512));
    let before = dev.transport().opcodes.len();
    assert!(matches!(
        dev.write_blocks(16, &[0u8; 512]),
        Err(DeviceError::OutOfRange { .. })
    ));
    assert!(matches!(
        dev.write_blocks(15, &[0u8; 1024]),
        Err(DeviceError::OutOfRange { .. })
    ));
    assert!(matches!(
        dev.write_blocks(0, &[0u8; 100]),
        Err(DeviceError::Misaligned { .. })
    ));
    assert!(matches!(
        dev.read_blocks(u64::MAX, &mut [0u8; 512]),
        Err(DeviceError::OutOfRange { .. })
    ));
    assert_eq!(
        dev.transport().opcodes.len(),
        before,
        "no SCSI command may be sent for invalid requests"
    );
}

#[test]
fn unit_attention_and_not_ready_are_retried() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        unit_attention_on_first_command: true,
        not_ready_count: 3,
        ..Faults::default()
    });
    let dev = open(t);
    assert_eq!(dev.capacity_bytes().unwrap(), 1 << 16);
}

#[test]
fn not_ready_forever_fails_after_bounded_retries() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        not_ready_count: 1000,
        ..Faults::default()
    });
    match ScsiBlockDevice::open(t, info(), cfg()) {
        Err(DeviceError::Media(_)) => {}
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("should not open"),
    }
}

#[test]
fn write_protect_reported() {
    let mut t = MockBotTarget::new(1 << 16, 512);
    t.write_protected = true;
    let mut dev = open(t);
    assert!(matches!(
        dev.write_blocks(0, &[1u8; 512]),
        Err(DeviceError::WriteProtected)
    ));
    assert!(dev.transport().storage.iter().all(|&b| b == 0));
}

#[test]
fn csw_stall_is_cleared_and_retried() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        stall_csw_once: true,
        ..Faults::default()
    });
    let mut dev = open(t);
    dev.write_blocks(0, &[7u8; 512]).unwrap();
    assert_eq!(dev.transport().storage[0], 7);
    assert_eq!(
        dev.transport().reset_count,
        0,
        "a single CSW stall needs only a halt clear"
    );
}

#[test]
fn data_in_stall_then_failed_csw_yields_media_error() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        stall_read_data_once: true,
        ..Faults::default()
    });
    let mut dev = open(t);
    let mut b = [0u8; 512];
    assert!(matches!(
        dev.read_blocks(0, &mut b),
        Err(DeviceError::Media(_))
    ));
    // device remains usable afterwards
    assert!(dev.read_blocks(0, &mut b).is_ok());
}

#[test]
fn bad_csw_tag_triggers_reset_recovery() {
    let mut dev = open(MockBotTarget::new(1 << 16, 512));
    dev.transport_mut().faults.bad_csw_tag_once = true;
    let r = dev.write_blocks(0, &[1u8; 512]);
    assert!(matches!(r, Err(DeviceError::Protocol(_))));
    assert_eq!(dev.transport().reset_count, 1);
    assert!(
        dev.write_blocks(0, &[1u8; 512]).is_ok(),
        "device usable after recovery"
    );
}

#[test]
fn phase_error_triggers_reset_recovery() {
    let mut dev = open(MockBotTarget::new(1 << 16, 512));
    dev.transport_mut().faults.phase_error_once = true;
    let r = dev.read_blocks(0, &mut [0u8; 512]);
    assert!(matches!(r, Err(DeviceError::Protocol(m)) if m.contains("phase")));
    assert_eq!(dev.transport().reset_count, 1);
}

#[test]
fn disconnect_is_detected_and_sticky() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        disconnect_after_commands: Some(12),
        ..Faults::default()
    });
    let mut dev = open(t);
    let mut res = Ok(0);
    for _ in 0..20 {
        res = dev.write_blocks(0, &[1u8; 512]);
        if res.is_err() {
            break;
        }
    }
    assert!(matches!(res, Err(DeviceError::Disconnected)));
    assert!(dev.is_disconnected());
    let n = dev.transport().opcodes.len();
    assert!(matches!(
        dev.read_blocks(0, &mut [0u8; 512]),
        Err(DeviceError::Disconnected)
    ));
    assert!(matches!(dev.flush(), Err(DeviceError::Disconnected)));
    assert_eq!(
        dev.transport().opcodes.len(),
        n,
        "no commands after disconnect"
    );
}

#[test]
fn hung_write_times_out_with_recovery_then_gives_up() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        hang_on_write_lba: Some(4),
        ..Faults::default()
    });
    let mut dev = open(t);
    let r = dev.write_blocks(4, &[1u8; 512]);
    assert!(matches!(r, Err(DeviceError::Timeout(_))), "{r:?}");
    assert!(dev.transport().reset_count >= 1);
    assert!(dev.take_log().iter().any(|l| l.contains("retrying")));
}

#[test]
fn sync_cache_unsupported_is_tolerated_and_recorded() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        no_sync_cache: true,
        ..Faults::default()
    });
    let mut dev = open(t);
    dev.flush().unwrap();
    assert!(!dev.supports_sync_cache());
    assert!(dev
        .take_log()
        .iter()
        .any(|l| l.contains("SYNCHRONIZE CACHE not supported")));
    dev.flush().unwrap();
}

#[test]
fn capacity16_path_for_large_devices() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        force_capacity16: true,
        ..Faults::default()
    });
    let mut dev = open(t);
    assert_eq!(dev.capacity_bytes().unwrap(), 1 << 16);
    let data = pattern(2048);
    dev.write_blocks(2, &data).unwrap();
    let mut b = vec![0u8; 2048];
    dev.read_blocks(2, &mut b).unwrap();
    assert_eq!(b, data);
    let t = dev.into_transport();
    assert!(t.opcodes.contains(&0x9E) && t.opcodes.contains(&0x8A) && t.opcodes.contains(&0x88));
    assert!(!t.opcodes.contains(&0x2A));
}

#[test]
fn rejects_odd_block_size_and_non_disk_devices() {
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        report_block_size: Some(520),
        ..Faults::default()
    });
    assert!(matches!(
        ScsiBlockDevice::open(t, info(), cfg()),
        Err(DeviceError::Invalid(_))
    ));
    let t = MockBotTarget::new(1 << 16, 512).with_faults(Faults {
        device_type: 5,
        ..Faults::default()
    }); // CD-ROM
    assert!(
        matches!(ScsiBlockDevice::open(t, info(), cfg()), Err(DeviceError::Invalid(m)) if m.contains("direct-access"))
    );
}

#[test]
fn full_image_write_and_verify_through_bot() {
    let img = pattern(300_001);
    let mut dev = open(MockBotTarget::new(1 << 20, 512));
    let r = write_raw(
        &mut Cursor::new(img.clone()),
        img.len() as u64,
        &mut dev,
        &WriteOptions {
            buffer_bytes: 64 * 1024,
            ..WriteOptions::default()
        },
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(r.verification.unwrap().matched);
    assert_eq!(&dev.transport().storage[..img.len()], &img[..]);
    assert_eq!(bootforge_verify::sha256_bytes(&img), r.source_sha256);
}

#[test]
fn unplug_during_image_write_surfaces_as_disconnected() {
    let img = pattern(300_000);
    let t = MockBotTarget::new(1 << 20, 512).with_faults(Faults {
        disconnect_after_commands: Some(25),
        ..Faults::default()
    });
    let mut dev = open(t);
    let e = write_raw(
        &mut Cursor::new(img.clone()),
        img.len() as u64,
        &mut dev,
        &WriteOptions::default(),
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        matches!(e.kind, WriteErrorKind::Device(DeviceError::Disconnected)),
        "{e}"
    );
    assert!(e.target_modified);
    assert!(e.recovery_guidance().contains("Reconnect"));
}

#[test]
fn write_protect_state_is_read_from_mode_sense_before_any_write() {
    // writable drive
    let d = open(MockBotTarget::new(2 << 20, 512));
    assert_eq!(d.write_protected(), Some(false));
    // write-protected drive: known before the first write, not discovered by a failed write
    let mut t = MockBotTarget::new(2 << 20, 512);
    t.write_protected = true;
    let mut d = open(t);
    assert_eq!(d.write_protected(), Some(true));
    assert!(d.write_blocks(0, &vec![1u8; 512]).is_err());
    // drive without MODE SENSE: state is UNKNOWN (None), never assumed writable
    let mut t = MockBotTarget::new(2 << 20, 512);
    t.faults.no_mode_sense = true;
    let mut d = open(t);
    assert_eq!(d.write_protected(), None);
    assert!(d
        .take_log()
        .iter()
        .any(|l| l.contains("write-protect state unknown")));
    // and such a drive is still usable
    d.write_blocks(0, &vec![7u8; 512]).unwrap();
}

#[test]
fn mode_sense_header_parsing() {
    use bootforge_usb_protocol::scsi::parse_mode_sense_6_write_protect as p;
    assert_eq!(p(&[3, 0, 0x80, 0]), Some(true));
    assert_eq!(p(&[3, 0, 0x00, 0]), Some(false));
    assert_eq!(p(&[3, 0, 0x10, 0]), Some(false), "only the WP bit counts");
    assert_eq!(
        p(&[3, 0, 0x80]),
        None,
        "short response is unknown, not writable"
    );
}
