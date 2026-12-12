//! Raw (dd-style) media writer: sequential block-aligned writes, progress,
//! cancellation, flush, read-back verification, and the confirmed-operation
//! orchestration that ties the Safety Engine to the write.

use bootforge_core::{
    BlockDevice, CancelToken, ConfirmationToken, DeviceError, Phase, Progress, SafetyEngine,
    SafetyError, TargetPolicy,
};
use bootforge_image::{CreationMethod, ImageReport, Recommendation};
use bootforge_verify::{hex, verify_against_source, VerificationReport, VerifyError};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

pub mod capacity;
pub use capacity::{
    run_capacity_test, CapacityError, CapacityErrorKind, CapacityOptions, CapacityReport,
    ConfirmedCapacityTest, Failure, TestMode, Verdict, CAPACITY_TEST_NAME, METHOD_CAPACITY_TEST,
};
pub mod extract;
pub mod media;
pub use extract::{
    create_media_extract, plan_layout, verify_extracted_media, ExtractOptions, ExtractReport,
    ExtractVerification, Layout, METHOD_EXTRACT,
};

pub const DEFAULT_BUFFER: usize = 1 << 20;
const MAX_BUFFER: usize = 64 << 20;
/// Bytes at the end of a target cleared when the image does not reach them,
/// so a stale backup GPT from a previous layout cannot confuse firmware.
const TAIL_CLEAR_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone)]
pub struct WriteOptions {
    pub buffer_bytes: usize,
    pub verify: bool,
    pub clear_stale_gpt_backup: bool,
}
impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            buffer_bytes: DEFAULT_BUFFER,
            verify: true,
            clear_stale_gpt_backup: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WriteReport {
    pub image_bytes: u64,
    pub bytes_written_to_device: u64,
    pub source_sha256: String,
    pub verification: Option<VerificationReport>,
    pub write_seconds: f64,
    pub write_mib_per_s: f64,
    pub buffer_bytes: usize,
}

#[derive(Debug)]
pub enum WriteErrorKind {
    Preflight(SafetyError),
    /// The recommendation says this image cannot be raw-written (or this
    /// build cannot execute the required method).
    UnsupportedMethod(String),
    TooLarge {
        image: u64,
        capacity: u64,
    },
    Device(DeviceError),
    Source(std::io::Error),
    Cancelled,
    VerificationFailed(VerificationReport),
    VerificationError(String),
    /// The planned layout cannot be produced (names FAT32 cannot store, drive too small, ...).
    Layout(String),
    /// FAT32 formatting or file copying failed.
    Filesystem(String),
    /// The written partition table or FAT32 volume did not verify.
    FilesystemVerification(String),
}

#[derive(Debug)]
pub struct WriteError {
    pub kind: WriteErrorKind,
    pub bytes_written: u64,
    /// True once any byte may have reached the target.
    pub target_modified: bool,
}

impl WriteError {
    fn pre(kind: WriteErrorKind) -> Self {
        Self {
            kind,
            bytes_written: 0,
            target_modified: false,
        }
    }

