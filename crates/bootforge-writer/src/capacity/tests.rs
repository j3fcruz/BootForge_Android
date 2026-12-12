use super::*;
use crate::tests::serial;
use bootforge_core::{ConnectionType, DeviceIdentity};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Genuine,
    /// Addresses beyond the real size wrap onto the start of the chip.
    Wrap,
    /// Writes beyond the real size are dropped; reads return zeros.
    Discard,
}

struct Drive {
    kind: Kind,
    reported: u64,
    real: u64,
    bs: u32,
    mem: Vec<u8>,
    serial: Option<String>,
    fail_write_at: Option<u64>,
    writes: u64,
    cancel_after_writes: Option<(u64, CancelToken)>,
}

impl Drive {
    fn new(kind: Kind, reported: u64, real: u64) -> Self {
        Self {
            kind,
            reported,
            real,
            bs: 512,
            mem: vec![0; real as usize],
            serial: Some("SN1".into()),
            fail_write_at: None,
            writes: 0,
            cancel_after_writes: None,
        }
    }
    fn identity(&self) -> DeviceIdentity {
        DeviceIdentity {
            path: "usb:cap".into(),
            vendor: "Acme".into(),
            model: "Stick".into(),
            serial: self.serial.clone(),
            vendor_id: Some(1),
            product_id: Some(2),
            capacity_bytes: self.reported,
            logical_block_size: self.bs,
            connection: ConnectionType::Usb,
            removable: true,
            is_system: false,
        }
    }
}

