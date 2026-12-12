//! Independent read-back verification of a FAT32 volume. This module parses the volume from
//! scratch (it shares only the sector I/O wrapper with the writer) and compares what is on the
//! medium with what was meant to be written.

use crate::{FatError, PartIo};
use bootforge_core::BlockDevice;
use bootforge_verify::hex;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const READ_CHUNK: usize = 1 << 20;

/// A file that must exist, with the SHA-256 (hex) of its expected contents.
#[derive(Debug, Clone)]
pub struct ExpectedFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VerifyReport {
    pub files: u64,
    pub directories: u64,
    pub bytes_verified: u64,
    /// Human-readable list of the structural checks that passed.
    pub checks: Vec<String>,
}

fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn corrupt<T>(s: impl Into<String>) -> Result<T, FatError> {
    Err(FatError::Corrupt(s.into()))
}

struct Vol {
    bps: usize,
    spc: usize,
    fat_start: u64,
    fat_sectors: u64,
    data_start: u64,
    clusters: u32,
    fat: Vec<u32>,
}

impl Vol {
    fn cluster_bytes(&self) -> usize {
        self.bps * self.spc
    }
    fn cluster_sector(&self, c: u32) -> u64 {
        self.data_start + (c as u64 - 2) * self.spc as u64
    }
    fn chain(&self, first: u32, owned: &mut [bool], what: &str) -> Result<Vec<u32>, FatError> {
        let mut out = vec![];
        let mut c = first;
        loop {
            if c < 2 || c as u64 > self.clusters as u64 + 1 {
                return corrupt(format!("{what}: cluster {c} is outside the volume"));
            }
            if owned[c as usize] {
                return corrupt(format!("{what}: cluster {c} is cross-linked or loops"));
            }
            owned[c as usize] = true;
            out.push(c);
            let next = self.fat[c as usize] & 0x0FFF_FFFF;
            if next >= 0x0FFF_FFF8 {
                return Ok(out);
            }
            if next == 0 || next == 1 || next == 0x0FFF_FFF7 {
                return corrupt(format!(
                    "{what}: chain hits free/reserved/bad cluster marker {next:#x}"
                ));
            }
            c = next;
        }
    }
}

struct RawEntry {
    name: String,
    is_dir: bool,
    cluster: u32,
    size: u32,
}

fn short_display(n: &[u8]) -> String {
    let base = String::from_utf8_lossy(&n[..8]).trim_end().to_string();
    let ext = String::from_utf8_lossy(&n[8..11]).trim_end().to_string();
    if ext.is_empty() {
        base
    } else {
        format!("{base}.{ext}")
    }
}

fn lfn_checksum(n: &[u8]) -> u8 {
    let mut s: u8 = 0;
    for &b in &n[..11] {
        s = (s >> 1).wrapping_add((s & 1) << 7).wrapping_add(b);
    }
    s
}

