//! Bounded UDF (ECMA-167 / OSTA UDF 1.02–2.60) file-tree reader for ISO images.
//!
//! Scope: single-session images with a Type-1 (physical) partition map, 2048-byte
//! logical blocks, File Entries and Extended File Entries with short/long/embedded
//! allocation descriptors (including continuation extents), indirect ICB entries,
//! and OSTA compressed-unicode names. Virtual/sparable/metadata partitions
//! (Blu-ray/rewritable media), extended_ad and multi-session layouts are reported
//! as `Unsupported`, never guessed at.
//!
//! Every length and location read from the image is validated against the image
//! size and the safety limits in [`crate::tree`] before it is used for an
//! allocation or a seek; arithmetic is checked.

use crate::tree::{
    malformed, validate_component, Extent, FsError, FsKind, Tree, TreeEntry, MAX_DEPTH,
    MAX_DIR_BYTES, MAX_ENTRIES, MAX_EXTENTS_PER_FILE, MAX_TOTAL_EXTENTS,
};
use std::collections::HashSet;
use std::io::{Read, Seek, SeekFrom};

const BLOCK: u64 = 2048;

const TAG_PVD: u16 = 1;
const TAG_AVDP: u16 = 2;
const TAG_VDP: u16 = 3;
const TAG_PD: u16 = 5;
const TAG_LVD: u16 = 6;
const TAG_TERMINATOR: u16 = 8;
const TAG_FSD: u16 = 256;
const TAG_FID: u16 = 257;
const TAG_AED: u16 = 258;
const TAG_INDIRECT: u16 = 259;
const TAG_FE: u16 = 261;
const TAG_EFE: u16 = 266;

const FT_DIRECTORY: u8 = 4;
const FT_FILE: u8 = 5;
const FT_UNSPECIFIED: u8 = 0; // some writers leave regular files untyped

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// CRC-16/CCITT (poly 0x1021, init 0) as used by UDF descriptor tags.
fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Validates the 16-byte descriptor tag (checksum, and CRC when it covers bytes we hold)
/// and returns the tag identifier.
fn check_tag(buf: &[u8], what: &str) -> Result<u16, FsError> {
    if buf.len() < 16 {
        return malformed(format!("{what}: truncated descriptor"));
    }
    let sum = buf[..16]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .fold(0u8, |a, (_, b)| a.wrapping_add(*b));
    if sum != buf[4] {
        return malformed(format!("{what}: descriptor tag checksum mismatch"));
    }
    let crc_len = u16le(buf, 10) as usize;
    if crc_len > 0 {
        let end = 16 + crc_len;
        if end > buf.len() {
            return malformed(format!(
                "{what}: descriptor CRC length exceeds the data read"
            ));
        }
        if crc16(&buf[16..end]) != u16le(buf, 8) {
            return malformed(format!("{what}: descriptor CRC mismatch"));
        }
    }
    Ok(u16le(buf, 0))
}

/// Decodes OSTA CS0 compressed unicode (compression IDs 8 and 16).
fn decode_cs0(b: &[u8]) -> Result<String, FsError> {
    let Some((&comp, rest)) = b.split_first() else {
        return Ok(String::new());
    };
    match comp {
        8 => Ok(rest.iter().map(|&c| c as char).collect()),
        16 => {
            if rest.len() % 2 != 0 {
                return malformed("UTF-16 name has odd length");
            }
            let units = rest
                .chunks_exact(2)
                .map(|p| u16::from_be_bytes([p[0], p[1]]));
            char::decode_utf16(units)
                .collect::<Result<String, _>>()
                .map_err(|_| FsError::Malformed("invalid UTF-16 in name".into()))
        }
        c => Err(FsError::Unsupported(format!("name compression id {c}"))),
    }
}

/// dstring: the last byte holds the number of bytes used.
fn decode_dstring(b: &[u8]) -> Result<String, FsError> {
    let Some(&len) = b.last() else {
        return Ok(String::new());
    };
    let len = len as usize;
    if len == 0 {
        return Ok(String::new());
    }
    if len > b.len() - 1 {
        return malformed("dstring length exceeds its field");
    }
    decode_cs0(&b[..len])
}