impl BlockDevice for Drive {
    fn capacity_bytes(&self) -> Result<u64, DeviceError> {
        Ok(self.reported)
    }
    fn logical_block_size(&self) -> Result<u32, DeviceError> {
        Ok(self.bs)
    }
    fn read_blocks(&mut self, lba: u64, buf: &mut [u8]) -> Result<usize, DeviceError> {
        for (i, b) in buf.chunks_exact_mut(self.bs as usize).enumerate() {
            let addr = (lba + i as u64) * self.bs as u64;
            if addr < self.real {
                b.copy_from_slice(&self.mem[addr as usize..addr as usize + self.bs as usize]);
            } else if self.kind == Kind::Wrap {
                let a = (addr % self.real) as usize;
                b.copy_from_slice(&self.mem[a..a + self.bs as usize]);
            } else {
                b.fill(0);
            }
        }
        Ok(buf.len())
    }
    fn write_blocks(&mut self, lba: u64, data: &[u8]) -> Result<usize, DeviceError> {
        self.writes += 1;
        if let Some((n, c)) = &self.cancel_after_writes {
            if self.writes >= *n {
                c.cancel();
            }
        }
        if self.fail_write_at.is_some_and(|f| lba >= f) {
            return Err(DeviceError::Media("write failed".into()));
        }
        for (i, b) in data.chunks_exact(self.bs as usize).enumerate() {
            let addr = (lba + i as u64) * self.bs as u64;
            if addr < self.real {
                self.mem[addr as usize..addr as usize + self.bs as usize].copy_from_slice(b);
            } else if self.kind == Kind::Wrap {
                let a = (addr % self.real) as usize;
                self.mem[a..a + self.bs as usize].copy_from_slice(b);
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> Result<(), DeviceError> {
        Ok(())
    }
    fn device_identity(&self) -> DeviceIdentity {
        self.identity()
    }
}

const MIB: u64 = 1 << 20;

fn token(d: &Drive) -> ConfirmationToken {
    let id = d.identity();
    SafetyEngine::confirm(
        &id,
        CAPACITY_TEST_NAME,
        id.capacity_bytes,
        METHOD_CAPACITY_TEST,
        &SafetyEngine::confirmation_phrase(&id),
    )
    .unwrap()
}

fn run(
    d: &mut Drive,
    mode: TestMode,
    policy: TargetPolicy,
) -> Result<CapacityReport, CapacityError> {
    let t = token(d);
    let mut o = CapacityOptions::new(mode, 0x1234);
    o.buffer_bytes = 64 * 1024;
    o.quick_chunk_bytes = 64 * 1024;
    o.quick_samples = 32;
    run_capacity_test(
        &ConfirmedCapacityTest { token: &t, policy },
        d,
        &o,
        &CancelToken::new(),
        &mut |_| {},
    )
}

#[test]
fn block_pattern_is_deterministic_tagged_and_position_specific() {
    let (mut a, mut b, mut c) = (vec![0u8; 512], vec![0u8; 512], vec![0u8; 512]);
    fill_block(7, 100, &mut a);
    fill_block(7, 100, &mut b);
    fill_block(7, 101, &mut c);
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(tag_of(7, &a), Some(100));
    assert_eq!(
        tag_of(8, &a),
        None,
        "another run's pattern is not recognised"
    );
    assert_eq!(tag_of(7, &[0u8; 512]), None);
}

#[test]
fn genuine_drive_full_test_is_verified_and_cleared_afterwards() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 8 * MIB, 8 * MIB);
    let r = run(&mut d, TestMode::Full, TargetPolicy::default()).unwrap();
    assert_eq!(r.verdict, Verdict::VerifiedFull);
    assert_eq!(r.first_bad_lba, None);
    assert_eq!(r.bytes_tested, 8 * MIB);
    assert!(
        d.mem[..MIB as usize].iter().all(|&b| b == 0),
        "head is cleared"
    );
    assert!(
        d.mem[(7 * MIB) as usize..].iter().all(|&b| b == 0),
        "tail is cleared"
    );
}

#[test]
fn wrapping_counterfeit_is_found_and_real_size_is_exact() {
    let _g = serial();
    let mut d = Drive::new(Kind::Wrap, 32 * MIB, 8 * MIB);
    let r = run(&mut d, TestMode::Full, TargetPolicy::default()).unwrap();
    assert_eq!(r.verdict, Verdict::CapacityMismatch);
    assert_eq!(r.failure, Some(Failure::Wrapped));
    assert_eq!(r.real_bytes, Some(8 * MIB));
    assert_eq!(r.first_bad_lba, Some(8 * MIB / 512));
}

#[test]
fn dropping_counterfeit_is_found_and_real_size_is_exact() {
    let _g = serial();
    let mut d = Drive::new(Kind::Discard, 32 * MIB, 5 * MIB + 512 * 3);
    let r = run(&mut d, TestMode::Full, TargetPolicy::default()).unwrap();
    assert_eq!(r.verdict, Verdict::CapacityMismatch);
    assert_eq!(r.failure, Some(Failure::NotStored));
    assert_eq!(r.real_bytes, Some(5 * MIB + 512 * 3));
}

#[test]
fn real_size_that_is_not_a_round_number_is_still_exact() {
    let _g = serial();
    let mut d = Drive::new(Kind::Wrap, 64 * MIB, 29 * MIB + 512 * 17);
    let r = run(&mut d, TestMode::Full, TargetPolicy::default()).unwrap();
    assert_eq!(r.real_bytes, Some(29 * MIB + 512 * 17));
}

#[test]
fn quick_test_on_a_genuine_drive_never_claims_more_than_no_problem_found() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 64 * MIB, 64 * MIB);
    let r = run(&mut d, TestMode::Quick, TargetPolicy::default()).unwrap();
    assert_eq!(r.verdict, Verdict::NoProblemInSample);
    assert!(
        r.bytes_tested < 64 * MIB,
        "a quick test samples, it does not cover the drive"
    );
}

#[test]
fn quick_test_finds_a_dropping_counterfeit_and_brackets_the_real_size() {
    let _g = serial();
    let real = 10 * MIB;
    let mut d = Drive::new(Kind::Discard, 64 * MIB, real);
    let r = run(&mut d, TestMode::Quick, TargetPolicy::default()).unwrap();
    assert_eq!(r.verdict, Verdict::CapacityMismatch);
    assert_eq!(
        r.real_bytes, None,
        "a sampled test does not claim an exact size"
    );
    let (lo, hi) = r.real_bytes_range.unwrap();
    assert!(
        lo <= real && real < hi,
        "real size {real} must lie in {lo}..{hi}"
    );
}

#[test]
fn quick_test_never_returns_the_conclusive_verdict() {
    let _g = serial();
    // Whether or not sampling happens to catch an address-wrapping drive, it must not say "verified".
    let mut d = Drive::new(Kind::Wrap, 64 * MIB, 16 * MIB);
    let r = run(&mut d, TestMode::Quick, TargetPolicy::default()).unwrap();
    assert_ne!(r.verdict, Verdict::VerifiedFull);
}

