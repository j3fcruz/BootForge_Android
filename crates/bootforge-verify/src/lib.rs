//! Integrity primitives: CRC-32 (IEEE, used by GPT), SHA-256 helpers and
//! device read-back verification with first-mismatch reporting.

use bootforge_core::{BlockDevice, CancelToken, DeviceError, Phase, Progress};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};

/// CRC-32/IEEE (reflected, poly 0xEDB88320) as used by GPT.
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    let mut crc = !0u32;
    for &b in data {
        crc = TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

pub fn hex(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(H[(b >> 4) as usize] as char);
        s.push(H[(b & 15) as usize] as char);
    }
    s
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// SHA-256 of an entire reader.
pub fn sha256_reader<R: Read>(r: &mut R) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationReport {
    pub bytes_verified: u64,
    pub expected_sha256: String,
    pub actual_sha256: String,
    pub matched: bool,
    /// Byte offset of the first differing byte, if a mismatch was found.
    pub first_mismatch: Option<u64>,
}

#[derive(Debug)]
pub enum VerifyError {
    Device(DeviceError),
    Source(std::io::Error),
    Cancelled,
}
impl std::fmt::Display for VerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Device(e) => write!(f, "device error during verification: {e}"),
            Self::Source(e) => write!(f, "source read error during verification: {e}"),
            Self::Cancelled => write!(f, "verification cancelled"),
        }
    }
}
impl std::error::Error for VerifyError {}
impl From<DeviceError> for VerifyError {
    fn from(e: DeviceError) -> Self {
        Self::Device(e)
    }
}

/// Read `len` bytes back from LBA `start_lba` and compare them with the same
/// range of `src` (rewound to offset 0). Bytes past `len` are not examined.
/// Stops at the first mismatching chunk, locating the exact byte.
pub fn verify_against_source<R: Read + Seek, D: BlockDevice>(
    src: &mut R,
    dev: &mut D,
    start_lba: u64,
    len: u64,
    buffer_bytes: usize,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<VerificationReport, VerifyError> {
    let bs = dev.logical_block_size()? as usize;
    let chunk = (buffer_bytes / bs).max(1) * bs;
    src.seek(SeekFrom::Start(0)).map_err(VerifyError::Source)?;
    let mut want = vec![0u8; chunk];
    let mut got = vec![0u8; chunk];
    let mut hs = Sha256::new();
    let mut hd = Sha256::new();
    let mut done = 0u64;
    let mut lba = start_lba;
    let mut mismatch = None;
    while done < len {
        if cancel.is_cancelled() {
            return Err(VerifyError::Cancelled);
        }
        let n = ((len - done).min(chunk as u64)) as usize;
        let padded = n.div_ceil(bs) * bs;
        src.read_exact(&mut want[..n])
            .map_err(VerifyError::Source)?;
        dev.read_blocks(lba, &mut got[..padded])?;
        hs.update(&want[..n]);
        hd.update(&got[..n]);
        if mismatch.is_none() {
            if let Some(i) = want[..n].iter().zip(&got[..n]).position(|(a, b)| a != b) {
                mismatch = Some(done + i as u64);
            }
        }
        done += n as u64;
        lba += (padded / bs) as u64;
        progress(Progress {
            phase: Phase::Verifying,
            done_bytes: done,
            total_bytes: len,
        });
    }
    let (e, a) = (hex(&hs.finalize()), hex(&hd.finalize()));
    Ok(VerificationReport {
        bytes_verified: done,
        matched: e == a && mismatch.is_none(),
        expected_sha256: e,
        actual_sha256: a,
        first_mismatch: mismatch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bootforge_core::MemDevice;
    use std::io::Cursor;

    #[test]
    fn crc32_known_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_reader(&mut Cursor::new(Vec::<u8>::new())).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    fn pattern(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn verify_match_and_mismatch_offset() {
        let src = pattern(10_000); // not block aligned
        let mut dev = MemDevice::new(16384, 512);
        dev.data[..src.len()].copy_from_slice(&src);
        let mut s = Cursor::new(src.clone());
        let r = verify_against_source(
            &mut s,
            &mut dev,
            0,
            10_000,
            4096,
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(r.matched && r.first_mismatch.is_none() && r.bytes_verified == 10_000);

        dev.data[7777] ^= 0xFF;
        let r = verify_against_source(
            &mut s,
            &mut dev,
            0,
            10_000,
            4096,
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(!r.matched);
        assert_eq!(r.first_mismatch, Some(7777));
        assert_ne!(r.expected_sha256, r.actual_sha256);
    }

    #[test]
    fn verify_ignores_bytes_after_len() {
        let src = pattern(1000);
        let mut dev = MemDevice::new(4096, 512);
        dev.data[..1000].copy_from_slice(&src);
        dev.data[1000..1024].fill(0xAA); // padding garbage must not matter
        let mut s = Cursor::new(src);
        let r = verify_against_source(
            &mut s,
            &mut dev,
            0,
            1000,
            512,
            &CancelToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(r.matched);
    }

    #[test]
    fn verify_cancel() {
        let src = pattern(4096);
        let mut dev = MemDevice::new(4096, 512);
        let c = CancelToken::new();
        c.cancel();
        let e = verify_against_source(
            &mut Cursor::new(src),
            &mut dev,
            0,
            4096,
            512,
            &c,
            &mut |_| {},
        );
        assert!(matches!(e, Err(VerifyError::Cancelled)));
    }
}
