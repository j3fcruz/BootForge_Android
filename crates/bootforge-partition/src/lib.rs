//! MBR and GPT parsing and validation. All sizes taken from untrusted
//! metadata are bounded before any allocation.

use bootforge_verify::crc32;
use std::fmt;

pub const SECTOR: usize = 512;
/// 1 MiB alignment expressed in 512-byte sectors.
pub const ALIGN_SECTORS: u64 = 2048;
const MAX_GPT_ENTRIES: u32 = 4096;
const MAX_GPT_ENTRY_BYTES_TOTAL: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartitionError {
    TooShort,
    BadSignature,
    BadCrc(&'static str),
    Invalid(String),
    Io(String),
}
impl fmt::Display for PartitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "buffer too short"),
            Self::BadSignature => write!(f, "bad signature"),
            Self::BadCrc(w) => write!(f, "{w} CRC-32 mismatch"),
            Self::Invalid(s) => write!(f, "invalid partition table: {s}"),
            Self::Io(s) => write!(f, "I/O error reading partition table: {s}"),
        }
    }
}
impl std::error::Error for PartitionError {}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

// ------------------------------------------------------------------ MBR

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MbrEntry {
    pub index: usize,
    pub bootable: bool,
    pub kind: u8,
    pub start_lba: u64,
    pub sectors: u64,
}
impl MbrEntry {
    pub fn end_lba(&self) -> u64 {
        self.start_lba + self.sectors - 1
    }
    pub fn is_protective(&self) -> bool {
        self.kind == 0xEE
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mbr {
    pub entries: Vec<MbrEntry>,
    pub disk_signature: u32,
}

impl Mbr {
    pub fn has_protective(&self) -> bool {
        self.entries.iter().any(|e| e.is_protective())
    }
}

/// Parse sector 0. Rejects missing 0x55AA and invalid boot flags. Empty slots
/// are omitted.
pub fn parse_mbr(sector0: &[u8]) -> Result<Mbr, PartitionError> {
    if sector0.len() < SECTOR {
        return Err(PartitionError::TooShort);
    }
    if sector0[510] != 0x55 || sector0[511] != 0xAA {
        return Err(PartitionError::BadSignature);
    }
    let mut entries = Vec::new();
    for i in 0..4 {
        let o = 446 + i * 16;
        let status = sector0[o];
        if status != 0x00 && status != 0x80 {
            return Err(PartitionError::Invalid(format!(
                "entry {i} has invalid status {status:#04x}"
            )));
        }
        let kind = sector0[o + 4];
        let start = le32(sector0, o + 8) as u64;
        let sectors = le32(sector0, o + 12) as u64;
        if kind == 0 && sectors == 0 {
            continue;
        }
        if kind == 0 || sectors == 0 {
            return Err(PartitionError::Invalid(format!("entry {i} is half-empty")));
        }
        entries.push(MbrEntry {
            index: i,
            bootable: status == 0x80,
            kind,
            start_lba: start,
            sectors,
        });
    }
    Ok(Mbr {
        entries,
        disk_signature: le32(sector0, 440),
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Validation {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}
impl Validation {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

/// Validate bounds (when `total_sectors` is known), overlaps and alignment.
pub fn validate_mbr(mbr: &Mbr, total_sectors: Option<u64>) -> Validation {
    let mut v = Validation::default();
    for e in &mbr.entries {
        if e.start_lba.checked_add(e.sectors).is_none() {
            v.errors.push(format!("partition {} overflows", e.index));
            continue;
        }
        if let Some(t) = total_sectors {
            if !e.is_protective() && e.start_lba + e.sectors > t {
                v.errors.push(format!(
                    "partition {} ends at sector {} beyond disk of {} sectors",
                    e.index,
                    e.end_lba(),
                    t
                ));
            }
        }
        if !e.is_protective() && e.start_lba % ALIGN_SECTORS != 0 && e.start_lba != 63 {
            v.warnings.push(format!(
                "partition {} start {} is not 1 MiB aligned",
                e.index, e.start_lba
            ));
        }
    }
    let real: Vec<_> = mbr.entries.iter().filter(|e| !e.is_protective()).collect();
    for (i, a) in real.iter().enumerate() {
        for b in &real[i + 1..] {
            if a.start_lba < b.start_lba + b.sectors && b.start_lba < a.start_lba + a.sectors {
                v.errors
                    .push(format!("partitions {} and {} overlap", a.index, b.index));
            }
        }
    }
    v
}

// ------------------------------------------------------------------ GPT

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptEntry {
    pub index: u32,
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
    pub first_lba: u64,
    pub last_lba: u64,
    pub attributes: u64,
    pub name: String,
}

pub const GUID_EFI_SYSTEM: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];

impl GptEntry {
    pub fn is_esp(&self) -> bool {
        self.type_guid == GUID_EFI_SYSTEM
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpt {
    pub disk_guid: [u8; 16],
    pub current_lba: u64,
    pub backup_lba: u64,
    pub first_usable: u64,
    pub last_usable: u64,
    pub entries: Vec<GptEntry>,
}

/// Callback reading `count` sectors starting at `lba`.
pub type ReadSectors<'a> = &'a mut dyn FnMut(u64, usize) -> Result<Vec<u8>, String>;

/// Parse the primary GPT. `block_size` is the logical block size of the media.
/// Validates header/array CRCs and every bound before trusting any count.
pub fn parse_gpt(
    read: ReadSectors<'_>,
    block_size: u32,
    total_blocks: Option<u64>,
) -> Result<Gpt, PartitionError> {
    let bs = block_size as usize;
    if bs < SECTOR {
        return Err(PartitionError::Invalid("block size < 512".into()));
    }
    let hdr_sector = read(1, 1).map_err(PartitionError::Io)?;
    if hdr_sector.len() < 92 {
        return Err(PartitionError::TooShort);
    }
    if &hdr_sector[0..8] != b"EFI PART" {
        return Err(PartitionError::BadSignature);
    }
    let hsize = le32(&hdr_sector, 12) as usize;
    if hsize < 92 || hsize > bs || hsize > hdr_sector.len() {
        return Err(PartitionError::Invalid(format!("header size {hsize}")));
    }
    let stored = le32(&hdr_sector, 16);
    let mut hcopy = hdr_sector[..hsize].to_vec();
    hcopy[16..20].fill(0);
    if crc32(&hcopy) != stored {
        return Err(PartitionError::BadCrc("GPT header"));
    }
    let current_lba = le64(&hdr_sector, 24);
    let backup_lba = le64(&hdr_sector, 32);
    let first_usable = le64(&hdr_sector, 40);
    let last_usable = le64(&hdr_sector, 48);
    let mut disk_guid = [0u8; 16];
    disk_guid.copy_from_slice(&hdr_sector[56..72]);
    let ent_lba = le64(&hdr_sector, 72);
    let n = le32(&hdr_sector, 80);
    let esz = le32(&hdr_sector, 84) as usize;
    let ent_crc = le32(&hdr_sector, 88);

    if current_lba != 1 {
        return Err(PartitionError::Invalid(
            "primary header not at LBA 1".into(),
        ));
    }
    if n > MAX_GPT_ENTRIES {
        return Err(PartitionError::Invalid(format!(
            "{n} entries exceeds limit {MAX_GPT_ENTRIES}"
        )));
    }
    if esz < 128 || !esz.is_power_of_two() || esz > 4096 {
        return Err(PartitionError::Invalid(format!("entry size {esz}")));
    }
    let array_bytes = (n as usize)
        .checked_mul(esz)
        .filter(|&b| b <= MAX_GPT_ENTRY_BYTES_TOTAL)
        .ok_or_else(|| PartitionError::Invalid("entry array too large".into()))?;
    if first_usable > last_usable {
        return Err(PartitionError::Invalid(
            "first usable LBA > last usable LBA".into(),
        ));
    }
    if let Some(t) = total_blocks {
        if last_usable >= t || backup_lba >= t {
            return Err(PartitionError::Invalid(
                "GPT references LBAs beyond the disk".into(),
            ));
        }
    }
    let sectors_needed = array_bytes.div_ceil(bs).max(1);
    let raw = read(ent_lba, sectors_needed).map_err(PartitionError::Io)?;
    if raw.len() < array_bytes {
        return Err(PartitionError::TooShort);
    }
    if crc32(&raw[..array_bytes]) != ent_crc {
        return Err(PartitionError::BadCrc("GPT entry array"));
    }
    let mut entries = Vec::new();
    for i in 0..n as usize {
        let e = &raw[i * esz..(i + 1) * esz];
        if e[..16].iter().all(|&b| b == 0) {
            continue;
        }
        let mut type_guid = [0u8; 16];
        type_guid.copy_from_slice(&e[..16]);
        let mut unique_guid = [0u8; 16];
        unique_guid.copy_from_slice(&e[16..32]);
        let u16s: Vec<u16> = e[56..128.min(esz)]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        entries.push(GptEntry {
            index: i as u32,
            type_guid,
            unique_guid,
            first_lba: le64(e, 32),
            last_lba: le64(e, 40),
            attributes: le64(e, 48),
            name: String::from_utf16_lossy(&u16s),
        });
    }
    Ok(Gpt {
        disk_guid,
        current_lba,
        backup_lba,
        first_usable,
        last_usable,
        entries,
    })
}

pub fn validate_gpt(g: &Gpt) -> Validation {
    let mut v = Validation::default();
    for e in &g.entries {
        if e.first_lba > e.last_lba {
            v.errors
                .push(format!("entry {} first LBA > last LBA", e.index));
        }
        if e.first_lba < g.first_usable || e.last_lba > g.last_usable {
            v.errors
                .push(format!("entry {} outside usable range", e.index));
        }
        if e.first_lba % ALIGN_SECTORS != 0 {
            v.warnings.push(format!(
                "entry {} start {} is not 1 MiB aligned",
                e.index, e.first_lba
            ));
        }
    }
    for (i, a) in g.entries.iter().enumerate() {
        for b in &g.entries[i + 1..] {
            if a.first_lba <= b.last_lba && b.first_lba <= a.last_lba {
                v.errors
                    .push(format!("entries {} and {} overlap", a.index, b.index));
            }
        }
    }
    v
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableKind {
    None,
    Mbr,
    Gpt,
    /// Protective MBR + valid GPT, or a hybrid MBR alongside GPT.
    MbrAndGpt,
}

/// Overall table classification of a 512-byte-sector image/device given its
/// first sectors (sector 0..=1 are enough for detection).
pub fn classify(first_sectors: &[u8]) -> TableKind {
    let mbr_ok = parse_mbr(first_sectors).is_ok();
    let gpt_sig = first_sectors.len() >= 1024 && &first_sectors[512..520] == b"EFI PART";
    match (mbr_ok, gpt_sig) {
        (true, true) => TableKind::MbrAndGpt,
        (false, true) => TableKind::Gpt,
        (true, false) => TableKind::Mbr,
        _ => TableKind::None,
    }
}

// ------------------------------------------------------------ test builders

/// Build helpers used by tests and by other crates' tests.
pub mod build {
    use super::*;

    pub fn mbr_sector(entries: &[(u8, u8, u32, u32)]) -> Vec<u8> {
        let mut s = vec![0u8; SECTOR];
        for (i, (status, kind, start, len)) in entries.iter().enumerate() {
            let o = 446 + i * 16;
            s[o] = *status;
            s[o + 4] = *kind;
            s[o + 8..o + 12].copy_from_slice(&start.to_le_bytes());
            s[o + 12..o + 16].copy_from_slice(&len.to_le_bytes());
        }
        s[510] = 0x55;
        s[511] = 0xAA;
        s
    }

    /// Build a 512-byte-sector disk prefix (LBA0 protective MBR, LBA1 header,
    /// LBA2.. entries) for `total` sectors with the given (first,last) entries.
    pub fn gpt_prefix(total: u64, parts: &[(u64, u64)]) -> Vec<u8> {
        let n = 128u32;
        let esz = 128usize;
        let mut arr = vec![0u8; n as usize * esz];
        for (i, (f, l)) in parts.iter().enumerate() {
            let e = &mut arr[i * esz..(i + 1) * esz];
            e[..16].copy_from_slice(&GUID_EFI_SYSTEM);
            e[16] = i as u8 + 1;
            e[32..40].copy_from_slice(&f.to_le_bytes());
            e[40..48].copy_from_slice(&l.to_le_bytes());
            for (k, c) in "EFI".encode_utf16().enumerate() {
                e[56 + k * 2..58 + k * 2].copy_from_slice(&c.to_le_bytes());
            }
        }
        let mut h = vec![0u8; 92];
        h[0..8].copy_from_slice(b"EFI PART");
        h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
        h[12..16].copy_from_slice(&92u32.to_le_bytes());
        h[24..32].copy_from_slice(&1u64.to_le_bytes());
        h[32..40].copy_from_slice(&(total - 1).to_le_bytes());
        h[40..48].copy_from_slice(&34u64.to_le_bytes());
        h[48..56].copy_from_slice(&(total - 34).to_le_bytes());
        h[56] = 0xAB;
        h[72..80].copy_from_slice(&2u64.to_le_bytes());
        h[80..84].copy_from_slice(&n.to_le_bytes());
        h[84..88].copy_from_slice(&(esz as u32).to_le_bytes());
        h[88..92].copy_from_slice(&crc32(&arr).to_le_bytes());
        let c = crc32(&h);
        h[16..20].copy_from_slice(&c.to_le_bytes());
        let mut out = mbr_sector(&[(0, 0xEE, 1, (total - 1).min(u32::MAX as u64) as u32)]);
        let mut hs = h;
        hs.resize(SECTOR, 0);
        out.extend_from_slice(&hs);
        out.extend_from_slice(&arr);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::build::*;
    use super::*;

    #[test]
    fn mbr_basic() {
        let s = mbr_sector(&[(0x80, 0x0C, 2048, 4096), (0, 0x83, 8192, 100)]);
        let m = parse_mbr(&s).unwrap();
        assert_eq!(m.entries.len(), 2);
        assert!(m.entries[0].bootable);
        assert_eq!(m.entries[0].end_lba(), 2048 + 4095);
        assert!(validate_mbr(&m, Some(10_000)).is_ok());
    }

    #[test]
    fn mbr_rejects_bad() {
        let mut s = mbr_sector(&[]);
        s[510] = 0;
        assert_eq!(parse_mbr(&s), Err(PartitionError::BadSignature));
        assert_eq!(parse_mbr(&s[..100]), Err(PartitionError::TooShort));
        let s = mbr_sector(&[(0x42, 0x83, 1, 1)]);
        assert!(matches!(parse_mbr(&s), Err(PartitionError::Invalid(_))));
        let s = mbr_sector(&[(0, 0x83, 1, 0)]);
        assert!(matches!(parse_mbr(&s), Err(PartitionError::Invalid(_))));
    }

    #[test]
    fn mbr_overlap_bounds_alignment() {
        let s = mbr_sector(&[(0, 0x83, 2048, 4096), (0, 0x83, 4096, 4096)]);
        let v = validate_mbr(&parse_mbr(&s).unwrap(), Some(100_000));
        assert!(v.errors.iter().any(|e| e.contains("overlap")));
        let s = mbr_sector(&[(0, 0x83, 100, 4096)]);
        let v = validate_mbr(&parse_mbr(&s).unwrap(), Some(2000));
        assert!(v.errors.iter().any(|e| e.contains("beyond disk")));
        assert!(v.warnings.iter().any(|e| e.contains("aligned")));
    }

    fn reader(disk: Vec<u8>) -> impl FnMut(u64, usize) -> Result<Vec<u8>, String> {
        move |lba, n| {
            let s = lba as usize * 512;
            let e = s + n * 512;
            disk.get(s..e)
                .map(|x| x.to_vec())
                .ok_or_else(|| "oob".to_string())
        }
    }

    #[test]
    fn gpt_roundtrip_and_validation() {
        let disk = gpt_prefix(20_000, &[(2048, 4095), (4096, 8191)]);
        let g = parse_gpt(&mut reader(disk), 512, Some(20_000)).unwrap();
        assert_eq!(g.entries.len(), 2);
        assert_eq!(g.entries[0].name, "EFI");
        assert!(g.entries[0].is_esp());
        assert!(validate_gpt(&g).is_ok());
        assert_eq!(
            classify(&gpt_prefix(20_000, &[])[..1024]),
            TableKind::MbrAndGpt
        );
    }

    #[test]
    fn gpt_detects_corruption() {
        let mut disk = gpt_prefix(20_000, &[(2048, 4095)]);
        disk[512 + 40] ^= 1; // header field -> header CRC mismatch
        assert_eq!(
            parse_gpt(&mut reader(disk), 512, None),
            Err(PartitionError::BadCrc("GPT header"))
        );
        let mut disk = gpt_prefix(20_000, &[(2048, 4095)]);
        disk[1024 + 32] ^= 1; // entry array
        assert_eq!(
            parse_gpt(&mut reader(disk), 512, None),
            Err(PartitionError::BadCrc("GPT entry array"))
        );
        let mut disk = gpt_prefix(20_000, &[]);
        disk[512] = b'X';
        assert_eq!(
            parse_gpt(&mut reader(disk), 512, None),
            Err(PartitionError::BadSignature)
        );
    }

    #[test]
    fn gpt_rejects_hostile_counts_and_ranges() {
        // entry count beyond limit must be refused before allocating
        let mut disk = gpt_prefix(20_000, &[]);
        disk[512 + 80..512 + 84].copy_from_slice(&u32::MAX.to_le_bytes());
        let c = crc32(&{
            let mut h = disk[512..512 + 92].to_vec();
            h[16..20].fill(0);
            h
        });
        disk[512 + 16..512 + 20].copy_from_slice(&c.to_le_bytes());
        assert!(matches!(
            parse_gpt(&mut reader(disk), 512, None),
            Err(PartitionError::Invalid(_))
        ));
        // disk smaller than header claims
        let disk = gpt_prefix(20_000, &[]);
        assert!(matches!(
            parse_gpt(&mut reader(disk), 512, Some(100)),
            Err(PartitionError::Invalid(_))
        ));
    }

    #[test]
    fn gpt_overlap_and_range() {
        let disk = gpt_prefix(20_000, &[(2048, 5000), (4096, 8191), (10, 20)]);
        let g = parse_gpt(&mut reader(disk), 512, None).unwrap();
        let v = validate_gpt(&g);
        assert!(v.errors.iter().any(|e| e.contains("overlap")));
        assert!(v.errors.iter().any(|e| e.contains("outside usable")));
    }
}

// ------------------------------------------------------------ GPT writer

/// One partition to be placed in a new GPT.
#[derive(Debug, Clone)]
pub struct GptPartitionSpec {
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
    pub first_lba: u64,
    pub last_lba: u64,
    pub name: String,
}

/// Everything that must be written to the disk to give it this GPT. The caller writes
/// the backup copies first and the primary structures and protective MBR last, so an
/// interrupted run never leaves a table that looks complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GptImage {
    pub block_size: u32,
    /// LBA 0: protective MBR (one block).
    pub protective_mbr: Vec<u8>,
    /// LBA 1: primary header (one block).
    pub primary_header: Vec<u8>,
    /// LBA 2..: primary entry array (whole blocks).
    pub entries: Vec<u8>,
    pub entries_lba: u64,
    /// Last LBA: backup header (one block).
    pub backup_header: Vec<u8>,
    pub backup_header_lba: u64,
    pub backup_entries_lba: u64,
    pub first_usable: u64,
    pub last_usable: u64,
}

const GPT_ENTRIES: usize = 128;
const GPT_ENTRY_SIZE: usize = 128;

/// First LBA of a 1 MiB aligned partition for this block size.
pub fn aligned_start_lba(block_size: u32) -> u64 {
    (1u64 << 20).div_ceil(block_size as u64)
}

#[allow(clippy::too_many_arguments)]
fn gpt_header(
    bs: usize,
    current: u64,
    backup: u64,
    first_usable: u64,
    last_usable: u64,
    disk_guid: &[u8; 16],
    entries_lba: u64,
    entries_crc: u32,
) -> Vec<u8> {
    let mut h = vec![0u8; bs];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&current.to_le_bytes());
    h[32..40].copy_from_slice(&backup.to_le_bytes());
    h[40..48].copy_from_slice(&first_usable.to_le_bytes());
    h[48..56].copy_from_slice(&last_usable.to_le_bytes());
    h[56..72].copy_from_slice(disk_guid);
    h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&(GPT_ENTRIES as u32).to_le_bytes());
    h[84..88].copy_from_slice(&(GPT_ENTRY_SIZE as u32).to_le_bytes());
    h[88..92].copy_from_slice(&entries_crc.to_le_bytes());
    let crc = crc32(&h[..92]);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    h
}

/// Builds a complete, spec-conformant GPT (protective MBR, primary and backup headers/arrays).
pub fn build_gpt(
    total_blocks: u64,
    block_size: u32,
    disk_guid: [u8; 16],
    parts: &[GptPartitionSpec],
) -> Result<GptImage, PartitionError> {
    let bs = block_size as usize;
    if !(512..=4096).contains(&bs) || !bs.is_power_of_two() {
        return Err(PartitionError::Invalid(format!(
            "unsupported block size {bs}"
        )));
    }
    if parts.len() > GPT_ENTRIES {
        return Err(PartitionError::Invalid("too many partitions".into()));
    }
    let array_bytes = GPT_ENTRIES * GPT_ENTRY_SIZE;
    let array_blocks = (array_bytes.div_ceil(bs)) as u64;
    // protective MBR + primary header + array, array + backup header
    let min_blocks = 1 + 1 + array_blocks + 1 + array_blocks + 1 + 1;
    if total_blocks < min_blocks {
        return Err(PartitionError::Invalid("disk too small for a GPT".into()));
    }
    let last = total_blocks - 1;
    let first_usable = 2 + array_blocks;
    let last_usable = last - array_blocks - 1;
    let backup_entries_lba = last - array_blocks;

    let mut arr = vec![0u8; array_blocks as usize * bs];
    for (i, p) in parts.iter().enumerate() {
        if p.first_lba < first_usable || p.last_lba > last_usable || p.first_lba > p.last_lba {
            return Err(PartitionError::Invalid(format!(
                "partition {i} outside the usable range"
            )));
        }
        let e = &mut arr[i * GPT_ENTRY_SIZE..(i + 1) * GPT_ENTRY_SIZE];
        e[..16].copy_from_slice(&p.type_guid);
        e[16..32].copy_from_slice(&p.unique_guid);
        e[32..40].copy_from_slice(&p.first_lba.to_le_bytes());
        e[40..48].copy_from_slice(&p.last_lba.to_le_bytes());
        // Name: UTF-16LE, at most 36 code units.
        for (k, c) in p.name.encode_utf16().take(36).enumerate() {
            e[56 + k * 2..58 + k * 2].copy_from_slice(&c.to_le_bytes());
        }
    }
    for (i, a) in parts.iter().enumerate() {
        for b in &parts[i + 1..] {
            if a.first_lba <= b.last_lba && b.first_lba <= a.last_lba {
                return Err(PartitionError::Invalid("partitions overlap".into()));
            }
        }
    }
    let entries_crc = crc32(&arr[..array_bytes]);
    let primary_header = gpt_header(
        bs,
        1,
        last,
        first_usable,
        last_usable,
        &disk_guid,
        2,
        entries_crc,
    );
    let backup_header = gpt_header(
        bs,
        last,
        1,
        first_usable,
        last_usable,
        &disk_guid,
        backup_entries_lba,
        entries_crc,
    );

    let mut mbr = vec![0u8; bs];
    mbr[446] = 0x00;
    mbr[447..450].copy_from_slice(&[0x00, 0x02, 0x00]); // CHS of LBA 1
    mbr[450] = 0xEE;
    mbr[451..454].copy_from_slice(&[0xFF, 0xFF, 0xFF]);
    mbr[454..458].copy_from_slice(&1u32.to_le_bytes());
    let span = (total_blocks - 1).min(u32::MAX as u64) as u32;
    mbr[458..462].copy_from_slice(&span.to_le_bytes());
    mbr[510] = 0x55;
    mbr[511] = 0xAA;

    Ok(GptImage {
        block_size,
        protective_mbr: mbr,
        primary_header,
        entries: arr,
        entries_lba: 2,
        backup_header,
        backup_header_lba: last,
        backup_entries_lba,
        first_usable,
        last_usable,
    })
}

#[cfg(test)]
mod gpt_writer_tests {
    use super::*;

    fn spec(first: u64, last: u64) -> GptPartitionSpec {
        GptPartitionSpec {
            type_guid: GUID_EFI_SYSTEM,
            unique_guid: [7; 16],
            first_lba: first,
            last_lba: last,
            name: "BOOTFORGE".into(),
        }
    }

    fn roundtrip(bs: u32) {
        let total = 200_000u64 * 512 / bs as u64;
        let start = aligned_start_lba(bs);
        let img = build_gpt(total, bs, [9; 16], &[spec(start, total - 100)]).unwrap();
        // Lay the structures out as a disk and parse them back with the independent parser.
        let mut disk = vec![0u8; (total * bs as u64) as usize];
        let b = bs as usize;
        disk[..b].copy_from_slice(&img.protective_mbr);
        disk[b..2 * b].copy_from_slice(&img.primary_header);
        disk[2 * b..2 * b + img.entries.len()].copy_from_slice(&img.entries);
        let read = |disk: &Vec<u8>| {
            let d = disk.clone();
            move |lba: u64, n: usize| -> Result<Vec<u8>, String> {
                let s = lba as usize * b;
                d.get(s..s + n * b)
                    .map(|x| x.to_vec())
                    .ok_or("oob".to_string())
            }
        };
        let mut r = read(&disk);
        let g = parse_gpt(&mut r, bs, Some(total)).unwrap();
        assert!(validate_gpt(&g).is_ok(), "{:?}", validate_gpt(&g));
        assert_eq!(g.disk_guid, [9; 16]);
        assert_eq!(g.entries.len(), 1);
        assert!(g.entries[0].is_esp());
        assert_eq!(g.entries[0].name, "BOOTFORGE");
        assert_eq!(g.entries[0].first_lba % aligned_start_lba(bs), 0);
        assert_eq!(g.backup_lba, total - 1);
        assert_eq!(g.last_usable, img.last_usable);
        // The backup header must be a valid mirror: swapped LBAs, own entry array location, valid CRC.
        let bh = &img.backup_header;
        assert_eq!(le64(bh, 24), total - 1);
        assert_eq!(le64(bh, 32), 1);
        assert_eq!(le64(bh, 72), img.backup_entries_lba);
        let mut c = bh[..92].to_vec();
        c[16..20].fill(0);
        assert_eq!(crc32(&c), le32(bh, 16));
        assert_eq!(le32(bh, 88), le32(&img.primary_header, 88));
        assert_eq!(
            img.backup_entries_lba + (img.entries.len() / b) as u64,
            total - 1
        );
        // Protective MBR parses as protective.
        let m = parse_mbr(&img.protective_mbr[..512]).unwrap();
        assert!(m.has_protective());
    }

    #[test]
    fn gpt_roundtrips_for_512_and_4096_byte_blocks() {
        roundtrip(512);
        roundtrip(4096);
    }

    #[test]
    fn rejects_out_of_range_overlap_and_tiny_disks() {
        let ok = spec(2048, 4000);
        assert!(build_gpt(10_000, 512, [1; 16], std::slice::from_ref(&ok)).is_ok());
        assert!(build_gpt(10_000, 512, [1; 16], &[spec(10, 4000)]).is_err()); // inside the GPT area
        assert!(build_gpt(10_000, 512, [1; 16], &[spec(2048, 9990)]).is_err()); // into the backup area
        assert!(build_gpt(10_000, 512, [1; 16], &[ok.clone(), spec(3000, 5000)]).is_err()); // overlap
        assert!(build_gpt(60, 512, [1; 16], &[]).is_err());
        assert!(build_gpt(10_000, 777, [1; 16], &[]).is_err());
    }
}