#[test]
fn drive_without_serial_is_refused_unless_the_policy_allows_it() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 4 * MIB, 4 * MIB);
    d.serial = None;
    let t = {
        let id = d.identity();
        SafetyEngine::confirm(
            &id,
            CAPACITY_TEST_NAME,
            id.capacity_bytes,
            METHOD_CAPACITY_TEST,
            &SafetyEngine::confirmation_phrase(&id),
        )
        .unwrap()
    };
    let o = CapacityOptions::new(TestMode::Full, 1);
    let e = run_capacity_test(
        &ConfirmedCapacityTest {
            token: &t,
            policy: TargetPolicy::default(),
        },
        &mut d,
        &o,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, CapacityErrorKind::Preflight(_)));
    assert!(!e.target_modified);
    assert_eq!(d.writes, 0, "nothing was written");
    let policy = TargetPolicy {
        allow_unserialed: true,
        ..TargetPolicy::default()
    };
    assert!(run(&mut d, TestMode::Full, policy).is_ok());
}

#[test]
fn confirmation_for_another_drive_is_refused_before_any_write() {
    let _g = serial();
    let mut other = Drive::new(Kind::Genuine, 4 * MIB, 4 * MIB);
    other.serial = Some("OTHER".into());
    let t = token(&other);
    let mut d = Drive::new(Kind::Genuine, 4 * MIB, 4 * MIB);
    let o = CapacityOptions::new(TestMode::Full, 1);
    let e = run_capacity_test(
        &ConfirmedCapacityTest {
            token: &t,
            policy: TargetPolicy::default(),
        },
        &mut d,
        &o,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        CapacityErrorKind::Preflight(SafetyError::IdentityChanged)
    ));
    assert_eq!(d.writes, 0);
}

#[test]
fn confirmation_for_an_image_write_cannot_authorise_a_capacity_test() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 4 * MIB, 4 * MIB);
    let id = d.identity();
    let t = SafetyEngine::confirm(
        &id,
        "ubuntu.iso",
        1000,
        "RawWrite",
        &SafetyEngine::confirmation_phrase(&id),
    )
    .unwrap();
    let o = CapacityOptions::new(TestMode::Full, 1);
    let e = run_capacity_test(
        &ConfirmedCapacityTest {
            token: &t,
            policy: TargetPolicy::default(),
        },
        &mut d,
        &o,
        &CancelToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(
        e.kind,
        CapacityErrorKind::Preflight(SafetyError::ConfirmationMismatch)
    ));
    assert_eq!(d.writes, 0);
}

#[test]
fn cancel_stops_the_test_and_reports_the_drive_as_modified() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 8 * MIB, 8 * MIB);
    let cancel = CancelToken::new();
    d.cancel_after_writes = Some((3, cancel.clone()));
    let t = token(&d);
    let mut o = CapacityOptions::new(TestMode::Full, 1);
    o.buffer_bytes = 64 * 1024;
    let e = run_capacity_test(
        &ConfirmedCapacityTest {
            token: &t,
            policy: TargetPolicy::default(),
        },
        &mut d,
        &o,
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(e.kind, CapacityErrorKind::Cancelled));
    assert!(e.target_modified);
}

#[test]
fn a_write_error_is_reported_not_mistaken_for_a_fake_drive() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 8 * MIB, 8 * MIB);
    d.fail_write_at = Some(1000);
    let e = run(&mut d, TestMode::Full, TargetPolicy::default()).unwrap_err();
    assert!(matches!(
        e.kind,
        CapacityErrorKind::Device(DeviceError::Media(_))
    ));
    assert!(e.target_modified);
}

#[test]
fn progress_reports_every_phase_in_order_and_never_exceeds_the_total() {
    let _g = serial();
    let mut d = Drive::new(Kind::Genuine, 4 * MIB, 4 * MIB);
    let t = token(&d);
    let o = CapacityOptions::new(TestMode::Full, 1);
    let mut seen = vec![];
    run_capacity_test(
        &ConfirmedCapacityTest {
            token: &t,
            policy: TargetPolicy::default(),
        },
        &mut d,
        &o,
        &CancelToken::new(),
        &mut |p| seen.push(p),
    )
    .unwrap();
    assert_eq!(seen.first().unwrap().phase, Phase::Preparing);
    assert_eq!(seen.last().unwrap().phase, Phase::Done);
    assert!(seen.iter().all(|p| p.done_bytes <= p.total_bytes));
    let phases: Vec<_> = seen.iter().map(|p| p.phase).collect();
    let w = phases.iter().position(|p| *p == Phase::Writing).unwrap();
    let v = phases.iter().position(|p| *p == Phase::Verifying).unwrap();
    assert!(w < v);
}
