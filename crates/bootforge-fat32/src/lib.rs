//! FAT32 formatting, file/directory creation and independent read-back verification.
//!
//! Capabilities (they are different things and are listed separately):
//! * **Formatting** – a fresh FAT32 volume inside a partition of a [`BlockDevice`].
//! * **Writing** – directories and files (long names via VFAT entries), contiguous
//!   allocation, deterministic timestamps and volume id.
//! * **Verification** – a reader that re-parses the on-disk structures and hashes every
//!   file, sharing no code with the writer.
//!
//! Reading third-party volumes is limited to read-only directory listing (`FatReader`, FAT12/16/32). Not provided: resizing, repair, writing FAT12/16, exFAT, NTFS.

mod geometry;
mod list;
mod names;
mod verify;
mod writer;

pub use geometry::{choose_geometry, Geometry, MAX_PARTITION_BYTES};
pub use list::{FatEntry, FatReader, FatType};
pub use verify::{verify_volume, ExpectedFile, VerifyReport};
pub use writer::{sanitize_label, Fat32Writer, FileSink, VolumeSummary};

/// Checks that `name` (a single path component) can be stored on FAT32 without being altered.
pub fn check_name(name: &str) -> Result<(), FatError> {
    names::long_name_units(name).map(|_| ())
}

use bootforge_core::{BlockDevice, DeviceError};
use std::fmt;

#[derive(Debug)]
pub enum FatError {
    Device(DeviceError),
    /// The partition cannot hold a valid FAT32 volume (or the data to be placed on it).
    TooSmall(String),
    /// A name that cannot be represented faithfully on FAT.
    InvalidName(String),
    /// The volume ran out of clusters or directory space.
    Full(String),
    Cancelled,
    /// The on-disk structure failed a consistency check.
    Corrupt(String),
    /// Data read back differs from what was written.
    Mismatch(String),
    Unsupported(String),
    Usage(String),
}

impl fmt::Display for FatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FatError::Device(e) => write!(f, "device error: {e}"),
            FatError::TooSmall(s) => write!(f, "volume too small: {s}"),
            FatError::InvalidName(s) => write!(f, "name cannot be stored on FAT32: {s}"),
            FatError::Full(s) => write!(f, "volume full: {s}"),
            FatError::Cancelled => write!(f, "operation cancelled"),
            FatError::Corrupt(s) => write!(f, "FAT32 structure check failed: {s}"),
            FatError::Mismatch(s) => write!(f, "verification mismatch: {s}"),
            FatError::Unsupported(s) => write!(f, "unsupported: {s}"),
            FatError::Usage(s) => write!(f, "internal usage error: {s}"),
        }
    }
}
impl std::error::Error for FatError {}
impl From<DeviceError> for FatError {
    fn from(e: DeviceError) -> Self {
        FatError::Device(e)
    }
}

/// Byte-addressed-by-sector view of one partition of a device.
pub(crate) struct PartIo<'a> {
    pub dev: &'a mut dyn BlockDevice,
    pub start_lba: u64,
    pub sectors: u64,
    pub bs: usize,
}

impl PartIo<'_> {
    pub fn write(&mut self, sector: u64, data: &[u8]) -> Result<(), FatError> {
        debug_assert!(data.len().is_multiple_of(self.bs));
        let n = (data.len() / self.bs) as u64;
        if sector.checked_add(n).is_none_or(|e| e > self.sectors) {
            return Err(FatError::Usage(format!(
                "write of {n} sectors at {sector} is outside the partition"
            )));
        }
        let mut off = 0usize;
        while off < data.len() {
            let lba = self.start_lba + sector + (off / self.bs) as u64;
            let wrote = self.dev.write_blocks(lba, &data[off..])?;
            if wrote == 0 || wrote % self.bs != 0 || wrote > data.len() - off {
                return Err(FatError::Device(DeviceError::Protocol(format!(
                    "device accepted {wrote} of {} bytes",
                    data.len() - off
                ))));
            }
            off += wrote;
        }
        Ok(())
    }

    pub fn read(&mut self, sector: u64, buf: &mut [u8]) -> Result<(), FatError> {
        debug_assert!(buf.len().is_multiple_of(self.bs));
        let n = (buf.len() / self.bs) as u64;
        if sector.checked_add(n).is_none_or(|e| e > self.sectors) {
            return Err(FatError::Corrupt(format!(
                "read of {n} sectors at {sector} is outside the partition"
            )));
        }
        let mut off = 0usize;
        while off < buf.len() {
            let lba = self.start_lba + sector + (off / self.bs) as u64;
            let got = self.dev.read_blocks(lba, &mut buf[off..])?;
            if got == 0 || got % self.bs != 0 || got > buf.len() - off {
                return Err(FatError::Device(DeviceError::Protocol(format!(
                    "device returned {got} of {} bytes",
                    buf.len() - off
                ))));
            }
            off += got;
        }
        Ok(())
    }
}