#[derive(Debug, Clone, Copy)]
struct LongAd {
    len: u32,
    lbn: u32,
    part: u16,
}

fn long_ad(b: &[u8], o: usize) -> LongAd {
    LongAd {
        len: u32le(b, o),
        lbn: u32le(b, o + 4),
        part: u16le(b, o + 8),
    }
}

struct Partition {
    number: u16,
    start_block: u64,
    len_blocks: u64,
}

struct Reader<'a, R: Read + Seek> {
    r: &'a mut R,
    image_len: u64,
    /// Indexed by partition reference number (position in the LVD partition map table).
    parts: Vec<Partition>,
    entries_seen: usize,
    extents_seen: usize,
}

/// What a File Entry told us about a file.
struct FileData {
    file_type: u8,
    info_len: u64,
    body: Body,
}
enum Body {
    /// Resolved byte extents in the image (embedded data is exposed as an extent
    /// inside the file entry's own block).
    Extents(Vec<Extent>),
}

impl<R: Read + Seek> Reader<'_, R> {
    fn read_at(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, FsError> {
        let end = offset
            .checked_add(len as u64)
            .ok_or_else(|| FsError::Malformed("offset overflow".into()))?;
        if end > self.image_len {
            return malformed(format!(
                "read of {len} bytes at {offset} is beyond the end of the image"
            ));
        }
        self.r.seek(SeekFrom::Start(offset))?;
        let mut v = vec![0u8; len];
        self.r.read_exact(&mut v)?;
        Ok(v)
    }

    fn partition(&self, part_ref: u16) -> Result<&Partition, FsError> {
        self.parts
            .get(part_ref as usize)
            .ok_or_else(|| FsError::Malformed(format!("reference to unknown partition {part_ref}")))
    }

    /// Absolute byte offset of logical block `lbn` in partition reference `part_ref`.
    fn block_offset(&self, part_ref: u16, lbn: u32) -> Result<u64, FsError> {
        let p = self.partition(part_ref)?;
        if (lbn as u64) >= p.len_blocks {
            return malformed(format!(
                "block {lbn} is outside partition {} ({} blocks)",
                p.number, p.len_blocks
            ));
        }
        p.start_block
            .checked_add(lbn as u64)
            .and_then(|b| b.checked_mul(BLOCK))
            .ok_or_else(|| FsError::Malformed("block address overflow".into()))
    }

    fn read_block(&mut self, part_ref: u16, lbn: u32) -> Result<Vec<u8>, FsError> {
        let off = self.block_offset(part_ref, lbn)?;
        self.read_at(off, BLOCK as usize)
    }

    /// Reads and decodes the (Extended) File Entry at an ICB, following indirect entries.
    fn read_file_entry(&mut self, part_ref: u16, lbn: u32) -> Result<FileData, FsError> {
        let (mut part_ref, mut lbn) = (part_ref, lbn);
        for _ in 0..8 {
            let fe_off = self.block_offset(part_ref, lbn)?;
            let blk = self.read_at(fe_off, BLOCK as usize)?;
            let tag = check_tag(&blk, "file entry")?;
            match tag {
                TAG_INDIRECT => {
                    // ICB tag is 20 bytes at 16, then IndirectICB long_ad at 36.
                    let ad = long_ad(&blk, 36);
                    part_ref = ad.part;
                    lbn = ad.lbn;
                }
                TAG_FE | TAG_EFE => return self.decode_file_entry(&blk, tag, part_ref, fe_off),
                t => {
                    return malformed(format!(
                        "expected a file entry at block {lbn}, found tag {t}"
                    ))
                }
            }
        }
        malformed("indirect ICB chain too long")
    }

    fn decode_file_entry(
        &mut self,
        blk: &[u8],
        tag: u16,
        part_ref: u16,
        fe_off: u64,
    ) -> Result<FileData, FsError> {
        let file_type = blk[27];
        let flags = u16le(blk, 34);
        let alloc = flags & 7;
        let info_len = u64le(blk, 56);
        let (l_ea_off, l_ad_off, ad_base): (usize, usize, usize) = if tag == TAG_FE {
            (168, 172, 176)
        } else {
            (208, 212, 216)
        };
        let l_ea = u32le(blk, l_ea_off) as usize;
        let l_ad = u32le(blk, l_ad_off) as usize;
        let ad_start = ad_base
            .checked_add(l_ea)
            .ok_or_else(|| FsError::Malformed("extended attribute length overflow".into()))?;
        let ad_end = ad_start
            .checked_add(l_ad)
            .ok_or_else(|| FsError::Malformed("allocation descriptor length overflow".into()))?;
        if ad_end > blk.len() {
            return malformed("allocation descriptors extend beyond the file entry block");
        }
        let ads = &blk[ad_start..ad_end];
        match alloc {
            3 => {
                if info_len != ads.len() as u64 {
                    return malformed("embedded file data length differs from the file size");
                }
                let extents = if ads.is_empty() {
                    vec![]
                } else {
                    vec![Extent {
                        offset: fe_off + ad_start as u64,
                        len: ads.len() as u64,
                        zero: false,
                    }]
                };
                Ok(FileData {
                    file_type,
                    info_len,
                    body: Body::Extents(extents),
                })
            }
            0 | 1 => {
                let extents = self.collect_extents(ads, alloc == 1, part_ref, info_len)?;
                Ok(FileData {
                    file_type,
                    info_len,
                    body: Body::Extents(extents),
                })
            }
            2 => Err(FsError::Unsupported(
                "extended_ad allocation descriptors".into(),
            )),
            a => malformed(format!("unknown allocation descriptor type {a}")),
        }
    }

    /// Walks short/long allocation descriptors (following continuation extents) until
    /// `info_len` bytes are covered.
    fn collect_extents(
        &mut self,
        first: &[u8],
        long: bool,
        part_ref: u16,
        info_len: u64,
    ) -> Result<Vec<Extent>, FsError> {
        let step = if long { 16 } else { 8 };
        let mut out: Vec<Extent> = Vec::new();
        let mut covered: u64 = 0;
        let mut buf: Vec<u8> = first.to_vec();
        let mut continuations = 0;
        'outer: loop {
            let mut p = 0;
            while p + step <= buf.len() {
                let raw_len = u32le(&buf, p);
                let kind = raw_len >> 30;
                let len = (raw_len & 0x3FFF_FFFF) as u64;
                let (lbn, pref) = if long {
                    (u32le(&buf, p + 4), u16le(&buf, p + 8))
                } else {
                    (u32le(&buf, p + 4), part_ref)
                };
                p += step;
                if len == 0 {
                    break 'outer; // terminator
                }
                if kind == 3 {
                    continuations += 1;
                    if continuations > 64 {
                        return Err(FsError::Limit(
                            "too many allocation extent continuations".into(),
                        ));
                    }
                    let blk = self.read_block(pref, lbn)?;
                    if check_tag(&blk, "allocation extent descriptor")? != TAG_AED {
                        return malformed(
                            "continuation does not point at an allocation extent descriptor",
                        );
                    }
                    let l = u32le(&blk, 20) as usize;
                    if 24 + l > blk.len() {
                        return malformed("allocation extent descriptor overflows its block");
                    }
                    buf = blk[24..24 + l].to_vec();
                    continue 'outer;
                }
                if covered >= info_len {
                    break 'outer;
                }
                let take = len.min(info_len - covered);
                let extent = if kind == 0 {
                    let off = self.block_offset(pref, lbn)?;
                    let end = off
                        .checked_add(take)
                        .ok_or_else(|| FsError::Malformed("extent end overflow".into()))?;
                    if end > self.image_len {
                        return malformed(
                            "file data lies beyond the end of the image (truncated image?)",
                        );
                    }
                    Extent {
                        offset: off,
                        len: take,
                        zero: false,
                    }
                } else {
                    // allocated-but-unrecorded and unallocated extents read as zeros
                    Extent {
                        offset: 0,
                        len: take,
                        zero: true,
                    }
                };
                covered += take;
                out.push(extent);
                self.extents_seen += 1;
                if out.len() > MAX_EXTENTS_PER_FILE || self.extents_seen > MAX_TOTAL_EXTENTS {
                    return Err(FsError::Limit("too many file extents".into()));
                }
            }
            break;
        }
        if covered < info_len {
            return malformed(format!(
                "allocation descriptors cover {covered} bytes but the file size is {info_len}"
            ));
        }
        Ok(out)
    }

    /// Reads a directory's whole body into memory (bounded).
    fn read_dir_bytes(&mut self, d: &FileData) -> Result<Vec<u8>, FsError> {
        if d.info_len > MAX_DIR_BYTES {
            return Err(FsError::Limit(format!("directory of {} bytes", d.info_len)));
        }
        match &d.body {
            Body::Extents(ex) => {
                let mut out = Vec::with_capacity(d.info_len as usize);
                for e in ex {
                    if e.zero {
                        out.resize(out.len() + e.len as usize, 0);
                    } else {
                        let chunk = self.read_at(e.offset, e.len as usize)?;
                        out.extend_from_slice(&chunk);
                    }
                }
                Ok(out)
            }
        }
    }
}

