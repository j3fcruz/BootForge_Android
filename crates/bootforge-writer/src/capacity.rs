//! Drive capacity check: does the drive really store as much as it reports?
//!
//! Counterfeit flash drives report a large capacity but only contain a small chip. Beyond the real size they
//! either silently drop writes or wrap addresses around onto the start of the chip, so such a drive looks fine
//! until data past the real size is read back. This module writes a position-tagged pattern, reads it back and
//! reports the first block that does not match.
//!
//! What this can and cannot show:
//! * It measures capacity integrity. It cannot tell whether the brand on the case is genuine.
//! * A full test covers every block and is conclusive. A quick test samples the drive: a clean result is
//!   "no problem found in the sampled areas", never proof.
//! * A mismatch is typical of a counterfeit drive but a failing genuine drive can produce one as well.
//!
//! The pattern is written from the highest block downwards, so on a drive that wraps addresses the lowest
//! blocks are written last and survive; the first block that reads back wrong is then exactly the real size.
//! The test erases the drive; it needs the same identity-bound confirmation as an image write.

use bootforge_core::{
    BlockDevice, CancelToken, ConfirmationToken, DeviceError, Phase, Progress, SafetyEngine,
    SafetyError, TargetPolicy,
};
use std::time::Instant;

pub const METHOD_CAPACITY_TEST: &str = "CAPACITY_TEST";
/// Name recorded in the confirmation; the test has no image.
pub const CAPACITY_TEST_NAME: &str = "capacity test";

const DEFAULT_QUICK_SAMPLES: u64 = 256;
const DEFAULT_QUICK_CHUNK: usize = 1 << 20;
const DEFAULT_BUFFER: usize = 1 << 20;
const MAX_BUFFER: usize = 16 << 20;
/// Cleared at both ends after the test so no stale partition table or boot code is left behind.
const CLEAR_BYTES: u64 = 1 << 20;
const MAGIC: u64 = 0x4246_4341_5054_5354; // "BFCAPTST"

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestMode {
    /// Samples spread over the whole drive. Minutes. Not conclusive when it finds nothing.
    Quick,
    /// Every block. Conclusive. Takes about as long as writing and reading the whole drive.
    Full,
}

impl TestMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "QUICK",
            Self::Full => "FULL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CapacityOptions {
    pub mode: TestMode,
    pub buffer_bytes: usize,
    /// Distinguishes this run's pattern from leftovers of an earlier run. Any value works.
    pub seed: u64,
    pub quick_samples: u64,
    pub quick_chunk_bytes: usize,
}

impl CapacityOptions {
    pub fn new(mode: TestMode, seed: u64) -> Self {
        Self {
            mode,
            buffer_bytes: DEFAULT_BUFFER,
            seed,
            quick_samples: DEFAULT_QUICK_SAMPLES,
            quick_chunk_bytes: DEFAULT_QUICK_CHUNK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Full test, every block read back correctly: the drive stores what it reports.
    VerifiedFull,
    /// Quick test, nothing wrong in the sampled areas. Not proof.
    NoProblemInSample,
    /// Data past a point was not stored correctly.
    CapacityMismatch,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VerifiedFull => "VERIFIED_FULL",
            Self::NoProblemInSample => "NO_PROBLEM_IN_SAMPLE",
            Self::CapacityMismatch => "CAPACITY_MISMATCH",
        }
    }
}

/// How the first bad block failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The block holds the tag of a lower block: addresses wrap around onto the start of the chip.
    Wrapped,
    /// The block holds something else (zeros, noise, old data): writes there were dropped or not kept.
    NotStored,
}