/// Parses one directory's bytes. Subdirectories must start with "." and "..".
fn parse_dir(
    data: &[u8],
    is_root: bool,
    dir_cluster: u32,
    parent_cluster: u32,
    label_out: &mut Option<[u8; 11]>,
) -> Result<Vec<RawEntry>, FatError> {
    let mut out = vec![];
    let mut lfn: Vec<(u8, [u16; 13], u8)> = vec![]; // (sequence byte, units, checksum)
    let mut i = 0;
    let mut first = true;
    while i + 32 <= data.len() {
        let e = &data[i..i + 32];
        i += 32;
        if e[0] == 0x00 {
            if data[i - 32..].iter().any(|&b| b != 0) {
                return corrupt("non-zero data after the end-of-directory marker");
            }
            break;
        }
        if e[0] == 0xE5 {
            lfn.clear();
            continue;
        }
        let attr = e[11];
        if attr & 0x3F == 0x0F {
            let mut units = [0u16; 13];
            for (k, u) in units.iter_mut().enumerate() {
                let off = match k {
                    0..=4 => 1 + k * 2,
                    5..=10 => 14 + (k - 5) * 2,
                    _ => 28 + (k - 11) * 2,
                };
                *u = le16(e, off);
            }
            lfn.push((e[0], units, e[13]));
            continue;
        }
        if attr & 0x08 != 0 && attr & 0x10 == 0 {
            if !is_root || label_out.is_some() {
                return corrupt("unexpected volume label entry");
            }
            let mut l = [0u8; 11];
            l.copy_from_slice(&e[..11]);
            *label_out = Some(l);
            lfn.clear();
            continue;
        }
        let cluster = ((le16(e, 20) as u32) << 16) | le16(e, 26) as u32;
        if !is_root && first {
            if &e[..11] != b".          " || cluster != dir_cluster {
                return corrupt("directory does not begin with a correct '.' entry");
            }
            first = false;
            lfn.clear();
            continue;
        }
        if !is_root && !first && &e[..11] == b"..         " {
            let want = if parent_cluster == 2 {
                0
            } else {
                parent_cluster
            };
            if cluster != want {
                return corrupt(format!("'..' points to cluster {cluster}, expected {want}"));
            }
            lfn.clear();
            continue;
        }
        first = false;
        // Assemble the long name, if any, and validate its chain.
        let name = if lfn.is_empty() {
            short_display(&e[..11])
        } else {
            let sum = lfn_checksum(e);
            let n = lfn.len();
            let mut units: Vec<u16> = vec![0; n * 13];
            for (idx, (seq, u, cs)) in lfn.iter().enumerate() {
                let expect_seq = (n - idx) as u8;
                let seq_no = seq & 0x3F;
                if seq_no != expect_seq
                    || (idx == 0 && seq & 0x40 == 0)
                    || (idx > 0 && seq & 0x40 != 0)
                {
                    return corrupt("long-name entries out of sequence");
                }
                if *cs != sum {
                    return corrupt("long-name checksum does not match its short entry");
                }
                let base = (seq_no as usize - 1) * 13;
                units[base..base + 13].copy_from_slice(u);
            }
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            String::from_utf16(&units[..end])
                .map_err(|_| FatError::Corrupt("invalid UTF-16 long name".into()))?
        };
        lfn.clear();
        out.push(RawEntry {
            name,
            is_dir: attr & 0x10 != 0,
            cluster,
            size: le32(e, 28),
        });
    }
    if !is_root && first {
        return corrupt("subdirectory is missing its '.' entry");
    }
    Ok(out)
}