struct Fid {
    name: String,
    is_dir: bool,
    icb: LongAd,
}

fn parse_fids(buf: &[u8]) -> Result<Vec<Fid>, FsError> {
    let mut out = Vec::new();
    let mut p = 0usize;
    while p + 38 <= buf.len() {
        // Zero padding after the last descriptor ends the directory.
        if buf[p..p + 16].iter().all(|&b| b == 0) {
            break;
        }
        let tag = check_tag(&buf[p..], "file identifier")?;
        if tag != TAG_FID {
            return malformed(format!("unexpected tag {tag} inside a directory"));
        }
        let characteristics = buf[p + 18];
        let l_fi = buf[p + 19] as usize;
        let l_iu = u16le(buf, p + 36) as usize;
        let total = (38usize + l_iu + l_fi + 3) & !3;
        if p + total > buf.len() {
            return malformed("file identifier descriptor runs past the end of the directory");
        }
        let deleted = characteristics & 0x04 != 0;
        let parent = characteristics & 0x08 != 0;
        if !deleted && !parent {
            let name_start = p + 38 + l_iu;
            let name = decode_cs0(&buf[name_start..name_start + l_fi])?;
            out.push(Fid {
                name,
                is_dir: characteristics & 0x02 != 0,
                icb: long_ad(buf, p + 20),
            });
        }
        p += total;
    }
    Ok(out)
}