impl Failure {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wrapped => "ADDRESS_WRAP",
            Self::NotStored => "NOT_STORED",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CapacityReport {
    pub mode: TestMode,
    pub reported_bytes: u64,
    pub block_size: u32,
    pub bytes_tested: u64,
    pub verdict: Verdict,
    pub first_bad_lba: Option<u64>,
    pub failure: Option<Failure>,
    /// Full test: the real usable size (exact to one block). None for a clean result or a quick test.
    pub real_bytes: Option<u64>,
    /// Quick test: the real size lies in this range (last good sample end, first bad sample start].
    pub real_bytes_range: Option<(u64, u64)>,
    pub write_seconds: f64,
    pub read_seconds: f64,
    pub write_mib_per_s: f64,
    pub read_mib_per_s: f64,
}

#[derive(Debug)]
pub enum CapacityErrorKind {
    Preflight(SafetyError),
    Device(DeviceError),
    Cancelled,
}

#[derive(Debug)]
pub struct CapacityError {
    pub kind: CapacityErrorKind,
    /// True once any byte may have reached the drive.
    pub target_modified: bool,
}

impl CapacityError {
    fn pre(e: SafetyError) -> Self {
        Self {
            kind: CapacityErrorKind::Preflight(e),
            target_modified: false,
        }
    }
    fn dev(e: DeviceError, modified: bool) -> Self {
        let kind = if matches!(e, DeviceError::Cancelled) {
            CapacityErrorKind::Cancelled
        } else {
            CapacityErrorKind::Device(e)
        };
        Self {
            kind,
            target_modified: modified,
        }
    }
}

impl std::fmt::Display for CapacityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.kind {
            CapacityErrorKind::Preflight(e) => write!(f, "safety check failed: {e}"),
            CapacityErrorKind::Device(e) => write!(f, "drive error: {e}"),
            CapacityErrorKind::Cancelled => write!(f, "the test was cancelled"),
        }
    }
}
impl std::error::Error for CapacityError {}

/// Authorisation for one capacity test: the confirmation the person gave, and the target policy.
pub struct ConfirmedCapacityTest<'a> {
    pub token: &'a ConfirmationToken,
    pub policy: TargetPolicy,
}

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The expected content of one block: a tag (magic, seed, block number) followed by a pseudo-random body.
pub fn fill_block(seed: u64, lba: u64, block: &mut [u8]) {
    debug_assert!(block.len() >= 24 && block.len().is_multiple_of(8));
    block[0..8].copy_from_slice(&MAGIC.to_le_bytes());
    block[8..16].copy_from_slice(&seed.to_le_bytes());
    block[16..24].copy_from_slice(&lba.to_le_bytes());
    let mut s = seed ^ lba.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_A5A5_5A5A_5A5A;
    for w in block[24..].chunks_exact_mut(8) {
        w.copy_from_slice(&splitmix(&mut s).to_le_bytes());
    }
}

/// The block number a block claims to be, if it carries this run's tag.
pub fn tag_of(seed: u64, block: &[u8]) -> Option<u64> {
    if block.len() < 24 {
        return None;
    }
    let magic = u64::from_le_bytes(block[0..8].try_into().ok()?);
    let s = u64::from_le_bytes(block[8..16].try_into().ok()?);
    (magic == MAGIC && s == seed).then(|| u64::from_le_bytes(block[16..24].try_into().unwrap()))
}

/// `(first block, block count)` runs to test, ascending and non-overlapping.
fn plan(total_blocks: u64, bs: u32, opts: &CapacityOptions) -> Vec<(u64, u64)> {
    let buf_blocks = (opts.buffer_bytes.clamp(bs as usize, MAX_BUFFER) / bs as usize).max(1) as u64;
    match opts.mode {
        TestMode::Full => {
            let mut runs = Vec::new();
            let mut at = 0;
            while at < total_blocks {
                let n = buf_blocks.min(total_blocks - at);
                runs.push((at, n));
                at += n;
            }
            runs
        }
        TestMode::Quick => {
            let chunk = ((opts.quick_chunk_bytes / bs as usize).max(1) as u64).min(total_blocks);
            let n = opts.quick_samples.min(total_blocks / chunk).max(1);
            if n == 1 {
                return vec![(0, chunk)];
            }
            let stride = (total_blocks - chunk) / (n - 1);
            let mut rng = opts.seed ^ 0xC0FF_EE00_DEAD_BEEF;
            let mut runs = Vec::with_capacity(n as usize);
            for i in 0..n {
                let pos = if i == 0 {
                    0
                } else if i == n - 1 {
                    total_blocks - chunk
                } else {
                    // Jitter inside the stride so samples do not line up with power-of-two boundaries.
                    i * stride + splitmix(&mut rng) % (stride.saturating_sub(chunk) + 1)
                };
                runs.push((pos, chunk));
            }
            runs
        }
    }
}