/// Verifies the volume at `start_lba` against `expected_dirs`/`expected_files`.
///
/// `label` is the 11-byte volume label that was formatted. `should_cancel` is polled between reads;
/// `progress` receives cumulative verified file bytes.
#[allow(clippy::too_many_arguments)]
pub fn verify_volume(
    dev: &mut dyn BlockDevice,
    start_lba: u64,
    sectors: u64,
    label: &[u8; 11],
    expected_dirs: &[String],
    expected_files: &[ExpectedFile],
    should_cancel: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> Result<VerifyReport, FatError> {
    let bs = dev.logical_block_size()? as usize;
    let mut io = PartIo {
        dev,
        start_lba,
        sectors,
        bs,
    };
    let mut report = VerifyReport::default();

    // ---- boot sector and backup
    let mut b0 = vec![0u8; bs];
    io.read(0, &mut b0)?;
    if b0[510] != 0x55
        || b0[511] != 0xAA
        || (bs > 512 && (b0[bs - 2] != 0x55 || b0[bs - 1] != 0xAA))
    {
        return corrupt("boot sector signature missing");
    }
    if b0[0] != 0xEB && b0[0] != 0xE9 {
        return corrupt("boot sector does not start with a jump instruction");
    }
    if le16(&b0, 11) as usize != bs {
        return corrupt(format!(
            "bytes per sector {} does not match the device ({bs})",
            le16(&b0, 11)
        ));
    }
    let spc = b0[13] as usize;
    if spc == 0 || !spc.is_power_of_two() || spc > 128 {
        return corrupt(format!("invalid sectors per cluster {spc}"));
    }
    let reserved = le16(&b0, 14) as u64;
    if reserved < 9 || b0[16] != 2 || le16(&b0, 17) != 0 || le16(&b0, 19) != 0 || le16(&b0, 22) != 0
    {
        return corrupt("BPB fields are not those of a FAT32 volume with two FATs");
    }
    if b0[21] != 0xF8 {
        return corrupt("unexpected media descriptor");
    }
    let fat_sectors = le32(&b0, 36) as u64;
    let total32 = le32(&b0, 32) as u64;
    if total32 != sectors {
        return corrupt(format!(
            "BPB total sectors {total32} differs from the partition size {sectors}"
        ));
    }
    if le32(&b0, 44) != 2 || le16(&b0, 48) != 1 || le16(&b0, 50) != 6 {
        return corrupt("root cluster / FSInfo / backup sector pointers are not the expected ones");
    }
    if b0[66] != 0x29 || &b0[82..90] != b"FAT32   " {
        return corrupt("extended boot signature or file system type string is wrong");
    }
    if &b0[71..82] != label {
        return corrupt("volume label differs from the one formatted");
    }
    let data_start = reserved + 2 * fat_sectors;
    if data_start >= sectors {
        return corrupt("FAT area leaves no room for data");
    }
    let clusters = (sectors - data_start) / spc as u64;
    if !(65_525..=0x0FFF_FFF4).contains(&clusters) {
        return corrupt(format!("{clusters} clusters is not a FAT32 volume"));
    }
    if (clusters + 2) * 4 > fat_sectors * bs as u64 {
        return corrupt("FAT is too small to index every cluster");
    }
    let mut b6 = vec![0u8; bs];
    io.read(6, &mut b6)?;
    if b6 != b0 {
        return corrupt("backup boot sector differs from the boot sector");
    }
    report
        .checks
        .push("boot sector valid; backup boot sector identical".into());

    // ---- FSInfo
    let mut fsi = vec![0u8; bs];
    io.read(1, &mut fsi)?;
    if le32(&fsi, 0) != 0x4161_5252
        || le32(&fsi, 484) != 0x6141_7272
        || le32(&fsi, 508) != 0xAA55_0000
    {
        return corrupt("FSInfo signatures are wrong");
    }
    let free_hint = le32(&fsi, 488);
    let mut fsi7 = vec![0u8; bs];
    io.read(7, &mut fsi7)?;
    if fsi7 != fsi {
        return corrupt("backup FSInfo differs");
    }

    // ---- FAT copies
    let fat_bytes = fat_sectors as usize * bs;
    let read_fat = |io: &mut PartIo<'_>, start: u64| -> Result<Vec<u8>, FatError> {
        let mut v = vec![0u8; fat_bytes];
        let step = (READ_CHUNK / bs).max(1) * bs;
        let mut off = 0;
        while off < fat_bytes {
            let end = (off + step).min(fat_bytes);
            io.read(start + (off / bs) as u64, &mut v[off..end])?;
            off = end;
        }
        Ok(v)
    };
    let f1 = read_fat(&mut io, reserved)?;
    let f2 = read_fat(&mut io, reserved + fat_sectors)?;
    if f1 != f2 {
        return corrupt("the two FAT copies differ");
    }
    let fat: Vec<u32> = f1[..(clusters as usize + 2) * 4]
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) & 0x0FFF_FFFF)
        .collect();
    if fat[0] & 0x0FFF_FFFF != 0x0FFF_FFF8 || fat[1] < 0x0FFF_FFF8 {
        return corrupt("FAT entries 0 and 1 are not the reserved values");
    }
    report
        .checks
        .push("FSInfo valid; both FAT copies identical".into());

    let vol = Vol {
        bps: bs,
        spc,
        fat_start: reserved,
        fat_sectors,
        data_start,
        clusters: clusters as u32,
        fat,
    };
    let _ = (vol.fat_start, vol.fat_sectors);
    let mut owned = vec![false; clusters as usize + 2];
    let cb = vol.cluster_bytes();

    // ---- walk the directory tree
    struct Found {
        path: String,
        is_dir: bool,
        cluster: u32,
        size: u32,
    }
    let mut found: Vec<Found> = vec![];
    let mut label_entry: Option<[u8; 11]> = None;
    // (path, first cluster, parent cluster)
    let mut stack: Vec<(String, u32, u32)> = vec![(String::new(), 2, 0)];
    while let Some((dpath, dcluster, pcluster)) = stack.pop() {
        if should_cancel() {
            return Err(FatError::Cancelled);
        }
        let chain = vol.chain(dcluster, &mut owned, &format!("directory {dpath:?}"))?;
        if chain.len() * cb > 2 << 20 {
            return corrupt(format!("directory {dpath:?} is larger than FAT allows"));
        }
        let mut data = vec![0u8; chain.len() * cb];
        for (k, c) in chain.iter().enumerate() {
            io.read(vol.cluster_sector(*c), &mut data[k * cb..(k + 1) * cb])?;
        }
        let is_root = dpath.is_empty();
        let entries = parse_dir(&data, is_root, dcluster, pcluster, &mut label_entry)?;
        for e in entries {
            let path = if is_root {
                e.name.clone()
            } else {
                format!("{dpath}/{}", e.name)
            };
            if e.is_dir {
                if e.cluster < 2 {
                    return corrupt(format!("directory {path:?} has no cluster"));
                }
                stack.push((path.clone(), e.cluster, dcluster));
            }
            found.push(Found {
                path,
                is_dir: e.is_dir,
                cluster: e.cluster,
                size: e.size,
            });
        }
        if found.len() > 1_000_000 {
            return corrupt("implausibly many directory entries");
        }
    }
    if label_entry.as_ref() != Some(label) {
        return corrupt("root directory volume label entry is missing or wrong");
    }
    report
        .checks
        .push("directory tree parsed (long names, checksums, '.'/'..' entries valid)".into());

    // ---- exact set comparison
    let mut want: HashMap<String, Option<&ExpectedFile>> = HashMap::new();
    for d in expected_dirs {
        want.insert(d.to_lowercase(), None);
    }
    for f in expected_files {
        if want
            .insert(f.path.to_lowercase(), Some(f))
            .is_some_and(|prev| prev.is_none())
        {
            return Err(FatError::Usage(format!(
                "{:?} is expected both as a file and a directory",
                f.path
            )));
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    for f in &found {
        let key = f.path.to_lowercase();
        if !seen.insert(key.clone()) {
            return corrupt(format!("duplicate entry {:?}", f.path));
        }
        match want.get(&key) {
            None => {
                return Err(FatError::Mismatch(format!(
                    "unexpected entry {:?} on the volume",
                    f.path
                )))
            }
            Some(None) if !f.is_dir => {
                return Err(FatError::Mismatch(format!(
                    "{:?} should be a directory",
                    f.path
                )))
            }
            Some(Some(_)) if f.is_dir => {
                return Err(FatError::Mismatch(format!("{:?} should be a file", f.path)))
            }
            _ => {}
        }
    }
    for k in want.keys() {
        if !seen.contains(k) {
            return Err(FatError::Mismatch(format!(
                "expected entry {k:?} is missing from the volume"
            )));
        }
    }
    report.checks.push(format!(
        "entry set identical to the plan ({} directories, {} files)",
        expected_dirs.len(),
        expected_files.len()
    ));

    // ---- files: chain, size and SHA-256
    let mut done: u64 = 0;
    let mut buf = vec![0u8; READ_CHUNK.max(cb)];
    for f in found.iter().filter(|f| !f.is_dir) {
        let exp = want[&f.path.to_lowercase()].expect("checked above");
        if f.size as u64 != exp.size {
            return Err(FatError::Mismatch(format!(
                "{:?}: size {} on the volume, expected {}",
                f.path, f.size, exp.size
            )));
        }
        let mut h = Sha256::new();
        if f.size == 0 {
            if f.cluster != 0 {
                return corrupt(format!(
                    "{:?}: empty file owns cluster {}",
                    f.path, f.cluster
                ));
            }
        } else {
            let chain = vol.chain(f.cluster, &mut owned, &format!("file {:?}", f.path))?;
            let need = (f.size as u64).div_ceil(cb as u64) as usize;
            if chain.len() != need {
                return corrupt(format!(
                    "{:?}: chain has {} clusters, size {} needs {need}",
                    f.path,
                    chain.len(),
                    f.size
                ));
            }
            let mut remaining = f.size as u64;
            let mut i = 0;
            while i < chain.len() {
                if should_cancel() {
                    return Err(FatError::Cancelled);
                }
                // Read the longest contiguous run (bounded by the buffer) in one request.
                let mut run = 1;
                while i + run < chain.len()
                    && chain[i + run] == chain[i + run - 1] + 1
                    && (run + 1) * cb <= buf.len()
                {
                    run += 1;
                }
                let bytes = run * cb;
                io.read(vol.cluster_sector(chain[i]), &mut buf[..bytes])?;
                let take = (bytes as u64).min(remaining) as usize;
                h.update(&buf[..take]);
                remaining -= take as u64;
                done += take as u64;
                progress(done);
                i += run;
            }
        }
        let got = hex(&h.finalize());
        if !got.eq_ignore_ascii_case(&exp.sha256) {
            return Err(FatError::Mismatch(format!(
                "{:?}: contents differ from the source (sha256 {got} vs {})",
                f.path, exp.sha256
            )));
        }
        report.files += 1;
    }
    report.directories = found.iter().filter(|f| f.is_dir).count() as u64;
    report.bytes_verified = done;
    report
        .checks
        .push("every file's cluster chain, size and SHA-256 match the source".into());

    // ---- allocation accounting
    let used_in_fat = vol.fat[2..].iter().filter(|&&e| e != 0).count() as u64;
    let owned_count = owned.iter().filter(|&&o| o).count() as u64;
    if used_in_fat != owned_count {
        return corrupt(format!(
            "{} allocated clusters are not owned by any file or directory",
            used_in_fat.abs_diff(owned_count)
        ));
    }
    if free_hint as u64 != clusters - used_in_fat {
        return corrupt(format!(
            "FSInfo free-cluster count {free_hint} but {} are free",
            clusters - used_in_fat
        ));
    }
    report
        .checks
        .push("no orphaned or cross-linked clusters; FSInfo free count exact".into());
    Ok(report)
}