/// Locates the Anchor Volume Descriptor Pointer. Tries sector 256, then N-1 and N-257.
fn find_avdp<R: Read + Seek>(r: &mut R, image_len: u64) -> Result<(u32, u32), FsError> {
    let last = (image_len / BLOCK).saturating_sub(1);
    let mut candidates = vec![256u64];
    candidates.push(last);
    if last >= 256 {
        candidates.push(last - 256);
    }
    for c in candidates {
        let off = c * BLOCK;
        if off + BLOCK > image_len {
            continue;
        }
        r.seek(SeekFrom::Start(off))?;
        let mut b = vec![0u8; 512];
        r.read_exact(&mut b)?;
        if check_tag(&b, "anchor").ok() == Some(TAG_AVDP) {
            // Main VDS extent: length at 16, location at 20.
            return Ok((u32le(&b, 16), u32le(&b, 20)));
        }
    }
    malformed("no UDF anchor volume descriptor pointer found")
}

struct Vds {
    label: String,
    block_size: u32,
    maps: Vec<u16>,              // partition numbers, in partition-map order
    parts: Vec<(u16, u64, u64)>, // (number, start sector, length in sectors)
    fsd: LongAd,
}

fn read_vds<R: Read + Seek>(r: &mut R, image_len: u64, len: u32, loc: u32) -> Result<Vds, FsError> {
    let mut pvd_label: Option<String> = None;
    let mut lvd: Option<(u32, Vec<u8>)> = None; // (sequence, descriptor)
    let mut pds: Vec<(u32, u16, u64, u64)> = Vec::new();
    let mut extents = vec![(len, loc)];
    let mut hops = 0;
    while let Some((elen, eloc)) = extents.pop() {
        let sectors = (elen as u64 / BLOCK).min(256);
        'sec: for s in 0..sectors {
            let off = (eloc as u64 + s) * BLOCK;
            if off + BLOCK > image_len {
                return malformed("volume descriptor sequence lies beyond the end of the image");
            }
            r.seek(SeekFrom::Start(off))?;
            let mut d = vec![0u8; BLOCK as usize];
            r.read_exact(&mut d)?;
            if d[..16].iter().all(|&b| b == 0) {
                break 'sec;
            }
            let tag = check_tag(&d, "volume descriptor")?;
            let seq = u32le(&d, 16);
            match tag {
                TAG_PVD if pvd_label.is_none() => pvd_label = decode_dstring(&d[24..56]).ok(),
                TAG_VDP => {
                    hops += 1;
                    if hops > 8 {
                        return Err(FsError::Limit("volume descriptor pointer chain".into()));
                    }
                    extents.push((u32le(&d, 20), u32le(&d, 24)));
                    break 'sec;
                }
                TAG_PD => pds.push((
                    seq,
                    u16le(&d, 22),
                    u32le(&d, 188) as u64,
                    u32le(&d, 192) as u64,
                )),
                TAG_LVD => {
                    if lvd.as_ref().is_none_or(|(s0, _)| seq > *s0) {
                        lvd = Some((seq, d));
                    }
                }
                TAG_TERMINATOR => break 'sec,
                _ => {}
            }
        }
    }
    let (_, lvd) = lvd.ok_or_else(|| FsError::Malformed("no logical volume descriptor".into()))?;
    let block_size = u32le(&lvd, 212);
    if block_size as u64 != BLOCK {
        return Err(FsError::Unsupported(format!(
            "UDF logical block size {block_size} (only 2048 is supported)"
        )));
    }
    let n_maps = u32le(&lvd, 268) as usize;
    let table_len = u32le(&lvd, 264) as usize;
    if n_maps == 0 || n_maps > 16 || 440 + table_len > lvd.len() {
        return malformed("implausible partition map table");
    }
    let mut maps = Vec::new();
    let mut p = 440usize;
    for _ in 0..n_maps {
        if p + 2 > 440 + table_len {
            return malformed("partition map table is shorter than its map count");
        }
        let (ty, l) = (lvd[p], lvd[p + 1] as usize);
        match ty {
            1 if l == 6 && p + 6 <= lvd.len() => maps.push(u16le(&lvd, p + 4)),
            1 => return malformed("bad type 1 partition map"),
            2 => {
                return Err(FsError::Unsupported(
                    "virtual/sparable/metadata partition maps (rewritable or Blu-ray style UDF)"
                        .into(),
                ))
            }
            t => return malformed(format!("unknown partition map type {t}")),
        }
        if l < 2 {
            return malformed("zero-length partition map");
        }
        p += l;
    }
    // Highest sequence number wins per partition number.
    let mut parts: Vec<(u16, u64, u64)> = Vec::new();
    for n in &maps {
        let best = pds
            .iter()
            .filter(|(_, num, _, _)| num == n)
            .max_by_key(|(s, ..)| *s);
        let Some(&(_, num, start, plen)) = best else {
            return malformed(format!("partition {n} has no partition descriptor"));
        };
        parts.push((num, start, plen));
    }
    let label = match pvd_label.filter(|l| !l.is_empty()) {
        Some(l) => l,
        None => decode_dstring(&lvd[84..212]).unwrap_or_default(),
    };
    Ok(Vds {
        label,
        block_size,
        maps,
        parts,
        fsd: long_ad(&lvd, 248),
    })
}