/// Runs the test. The drive is erased. `progress` reports Writing, Flushing and Verifying phases.
pub fn run_capacity_test<D: BlockDevice>(
    req: &ConfirmedCapacityTest<'_>,
    dev: &mut D,
    opts: &CapacityOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<CapacityReport, CapacityError> {
    let id = dev.device_identity();
    let reported = id.capacity_bytes;
    SafetyEngine::validate_target(&id, 0, &req.policy).map_err(CapacityError::pre)?;
    SafetyEngine::revalidate(
        req.token,
        &id,
        CAPACITY_TEST_NAME,
        reported,
        METHOD_CAPACITY_TEST,
    )
    .map_err(CapacityError::pre)?;
    let _guard = SafetyEngine::begin_operation(&id.path).map_err(CapacityError::pre)?;
    let id2 = dev.device_identity();
    SafetyEngine::revalidate(
        req.token,
        &id2,
        CAPACITY_TEST_NAME,
        reported,
        METHOD_CAPACITY_TEST,
    )
    .map_err(CapacityError::pre)?;

    let bs = dev
        .logical_block_size()
        .map_err(|e| CapacityError::dev(e, false))?;
    let total_blocks = dev
        .capacity_bytes()
        .map_err(|e| CapacityError::dev(e, false))?
        / bs as u64;
    if bs < 24 || !bs.is_multiple_of(8) || total_blocks == 0 {
        return Err(CapacityError::dev(
            DeviceError::Invalid(format!("unsupported block size {bs} or empty drive")),
            false,
        ));
    }
    let runs = plan(total_blocks, bs, opts);
    let bytes_tested: u64 = runs.iter().map(|r| r.1 * bs as u64).sum();
    let max_run = runs.iter().map(|r| r.1).max().unwrap_or(1) as usize;
    let mut buf = vec![0u8; max_run * bs as usize];
    let mut expect = vec![0u8; max_run * bs as usize];

    progress(Progress {
        phase: Phase::Preparing,
        done_bytes: 0,
        total_bytes: bytes_tested,
    });

    // Write pass, highest run first (see the module comment for why).
    let t_write = Instant::now();
    let mut done = 0u64;
    for &(lba, n) in runs.iter().rev() {
        if cancel.is_cancelled() {
            return Err(CapacityError {
                kind: CapacityErrorKind::Cancelled,
                target_modified: done > 0,
            });
        }
        let len = n as usize * bs as usize;
        for (i, b) in buf[..len].chunks_exact_mut(bs as usize).enumerate() {
            fill_block(opts.seed, lba + i as u64, b);
        }
        dev.write_blocks(lba, &buf[..len])
            .map_err(|e| CapacityError::dev(e, true))?;
        done += len as u64;
        progress(Progress {
            phase: Phase::Writing,
            done_bytes: done,
            total_bytes: bytes_tested,
        });
    }
    progress(Progress {
        phase: Phase::Flushing,
        done_bytes: bytes_tested,
        total_bytes: bytes_tested,
    });
    dev.flush().map_err(|e| CapacityError::dev(e, true))?;
    let write_seconds = t_write.elapsed().as_secs_f64();

    // Read pass, lowest block first. The write pass went from the top down, so whatever a small drive cache
    // still holds is the low end of the drive, which is legitimate storage; the high end, where a counterfeit
    // drive fails, was written first and has long left any cache.
    let t_read = Instant::now();
    let mut done = 0u64;
    let mut first_bad: Option<(u64, Failure)> = None;
    let mut last_good_end: u64 = 0;
    for &(lba, n) in &runs {
        if cancel.is_cancelled() {
            return Err(CapacityError {
                kind: CapacityErrorKind::Cancelled,
                target_modified: true,
            });
        }
        let len = n as usize * bs as usize;
        let got = dev
            .read_blocks(lba, &mut buf[..len])
            .map_err(|e| CapacityError::dev(e, true))?;
        if got != len {
            return Err(CapacityError::dev(
                DeviceError::Protocol(format!("short read: {got} of {len} bytes")),
                true,
            ));
        }
        for (i, b) in expect[..len].chunks_exact_mut(bs as usize).enumerate() {
            fill_block(opts.seed, lba + i as u64, b);
        }
        if buf[..len] != expect[..len] {
            let i = buf[..len]
                .chunks_exact(bs as usize)
                .zip(expect[..len].chunks_exact(bs as usize))
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            let bad_lba = lba + i as u64;
            let got_block = &buf[i * bs as usize..(i + 1) * bs as usize];
            let failure = match tag_of(opts.seed, got_block) {
                Some(t) if t < bad_lba => Failure::Wrapped,
                _ => Failure::NotStored,
            };
            first_bad = Some((bad_lba, failure));
            break;
        }
        last_good_end = (lba + n) * bs as u64;
        done += len as u64;
        progress(Progress {
            phase: Phase::Verifying,
            done_bytes: done,
            total_bytes: bytes_tested,
        });
    }
    let read_seconds = t_read.elapsed().as_secs_f64();

    // Leave no stale pattern where firmware or tools look for partition tables and boot code.
    clear_ends(dev, bs, total_blocks).map_err(|e| CapacityError::dev(e, true))?;
    progress(Progress {
        phase: Phase::Done,
        done_bytes: bytes_tested,
        total_bytes: bytes_tested,
    });

    let mib = |bytes: u64, s: f64| bytes as f64 / (1 << 20) as f64 / s.max(1e-9);
    let (verdict, first_bad_lba, failure, real_bytes, range) = match first_bad {
        None => (
            if opts.mode == TestMode::Full {
                Verdict::VerifiedFull
            } else {
                Verdict::NoProblemInSample
            },
            None,
            None,
            None,
            None,
        ),
        Some((lba, f)) => match opts.mode {
            TestMode::Full => (
                Verdict::CapacityMismatch,
                Some(lba),
                Some(f),
                Some(lba * bs as u64),
                None,
            ),
            TestMode::Quick => (
                Verdict::CapacityMismatch,
                Some(lba),
                Some(f),
                None,
                Some((last_good_end, (lba + 1) * bs as u64)),
            ),
        },
    };
    Ok(CapacityReport {
        mode: opts.mode,
        reported_bytes: reported,
        block_size: bs,
        bytes_tested,
        verdict,
        first_bad_lba,
        failure,
        real_bytes,
        real_bytes_range: range,
        write_seconds,
        read_seconds,
        write_mib_per_s: mib(bytes_tested, write_seconds),
        read_mib_per_s: mib(done.max(1), read_seconds),
    })
}

fn clear_ends<D: BlockDevice>(dev: &mut D, bs: u32, total_blocks: u64) -> Result<(), DeviceError> {
    let n = (CLEAR_BYTES / bs as u64).max(1).min(total_blocks);
    let zeros = vec![0u8; n as usize * bs as usize];
    // Tail first: on a drive that wraps addresses it lands on the head, which is cleared last anyway.
    dev.write_blocks(total_blocks - n, &zeros)?;
    dev.write_blocks(0, &zeros)?;
    dev.flush()
}

#[cfg(test)]
mod tests;