    /// Accurate recovery guidance. A failed or interrupted write never
    /// yields a drive that may be assumed bootable.
    pub fn recovery_guidance(&self) -> String {
        let base = if self.target_modified {
            "The target drive was partially overwritten and must NOT be considered bootable or intact. "
        } else {
            "No data was written to the target. "
        };
        let tail = match &self.kind {
            WriteErrorKind::Device(DeviceError::Disconnected) => {
                "Reconnect the drive (it may re-enumerate under a new name) and run the whole write again from the start."
            }
            WriteErrorKind::Device(DeviceError::WriteProtected) => {
                "Disable the drive's write-protect switch, or use a different drive."
            }
            WriteErrorKind::Device(DeviceError::Timeout(_)) => {
                "The drive stopped responding; try another port/cable or a different drive, then rewrite from the start."
            }
            WriteErrorKind::Device(DeviceError::Permission(_)) => {
                "Grant access to the device (administrator/root or USB permission) and retry."
            }
            WriteErrorKind::FilesystemVerification(_) => {
                "The written drive did not verify against the image. The drive or its USB path is unreliable; do not use it. Retry or replace the drive."
            }
            WriteErrorKind::Layout(_) => "Choose a different image or drive; nothing needs to be repaired.",
            WriteErrorKind::VerificationFailed(_) => {
                "Read-back did not match the image. The drive or its USB path is unreliable; do not use it. Retry or replace the drive."
            }
            WriteErrorKind::Cancelled => "Rewrite the image from the start to obtain usable media.",
            WriteErrorKind::TooLarge { .. } => "Use a larger drive.",
            WriteErrorKind::Source(_) => "Re-download or re-copy the image and check its checksum.",
            _ => "Resolve the reported problem and start the operation again from the beginning.",
        };
        format!("{base}{tail}")
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            WriteErrorKind::Preflight(e) => write!(f, "safety check failed: {e}"),
            WriteErrorKind::UnsupportedMethod(s) => write!(f, "unsupported: {s}"),
            WriteErrorKind::TooLarge { image, capacity } => {
                write!(
                    f,
                    "image ({image} bytes) is larger than the target ({capacity} bytes)"
                )
            }
            WriteErrorKind::Device(e) => {
                write!(f, "device error after {} bytes: {e}", self.bytes_written)
            }
            WriteErrorKind::Source(e) => write!(
                f,
                "image read error after {} bytes: {e}",
                self.bytes_written
            ),
            WriteErrorKind::Cancelled => write!(f, "cancelled after {} bytes", self.bytes_written),
            WriteErrorKind::VerificationFailed(r) => match r.first_mismatch {
                Some(o) => write!(f, "verification failed: first mismatch at byte offset {o}"),
                None => write!(f, "verification failed: checksum mismatch"),
            },
            WriteErrorKind::VerificationError(s) => {
                write!(f, "verification could not complete: {s}")
            }
            WriteErrorKind::Layout(s) => write!(f, "cannot create this media: {s}"),
            WriteErrorKind::Filesystem(s) => write!(f, "file system error: {s}"),
            WriteErrorKind::FilesystemVerification(s) => {
                write!(f, "verification failed: {s}")
            }
        }
    }
}
impl std::error::Error for WriteError {}

fn write_all_blocks<D: BlockDevice>(
    dev: &mut D,
    lba: u64,
    data: &[u8],
    bs: usize,
) -> Result<(), DeviceError> {
    let mut off = 0usize;
    while off < data.len() {
        let n = dev.write_blocks(lba + (off / bs) as u64, &data[off..])?;
        if n == 0 || n % bs != 0 || n > data.len() - off {
            return Err(DeviceError::Protocol(format!(
                "device accepted {n} of {} bytes",
                data.len() - off
            )));
        }
        off += n;
    }
    Ok(())
}