/// Opens the UDF file tree of an image. Errors are explicit; there is no fallback to the
/// ISO9660 view here, because in bridge images that view can be incomplete.
pub fn open<R: Read + Seek>(r: &mut R, image_len: u64) -> Result<Tree, FsError> {
    let (len, loc) = find_avdp(r, image_len)?;
    let vds = read_vds(r, image_len, len, loc)?;
    let _ = (vds.block_size, &vds.maps);
    let parts: Vec<Partition> = vds
        .parts
        .iter()
        .map(|&(number, start_block, len_blocks)| Partition {
            number,
            start_block,
            len_blocks,
        })
        .collect();
    let mut rd = Reader {
        r,
        image_len,
        parts,
        entries_seen: 0,
        extents_seen: 0,
    };

    // File Set Descriptor.
    let fsd_extent_blocks = ((vds.fsd.len & 0x3FFF_FFFF) as u64 / BLOCK).clamp(1, 16) as u32;
    let mut root: Option<LongAd> = None;
    for i in 0..fsd_extent_blocks {
        let blk = rd.read_block(
            vds.fsd.part,
            vds.fsd
                .lbn
                .checked_add(i)
                .ok_or_else(|| FsError::Malformed("FSD address overflow".into()))?,
        )?;
        if blk[..16].iter().all(|&b| b == 0) {
            break;
        }
        match check_tag(&blk, "file set descriptor")? {
            TAG_FSD => {
                root = Some(long_ad(&blk, 400));
                break;
            }
            TAG_TERMINATOR => break,
            _ => {}
        }
    }
    let root = root.ok_or_else(|| FsError::Malformed("no file set descriptor".into()))?;

    let mut entries: Vec<TreeEntry> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut visited: HashSet<(u16, u32)> = HashSet::new();
    // (path, icb, depth)
    let mut stack: Vec<(String, LongAd, usize)> = vec![(String::new(), root, 0)];
    visited.insert((root.part, root.lbn));
    while let Some((dir_path, icb, depth)) = stack.pop() {
        let fe = rd.read_file_entry(icb.part, icb.lbn)?;
        if fe.file_type != FT_DIRECTORY {
            return malformed(format!("{:?} is not a directory", dir_path));
        }
        let bytes = rd.read_dir_bytes(&fe)?;
        for fid in parse_fids(&bytes)? {
            validate_component(&fid.name)?;
            rd.entries_seen += 1;
            if rd.entries_seen > MAX_ENTRIES {
                return Err(FsError::Limit(format!(
                    "more than {MAX_ENTRIES} directory entries"
                )));
            }
            let path = if dir_path.is_empty() {
                fid.name.clone()
            } else {
                format!("{dir_path}/{}", fid.name)
            };
            let child = rd.read_file_entry(fid.icb.part, fid.icb.lbn)?;
            if child.file_type == FT_DIRECTORY || fid.is_dir {
                if child.file_type != FT_DIRECTORY {
                    return malformed(format!(
                        "{path:?} is marked as a directory but its entry is not"
                    ));
                }
                if depth + 1 > MAX_DEPTH {
                    return Err(FsError::Limit(format!(
                        "directories nested deeper than {MAX_DEPTH}"
                    )));
                }
                if !visited.insert((fid.icb.part, fid.icb.lbn)) {
                    return malformed(format!("directory loop at {path:?}"));
                }
                entries.push(TreeEntry {
                    path: path.clone(),
                    is_dir: true,
                    size: 0,
                    extents: vec![],
                });
                stack.push((path, fid.icb, depth + 1));
            } else if child.file_type == FT_FILE || child.file_type == FT_UNSPECIFIED {
                let Body::Extents(extents) = child.body;
                entries.push(TreeEntry {
                    path,
                    is_dir: false,
                    size: child.info_len,
                    extents,
                });
            } else {
                warnings.push(format!(
                    "skipped {path:?}: unsupported UDF file type {}",
                    child.file_type
                ));
            }
        }
    }
    Tree::finish(FsKind::Udf, vds.label, entries, warnings)
}