/// Write `src` (of `src_len` bytes) to the start of `dev`. Performs no safety
/// confirmation by itself: callers must go through [`create_media`] unless
/// the target is a disposable device they own (tests, image files).
pub fn write_raw<R: Read + Seek, D: BlockDevice>(
    src: &mut R,
    src_len: u64,
    dev: &mut D,
    opts: &WriteOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<WriteReport, WriteError> {
    let bs = dev
        .logical_block_size()
        .map_err(|e| WriteError::pre(WriteErrorKind::Device(e)))? as usize;
    let cap = dev
        .capacity_bytes()
        .map_err(|e| WriteError::pre(WriteErrorKind::Device(e)))?;
    if src_len > cap {
        return Err(WriteError::pre(WriteErrorKind::TooLarge {
            image: src_len,
            capacity: cap,
        }));
    }
    let chunk = (opts.buffer_bytes.clamp(bs, MAX_BUFFER) / bs) * bs;
    src.seek(SeekFrom::Start(0))
        .map_err(|e| WriteError::pre(WriteErrorKind::Source(e)))?;

    let mut buf = vec![0u8; chunk];
    let mut hasher = Sha256::new();
    let mut done = 0u64;
    let mut lba = 0u64;
    let mut written = 0u64;
    let mut modified = false;
    let start = Instant::now();
    progress(Progress {
        phase: Phase::Writing,
        done_bytes: 0,
        total_bytes: src_len,
    });

    let fail = |kind, done, modified| {
        Err(WriteError {
            kind,
            bytes_written: done,
            target_modified: modified,
        })
    };

    while done < src_len {
        if cancel.is_cancelled() {
            let _ = dev.flush(); // best effort; device state is already "partial"
            return fail(WriteErrorKind::Cancelled, done, modified);
        }
        let want = ((src_len - done).min(chunk as u64)) as usize;
        if let Err(e) = src.read_exact(&mut buf[..want]) {
            return fail(WriteErrorKind::Source(e), done, modified);
        }
        hasher.update(&buf[..want]);
        let padded = want.div_ceil(bs) * bs;
        buf[want..padded].fill(0);
        modified = true;
        if let Err(e) = write_all_blocks(dev, lba, &buf[..padded], bs) {
            let kind = if matches!(e, DeviceError::Cancelled) {
                WriteErrorKind::Cancelled
            } else {
                WriteErrorKind::Device(e)
            };
            return fail(kind, done, modified);
        }
        written += padded as u64;
        done += want as u64;
        lba += (padded / bs) as u64;
        progress(Progress {
            phase: Phase::Writing,
            done_bytes: done,
            total_bytes: src_len,
        });
    }

    if opts.clear_stale_gpt_backup {
        let image_end = lba * bs as u64;
        let tail_start = (cap.saturating_sub(TAIL_CLEAR_BYTES) / bs as u64) * bs as u64;
        let from = tail_start.max(image_end);
        if from < cap {
            let zeros = vec![0u8; (cap - from) as usize / bs * bs];
            if !zeros.is_empty() {
                modified = true;
                if let Err(e) = write_all_blocks(dev, from / bs as u64, &zeros, bs) {
                    return fail(WriteErrorKind::Device(e), done, modified);
                }
            }
        }
    }

    progress(Progress {
        phase: Phase::Flushing,
        done_bytes: done,
        total_bytes: src_len,
    });
    if let Err(e) = dev.flush() {
        return fail(WriteErrorKind::Device(e), done, modified);
    }
    let secs = start.elapsed().as_secs_f64().max(1e-9);
    let source_sha256 = hex(&hasher.finalize());

    let mut verification = None;
    if opts.verify {
        match verify_against_source(src, dev, 0, src_len, chunk, cancel, progress) {
            Ok(r) if r.matched && r.actual_sha256 == source_sha256 => verification = Some(r),
            Ok(r) => return fail(WriteErrorKind::VerificationFailed(r), done, modified),
            Err(VerifyError::Cancelled) => return fail(WriteErrorKind::Cancelled, done, modified),
            Err(VerifyError::Device(e)) => return fail(WriteErrorKind::Device(e), done, modified),
            Err(VerifyError::Source(e)) => return fail(WriteErrorKind::Source(e), done, modified),
        }
    }
    progress(Progress {
        phase: Phase::Done,
        done_bytes: src_len,
        total_bytes: src_len,
    });
    Ok(WriteReport {
        image_bytes: src_len,
        bytes_written_to_device: written,
        source_sha256,
        verification,
        write_seconds: secs,
        write_mib_per_s: src_len as f64 / (1 << 20) as f64 / secs,
        buffer_bytes: chunk,
    })
}

/// Method identifier bound into confirmation tokens for raw writes.
pub const METHOD_RAW: &str = "RawWrite";

/// Everything required to authorise one destructive raw write.
pub struct ConfirmedWrite<'a> {
    pub image_name: &'a str,
    pub report: &'a ImageReport,
    pub recommendation: &'a Recommendation,
    pub token: &'a ConfirmationToken,
    pub policy: TargetPolicy,
}

/// Safety-checked raw write: method must be RawWrite and executable, the
/// target must pass policy, the confirmation must match the *current*
/// device identity, and only one destructive operation may run.
pub fn create_media<R: Read + Seek, D: BlockDevice>(
    req: &ConfirmedWrite<'_>,
    src: &mut R,
    dev: &mut D,
    opts: &WriteOptions,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<WriteReport, WriteError> {
    let pre = |e| WriteError::pre(WriteErrorKind::Preflight(e));
    if req.recommendation.method != Some(CreationMethod::RawWrite) || !req.recommendation.executable
    {
        return Err(WriteError::pre(WriteErrorKind::UnsupportedMethod(
            req.recommendation.reasons.join("; "),
        )));
    }
    let id = dev.device_identity();
    SafetyEngine::validate_target(&id, req.report.size_bytes, &req.policy).map_err(pre)?;
    SafetyEngine::revalidate(
        req.token,
        &id,
        req.image_name,
        req.report.size_bytes,
        METHOD_RAW,
    )
    .map_err(pre)?;
    let _guard = SafetyEngine::begin_operation(&id.path).map_err(pre)?;
    // Re-read the identity after taking the lock, immediately before writing.
    let id2 = dev.device_identity();
    SafetyEngine::revalidate(
        req.token,
        &id2,
        req.image_name,
        req.report.size_bytes,
        METHOD_RAW,
    )
    .map_err(pre)?;
    progress(Progress {
        phase: Phase::Preparing,
        done_bytes: 0,
        total_bytes: req.report.size_bytes,
    });
    write_raw(src, req.report.size_bytes, dev, opts, cancel, progress)
}

pub fn elapsed_label(d: Duration) -> String {
    format!("{:.1}s", d.as_secs_f64())
}

#[cfg(test)]
mod tests;
